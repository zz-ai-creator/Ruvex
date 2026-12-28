//! A forwarded call keeps the original paid call site intact. Only active
//! forwarding sites need extra storage. No guest call recurses into dispatch.
use super::*;

#[derive(Clone, Copy)]
pub(crate) enum ArgumentList {
    Array(Handle),
    Snapshot(Handle),
}

#[derive(Clone, Copy)]
pub(crate) struct Arguments {
    pub(crate) list: Option<ArgumentList>,
    pub(crate) first: u32,
    pub(crate) count: u32,
}

impl Arguments {
    /// Preserve the same read-only list view across both backing stores.
    /// A non-number ends bulk consumption before any observable coercion.
    pub(crate) fn numbers(
        self,
        heap: &Heap,
        range: core::ops::Range<usize>,
    ) -> Option<impl Iterator<Item = Option<f64>> + Clone> {
        let (fields, slots) = match self.list? {
            ArgumentList::Array(h) => (Some(heap.dense_numbers(h, range)?), &[][..]),
            ArgumentList::Snapshot(h) => (None, heap.dense_prefix(h).ok()?.get(range)?),
        };
        Some(
            fields
                .into_iter()
                .flatten()
                .chain(slots.iter().map(|value| match value {
                    Value::Number(n) => Some(*n),
                    _ => None,
                })),
        )
    }

    pub(crate) fn get(self, heap: &Heap, regs: &[Slot], i: u32) -> Result<Slot, StorageError> {
        if i >= self.count {
            return Ok(Value::Undefined);
        }
        let index = self.first.checked_add(i).ok_or(StorageError::Kind)?;
        match self.list {
            Some(ArgumentList::Array(h)) => item(heap, h, index),
            Some(ArgumentList::Snapshot(h)) => heap.dense_get(h, index as usize),
            None => regs.get(index as usize).copied().ok_or(StorageError::Kind),
        }
    }

    fn snapshot(
        self,
        regs: &[Slot],
        storage: &mut tail::Actuals,
        old: Option<&Inputs>,
    ) -> Result<Inputs, StorageError> {
        if let Some(h) = self.list {
            return Ok(match h {
                ArgumentList::Array(h) => Inputs::List(h, self.first),
                ArgumentList::Snapshot(h) => Inputs::Snapshot(h, self.first, self.count),
            });
        }
        let n = self.count as usize;
        let start = self.first as usize;
        regs.get(start..start.checked_add(n).ok_or(StorageError::Kind)?)
            .ok_or(StorageError::Kind)?;
        storage.reserve(old, n)?;
        Ok(Inputs::Direct(self.count))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Forward {
    pub(crate) target: Handle,
    /// Explicit construction survives redirection, independently of the call opcode.
    pub(crate) new_target: Option<Handle>,
    pub(crate) receiver: Slot,
    pub(crate) args: Arguments,
}

impl Forward {
    pub(super) fn trace(self, roots: &mut Vec<Handle>) {
        roots.push(self.target);
        roots.extend(self.new_target);
        roots.extend(managed_root(&self.receiver));
        if let Some(ArgumentList::Array(h) | ArgumentList::Snapshot(h)) = self.args.list {
            roots.push(h);
        }
    }
}

impl Calls {
    pub(crate) fn forwarded(&self) -> Option<Forward> {
        self.routes
            .last()
            .filter(|(depth, _)| *depth == self.depth())
            .map(|(_, f)| *f)
    }
    pub(crate) fn redirect(&mut self, next: Forward) -> Result<(), StorageError> {
        let depth = self.depth();
        if let Some((_, f)) = self.routes.last_mut().filter(|(d, _)| *d == depth) {
            *f = next;
        } else {
            self.routes
                .try_reserve(1)
                .map_err(|_| StorageError::Allocation)?;
            self.routes.push((depth, next));
        }
        Ok(())
    }
    pub(crate) fn clear_route(&mut self) {
        if self.routes.last().is_some_and(|(d, _)| *d == self.depth()) {
            self.routes.pop();
        }
    }
}

impl Task<'_> {
    pub(crate) fn direct_arguments(&mut self, ins: Decoded) -> Result<Arguments, StorageError> {
        if matches!(ins.op, Op::CallList | Op::ConstructList | Op::SuperList) {
            let (h, count) = list(&self.strings, self.frame.slots()[ins.c as usize])?;
            Ok(Arguments {
                list: Some(ArgumentList::Array(h)),
                first: 0,
                count,
            })
        } else {
            Ok(Arguments {
                list: None,
                first: u32::from(ins.b) + 2,
                count: u32::from(ins.c),
            })
        }
    }

    pub(super) fn enter_forwarded(&mut self, ins: Decoded, route: Forward) -> Result<(), Failure> {
        match self.strings.call_target(route.target)? {
            CallTarget::Guest(f)
                if self.program.functions()[usize::from(f.index)].asynchronous
                    && !self.program.functions()[usize::from(f.index)].generator
                    && !(self.calls.in_callback()
                        && self.calls.interrupted.last().is_some_and(|r| r.async_body)) =>
            {
                self.async_entry(ins)
            }
            CallTarget::Guest(f) => self.forward_guest(ins, route, f),
            CallTarget::Native(code) => self.service(ins, code),
            CallTarget::Bound(record) => self.bind_step(ins, record, route.args),
            CallTarget::Absent => Err(Failure::Thrown(Exception::TypeError)),
        }
    }
    fn forward_guest(
        &mut self,
        ins: Decoded,
        route: Forward,
        function: Callable,
    ) -> Result<(), Failure> {
        let body = self.program.functions()[function.index as usize];
        if body.class_constructor && !self.calls.constructing(ins.op) {
            return Err(self.class_call_error(route.target));
        }
        let callback = self.calls.in_callback();
        // A constructor must still apply the base or derived return rule.
        let tail = !callback && route.new_target.is_none() && self.program.tail_call(self.pc - 1);
        let mut saved = if tail {
            let parent = self.calls.parents.last().ok_or(StorageError::Kind)?;
            self.calls.saved - parent.transferred.as_ref().map_or(0, Inputs::bytes)
        } else {
            if self.calls.depth() >= MAX_CALLERS {
                return Err(StorageError::Limit.into());
            }
            self.calls
                .parents
                .try_reserve(1)
                .map_err(|_| StorageError::Allocation)?;
            self.frame_bytes()
        };
        let slots = self.frame.slots();
        let input = if cfg!(feature = "disable-forward-argument-elision")
            || self.program.observes_arguments(function.index)
        {
            let old = if tail {
                self.calls
                    .parents
                    .last()
                    .and_then(|p| p.transferred.as_ref())
            } else {
                None
            };
            let snapshot = route.args.snapshot(slots, &mut self.calls.actuals, old)?;
            saved = saved
                .checked_add(snapshot.bytes())
                .ok_or(StorageError::Limit)?;
            Some(snapshot)
        } else {
            None
        };
        let remaining = self
            .calls
            .limit
            .checked_sub(saved)
            .ok_or(StorageError::Limit)?;
        let mut next = self.calls.spare.take(body.slots.into(), remaining)?;
        let dest = next.slots();
        dest[0] = Value::Object(route.target);
        dest[1] = route.receiver;
        for i in 0..route.args.count.min(u32::from(body.parameters)) {
            dest[i as usize + 2] = route.args.get(&self.strings, slots, i)?;
        }
        let environment = if function.index == body.parent && function.environment.is_some() {
            // Dynamically linked Script entries own their prebound directory.
            function.environment
        } else if body.cells == 0 && function.environment.is_none() {
            None
        } else {
            Some(self.strings.call_environment(
                self.calls.active.environment,
                function.environment,
                body.cells,
            )?)
        };

        let (constructed, new_target) = if self.calls.constructing(ins.op) {
            let Some(state) = self.begin_construct(ins, route.target, &body, environment, dest)?
            else {
                return Ok(());
            };
            state
        } else {
            (Construction::Call, None)
        };
        let receiver = dest[1];
        // All fallible work precedes this commit. A retry still sees the same route.
        let (service, resume_value) = self.calls.finish_route().unwrap_or((false, false));
        if tail {
            self.calls.actuals.pop(
                self.calls
                    .parents
                    .last()
                    .and_then(|p| p.transferred.as_ref()),
            );
        }
        if let Some(Inputs::Direct(count)) = input {
            let start = route.args.first as usize;
            self.calls
                .actuals
                .append(&self.frame.slots()[start..start + count as usize]);
        }
        let window = core::mem::replace(&mut self.frame, next);
        self.calls.saved = saved;
        if tail {
            self.calls
                .parents
                .last_mut()
                .expect("tail caller")
                .transferred = input;
        } else {
            self.calls.parents.push(Caller {
                window,
                transferred: input,
                constructed,
                context: self.calls.active,
                call_pc: self.pc - 1,
                destination: ins.a,
                operation: ins.op,
                service,
                resume_value,
            });
        }
        self.calls.active = Context {
            realm: None,
            receiver,
            new_target,
            environment,
            function: function.index,
            building: None,
            pending_callbacks: 0,
            effects: Default::default(),
        };
        self.activate_guest(Some(route.target))?;
        self.pc = body.start as usize;
        self.previous = None;
        Ok(())
    }
}
