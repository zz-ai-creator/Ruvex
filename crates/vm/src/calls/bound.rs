//! Bound callables redirect at the same paid register instruction. Only a
//! callback needs to save an outer operation while a second route is active.
use super::*;

pub(super) struct Interrupted {
    pub(super) effects: objects::PropertyState,
    snapshot: Option<ruvex_heap::CallSnapshot>,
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

    /// A native result cannot retain the private argument container. Guest
    /// calls can transfer it to a frame, so they use finish_route directly.
    pub(crate) fn finish_native_route(&mut self, heap: &mut Heap) -> Option<(bool, bool)> {
        if self.in_callback()
            && let Some(snapshot) = self.interrupted.last_mut().and_then(|r| r.snapshot.take())
        {
            snapshot.finish(heap);
        }
        self.finish_route()
    }

    pub(crate) fn finish_route(&mut self) -> Option<(bool, bool)> {
        self.clear_route();
        if self.in_callback() {
            self.active.pending_callbacks -= 1;
            let saved = self.interrupted.pop().expect("active callback");
            self.active.effects = saved.effects;
            return Some((saved.service, saved.reply));
        }
        self.active.effects = Default::default();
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

impl Task<'_> {
    /// The original instruction may itself be a native call collecting
    /// values through getters. Preserve all of its roots and its route.
    pub(super) fn route_callback(
        &mut self,
        ins: Decoded,
        request: &objects::Invoke,
    ) -> Result<(), Failure> {
        if self.calls.interrupted.len() >= MAX_CALLERS {
            return Err(StorageError::Limit.into());
        }
        let values = request.argument.values();
        let snapshot = if !values.is_empty() {
            // Only the route observes this buffer. Its root survives suspension
            // and transfers to the caller when the guest needs arguments.
            Some(self.strings.call_snapshot(values)?)
        } else {
            None
        };
        let next = Forward {
            target: request.method,
            new_target: None,
            receiver: request.argument.receiver(),
            args: Arguments {
                list: snapshot
                    .as_ref()
                    .map(|s| ArgumentList::Snapshot(s.handle())),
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
            snapshot,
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
            snapshot: None,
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
        let borrow = !cfg!(feature = "disable-bound-borrow");
        let args = if borrow && prefix == 0 {
            actual
        } else if borrow && actual.count == 0 {
            Arguments {
                list: Some(ArgumentList::Array(record)),
                first: 2,
                count: prefix,
            }
        } else {
            let count = prefix
                .checked_add(actual.count)
                .ok_or(StorageError::Limit)?;
            let state = self.calls.effects();
            let Some(output) = state.keys else {
                // The partial merge stays rooted in effects until redirect.
                // Precharge a bounded prefix. Larger lists grow on subsequent
                // paid steps, and every copied value is still validated.
                let slots = u8::try_from(count).unwrap_or(u8::MAX);
                state.keys = Some(self.strings.dense_with_slots(slots)?);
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
                self.strings.dense_store(output, i as usize, value)?;
                state.cursor += 1;
                self.pc -= 1;
                return Ok(());
            }
            Arguments {
                list: Some(ArgumentList::Snapshot(output)),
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
