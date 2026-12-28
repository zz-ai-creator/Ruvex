//! A transfer preserves the original return site. Only argument-observing
//! callees need a snapshot when the previous register window disappears.
use super::*;

pub(super) enum Inputs {
    Direct(u32),
    List(Handle, u32),
    Snapshot(Handle, u32, u32),
}

// Direct arguments are stored in caller order. A suspended operation may
// still need its old values during collection, so reservation cannot pop them.
#[derive(Default)]
pub(super) struct Actuals(ruvex_heap::SavedSlots);

impl Actuals {
    pub(super) fn trim_idle(&mut self, limit: usize) {
        if self.0.is_empty() && self.0.capacity_bytes() > limit {
            self.0 = Default::default();
        }
    }
    pub(super) fn reserve(
        &mut self,
        old: Option<&Inputs>,
        count: usize,
    ) -> Result<(), StorageError> {
        let reusable = match old {
            Some(Inputs::Direct(n)) => *n as usize,
            _ => 0,
        };
        self.0.reserve(count.saturating_sub(reusable))
    }

    pub(super) fn pop(&mut self, input: Option<&Inputs>) {
        if let Some(Inputs::Direct(count)) = input {
            self.0.truncate(self.0.len() - *count as usize);
        }
    }

    pub(super) fn append(&mut self, values: &[Slot]) {
        self.0
            .append(values)
            .expect("checked and reserved before call commit");
    }
    pub(super) fn check(&self, values: &[Slot]) -> Result<(), StorageError> {
        self.0.check(values)
    }
    pub(super) fn current(&self, count: u32, i: usize) -> Slot {
        self.0
            .get(self.0.len() - count as usize + i)
            .expect("checked argument index")
    }
    pub(super) fn trace(&self, roots: &mut Vec<Handle>) {
        roots.extend(self.0.roots());
    }
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Inputs {
    pub(super) fn bytes(&self) -> usize {
        match self {
            Self::Direct(count) => *count as usize * size_of::<Slot>(),
            Self::List(_, _) | Self::Snapshot(..) => size_of::<Slot>(),
        }
    }

    pub(super) fn trace(&self, roots: &mut Vec<Handle>) {
        match self {
            Self::Direct(_) => {}
            Self::List(h, _) | Self::Snapshot(h, ..) => roots.push(*h),
        }
    }
}

impl Task<'_> {
    #[inline]
    pub(super) fn transfer(
        &mut self,
        ins: Decoded,
        function: Callable,
        body: &ruvex_bytecode::Function,
    ) -> Result<(), Failure> {
        let caller = self.calls.parents.last_mut().ok_or(StorageError::Kind)?;
        let at = usize::from(ins.b);
        let slots = self.frame.slots();
        let width = usize::from(body.slots);
        let count = usize::from(body.parameters.min(ins.c)) + 2;
        let read_actuals = cfg!(feature = "disable-tail-argument-elision")
            || self.program.observes_arguments(function.index);
        // A direct call without a snapshot or lexical allocation only
        // shrinks a previously paid window. No charge or root changes
        // outside this window can be needed before the commit.
        if !cfg!(feature = "disable-tail-window")
            && ins.op == Op::Call
            && !read_actuals
            && caller.transferred.is_none()
            && body.cells == 0
            && function.environment.is_none()
            && width <= slots.len()
        {
            self.frame.transfer(at, count, width);
            self.enter_tail(function.index, body.start, None)?;
            return Ok(());
        }
        self.transfer_inputs(ins, function, body, read_actuals)
    }

    // Keep list reads and snapshot allocation off the direct transfer path.
    fn transfer_inputs(
        &mut self,
        ins: Decoded,
        function: Callable,
        body: &ruvex_bytecode::Function,
        read_actuals: bool,
    ) -> Result<(), Failure> {
        let caller = self.calls.parents.last_mut().ok_or(StorageError::Kind)?;
        let at = usize::from(ins.b);
        let slots = self.frame.slots();
        let width = usize::from(body.slots);
        let count = usize::from(body.parameters.min(ins.c)) + 2;
        let list = if ins.op == Op::CallList {
            Some(list(&self.strings, slots[ins.c as usize])?)
        } else {
            None
        };
        let saved = self.calls.saved - caller.transferred.as_ref().map_or(0, Inputs::bytes);
        let extra = if !read_actuals {
            0
        } else if list.is_some() {
            1
        } else {
            usize::from(ins.c)
        };
        let limit = (self.calls.limit - saved)
            .checked_sub(extra * size_of::<Slot>())
            .ok_or(StorageError::Limit)?;
        if width * size_of::<Slot>() > limit {
            return Err(StorageError::Limit.into());
        }
        let inputs = if !read_actuals {
            None
        } else if let Some((h, _)) = list {
            Some(Inputs::List(h, 0))
        } else {
            self.calls.actuals.check(&slots[at + 2..at + 2 + extra])?;
            self.calls
                .actuals
                .reserve(caller.transferred.as_ref(), extra)?;
            Some(Inputs::Direct(u32::from(ins.c)))
        };
        let replacement = if let Some((h, len)) = list {
            let mut window = self.calls.spare.take(width, limit)?;
            let dst = window.slots();
            dst[..2].copy_from_slice(&slots[at..at + 2]);
            for i in 0..len.min(u32::from(body.parameters)) {
                dst[i as usize + 2] = item(&self.strings, h, i)?;
            }
            Some(window)
        } else if slots.len() < width {
            Some(
                self.calls
                    .spare
                    .take_with_inputs(width, limit, &slots[at..at + count])?,
            )
        } else {
            None
        };
        let environment = if body.cells == 0 && function.environment.is_none() {
            None
        } else {
            Some(self.strings.call_environment(
                self.calls.active.environment,
                function.environment,
                body.cells,
            )?)
        };

        // All fallible work precedes the commit. A collection and retry must
        // still observe the old call site and every original argument.
        self.calls.actuals.pop(caller.transferred.as_ref());
        if let Some(Inputs::Direct(_)) = inputs {
            self.calls.actuals.append(&slots[at + 2..at + 2 + extra]);
        }
        if let Some(window) = replacement {
            self.calls.spare.replace(&mut self.frame, window);
        } else {
            self.frame.transfer(at, count, width);
        }
        self.calls.saved = saved + extra * size_of::<Slot>();
        caller.transferred = inputs;
        self.enter_tail(function.index, body.start, environment)?;
        Ok(())
    }

    fn enter_tail(
        &mut self,
        function: u16,
        start: u32,
        environment: Option<Handle>,
    ) -> Result<(), Failure> {
        self.calls.active = Context {
            realm: None,
            receiver: self.frame.slots()[1],
            new_target: None,
            environment,
            function,
            effects: Default::default(),
            building: None,
            pending_callbacks: 0,
        };
        if self.strings.has_realms() {
            let Value::Object(callee) = self.frame.slots()[0] else {
                return Err(StorageError::Kind.into());
            };
            self.activate_guest(Some(callee))?;
        }
        self.pc = start as usize;
        self.previous = None;
        Ok(())
    }
}

#[cfg(test)]
mod actual_tests {
    use super::*;

    #[test]
    fn snapshot_reservation_preserves_nested_inputs_until_commit() {
        let mut actuals = Actuals::default();
        actuals.reserve(None, 3).unwrap();
        actuals.append(&[Value::Number(42.)]);
        actuals.append(&[Value::Null, Value::Undefined]);
        let inner = Inputs::Direct(2);
        let allocation = actuals.0.capacity_bytes();
        assert!(actuals.reserve(Some(&inner), usize::MAX).is_err());
        assert_eq!(
            [actuals.current(2, 0), actuals.current(2, 1)],
            [Value::Null, Value::Undefined]
        );
        actuals.reserve(Some(&inner), 1).unwrap();
        actuals.pop(Some(&inner));
        actuals.append(&[Value::Boolean(true)]);
        assert_eq!(actuals.0.capacity_bytes(), allocation);
        actuals.pop(Some(&Inputs::Direct(1)));
        assert_eq!(actuals.current(1, 0), Value::Number(42.));
        actuals.pop(Some(&Inputs::Direct(1)));
        assert!(actuals.is_empty());
    }
}
