//! A transfer preserves the original return site. Only argument-observing
//! callees need a snapshot when the previous register window disappears.
use super::*;

pub(super) enum Inputs {
    Direct(Vec<Slot>),
    List(Handle, u32),
}

impl Inputs {
    pub(super) fn bytes(&self) -> usize {
        match self {
            Self::Direct(values) => size_of_val(values.as_slice()),
            Self::List(_, _) => size_of::<Slot>(),
        }
    }

    pub(super) fn trace(&self, roots: &mut Vec<Handle>) {
        match self {
            Self::Direct(values) => roots.extend(values.iter().filter_map(managed_root)),
            Self::List(h, _) => roots.push(*h),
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
        let read_actuals = self.program.observes_arguments(function.index);
        // A direct call without a snapshot or lexical allocation only
        // shrinks a previously paid window. No charge or root changes
        // outside this window can be needed before the commit.
        if ins.op == Op::Call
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
            let mut values = Vec::new();
            values
                .try_reserve_exact(extra)
                .map_err(|_| StorageError::Allocation)?;
            values.extend_from_slice(&slots[at + 2..at + 2 + extra]);
            Some(Inputs::Direct(values))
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
        self.enter_function(start as usize);
        self.previous = None;
        Ok(())
    }
}
