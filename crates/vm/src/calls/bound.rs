//! Bound callables redirect at the same paid register instruction. Only a
//! callback needs to save an outer operation while a second route is active.
use super::*;

pub(super) struct Interrupted {
    pub(super) effects: objects::PropertyState,
    service: bool,
    reply: bool,
    construct: bool,
    pub(super) async_body: bool,
}

impl Interrupted {
    pub(super) fn trace(&self, roots: &mut Vec<Handle>) {
        roots.extend(self.effects.keys);
        roots.extend(self.effects.prototype);
        roots.extend(self.effects.value.as_ref().and_then(managed_root));
        roots.extend(self.effects.saved.as_ref().and_then(managed_root));
    }
}

impl Calls {
    #[inline]
    pub(crate) fn in_callback(&self) -> bool {
        self.active.pending_callbacks != 0
    }

    pub(crate) fn constructing(&self, op: Op) -> bool {
        if self
            .forwarded()
            .is_some_and(|route| route.new_target.is_some())
        {
            true
        } else if self.in_callback() {
            self.interrupted.last().is_some_and(|r| r.construct)
        } else {
            matches!(
                op,
                Op::Construct | Op::ConstructList | Op::SuperCall | Op::SuperList
            )
        }
    }

    pub(crate) fn finish_route(&mut self) -> Option<(bool, bool)> {
        self.clear_route();
        self.active.effects = Default::default();
        if self.in_callback() {
            self.active.pending_callbacks -= 1;
            let saved = self.interrupted.pop().expect("active callback");
            self.active.effects = saved.effects;
            return Some((saved.service, saved.reply));
        }
        None
    }

    pub(super) fn abort_routes(&mut self) {
        while self.in_callback() {
            self.clear_route();
            self.active.pending_callbacks -= 1;
            self.interrupted.pop();
        }
        self.clear_route();
    }
}

fn append(heap: &mut Heap, list: Handle, i: u32, value: Slot) -> Result<(), StorageError> {
    heap.define_initial(list, argument_key(i)?, Data::ordinary(value))
}

impl Task<'_> {
    /// The original instruction may itself be a native call collecting
    /// values through getters. Preserve all of its roots and its route.
    #[cold]
    pub(super) fn route_callback(
        &mut self,
        ins: Decoded,
        request: objects::Invoke,
    ) -> Result<(), Failure> {
        if self.calls.interrupted.len() >= MAX_CALLERS {
            return Err(StorageError::Limit.into());
        }
        let values = request.argument.values();
        let list = if !values.is_empty() {
            let list = self.strings.array()?;
            for (i, &value) in values.iter().enumerate() {
                append(&mut self.strings, list, i as u32, value)?;
            }
            Some(list)
        } else {
            None
        };
        let next = Forward {
            target: request.method,
            new_target: None,
            receiver: request.argument.receiver(),
            args: Arguments {
                list,
                first: 0,
                count: values.len() as u32,
            },
        };
        self.calls
            .interrupted
            .try_reserve(1)
            .map_err(|_| StorageError::Allocation)?;
        self.calls
            .routes
            .try_reserve(1)
            .map_err(|_| StorageError::Allocation)?;
        let depth = self.calls.depth();
        let service = ins.op == Op::Return
            || self.calls.active.effects.converting_key
            || self.calls.in_callback()
            || matches!(
                ins.op,
                Op::Call
                    | Op::CallList
                    | Op::Construct
                    | Op::ConstructList
                    | Op::SuperCall
                    | Op::SuperList
            );
        self.calls.interrupted.push(Interrupted {
            effects: core::mem::take(&mut self.calls.active.effects),
            service,
            async_body: false,
            construct: matches!(request.argument, objects::Argument::Construct(..)),
            reply: request.argument.returns_value()
                && (service
                    || !matches!(
                        ins.op,
                        Op::Get | Op::PrivateGet | Op::GetSuper | Op::GetIndex | Op::GetLiteral
                    )),
        });
        self.calls.active.pending_callbacks += 1;
        self.calls.routes.push((depth, next));
        self.pc -= 1;
        Ok(())
    }

    /// Save the service continuation while borrowing its traced arguments.
    /// Only async body re-entry bypasses the promise-producing entry point.
    pub(crate) fn route_service_call(
        &mut self,
        next: Forward,
        async_body: bool,
    ) -> Result<(), Failure> {
        if self.calls.interrupted.len() >= MAX_CALLERS {
            return Err(StorageError::Limit.into());
        }
        self.calls
            .interrupted
            .try_reserve(1)
            .map_err(|_| StorageError::Allocation)?;
        self.calls
            .routes
            .try_reserve(1)
            .map_err(|_| StorageError::Allocation)?;
        let depth = self.calls.depth();
        self.calls.interrupted.push(Interrupted {
            effects: core::mem::take(&mut self.calls.active.effects),
            service: true,
            reply: true,
            construct: false,
            async_body,
        });
        self.calls.active.pending_callbacks += 1;
        self.calls.routes.push((depth, next));
        self.pc -= 1;
        Ok(())
    }

    /// Visit one wrapper or copy one argument per dispatch. Empty prefixes
    /// and empty suffixes can borrow existing, traced, private inputs.
    pub(super) fn bind_step(
        &mut self,
        ins: Decoded,
        record: Handle,
        actual: Arguments,
    ) -> Result<(), Failure> {
        let Value::Object(target) = item(&self.strings, record, 0)? else {
            return Err(StorageError::Kind.into());
        };
        let receiver = item(&self.strings, record, 1)?;
        let (_, len) = list(&self.strings, Value::Object(record))?;
        let prefix = len.checked_sub(2).ok_or(StorageError::Kind)?;
        let args = if prefix == 0 {
            actual
        } else if actual.count == 0 {
            Arguments {
                list: Some(record),
                first: 2,
                count: prefix,
            }
        } else {
            let count = prefix
                .checked_add(actual.count)
                .ok_or(StorageError::Limit)?;
            let state = self.calls.effects();
            let Some(output) = state.keys else {
                state.keys = Some(self.strings.array()?);
                self.pc -= 1;
                return Ok(());
            };
            let i = state.cursor as u32;
            if i < count {
                let value = if i < prefix {
                    item(&self.strings, record, i + 2)?
                } else {
                    actual.get(&self.strings, self.frame.slots(), i - prefix)?
                };
                append(&mut self.strings, output, i, value)?;
                state.cursor += 1;
                self.pc -= 1;
                return Ok(());
            }
            Arguments {
                list: Some(output),
                first: 0,
                count,
            }
        };
        // A bound constructor substitutes its underlying target only
        // when new.target is the wrapper currently being unwrapped.
        let new_target = if let Some(route) = self.calls.forwarded() {
            route
                .new_target
                .map(|h| if h == route.target { target } else { h })
        } else if matches!(ins.op, Op::SuperCall | Op::SuperList) {
            Some(self.explicit_target(ins)?.unwrap_or(target))
        } else {
            None
        };
        self.calls.redirect(Forward {
            new_target,
            target,
            receiver,
            args,
        })?;
        *self.calls.effects() = Default::default();
        self.pc -= 1;
        Ok(())
    }
}
