//! Run bounded, effect-free self calls in temporary register windows.
//! No guest value is published until the outer return. A miss resumes at
//! the original call with the caller, budget and heap unchanged.
use super::*;

impl Task<'_> {
    #[inline(never)]
    pub(super) fn nested_scalar(
        &mut self,
        ins: Decoded,
        callee: Handle,
        environment: Option<Handle>,
        index: u16,
        budget: u64,
    ) -> Option<(Slot, u64)> {
        use Op::*;
        const SLOTS: usize = 96;
        const LEVELS: usize = 12;
        if self.calls.active.function != index
            || budget < 2
            || self.program.observes_arguments(index)
            || self.program.writes_cell(index)
        {
            return None;
        }
        let caller = self.calls.depth() as u16;
        if let Some((id, start, end)) = self.nested_skip
            && id == index
            && (start..end).contains(&caller)
        {
            return None;
        }
        // Retry at the next window boundary on deep chains. For other
        // misses, wait for this chain to unwind before trying again.
        self.nested_skip = Some((index, caller, u16::MAX));
        let body = &self.program.functions()[usize::from(index)];
        let width = usize::from(body.slots);
        let available = self.calls.limit.checked_sub(self.frame_bytes())?;
        let mut registers = [Value::Undefined; SLOTS];
        let mut returns = [(0usize, 0u8); LEVELS];
        let start = body.start as usize;
        let mut pc = start;
        let mut base = 0;
        let mut depth = 0;
        let at = usize::from(ins.b);
        let count = 2 + usize::from(ins.c.min(body.parameters));
        registers[..count].copy_from_slice(&self.frame.slots()[at..at + count]);
        let limit = budget.min(1024);
        let mut spent = 0;
        while spent < limit {
            spent += 1;
            let word = self.program.at(pc)?;
            pc += 1;
            let dst = usize::from(word.a);
            let frame = &mut registers[base..base + width];
            match word.op {
                Return => {
                    let result = frame[dst];
                    if depth == 0 {
                        self.nested_skip = None;
                        return Some((result, spent));
                    }
                    depth -= 1;
                    base -= width;
                    let (resume, target) = returns[depth];
                    registers[base + usize::from(target)] = result;
                    pc = resume;
                }
                Call => {
                    let src = usize::from(word.b);
                    let end = base + width * 2;
                    if depth + 1 >= LEVELS || end > SLOTS {
                        self.nested_skip = Some((index, caller, caller + depth as u16 + 1));
                        return None;
                    }
                    if self.calls.depth() + depth + 1 >= MAX_CALLERS
                        || self.program.tail_call(pc - 1)
                    {
                        return None;
                    }
                    let Value::Object(target) = frame[src] else {
                        return None;
                    };
                    if target != callee {
                        // A different function can finish as a pure leaf. Never
                        // inherit the caller's lexical environment or commit a store.
                        let CallTarget::Guest(other) = self.strings.call_target(target).ok()?
                        else {
                            return None;
                        };
                        let leaf = &self.program.functions()[usize::from(other.index)];
                        let leaf_environment = self
                            .calls
                            .scalar_environment(&self.strings, other.environment)?;
                        let size = usize::from(leaf.slots);
                        if leaf.cells != 0
                            || leaf.generator
                            || leaf.asynchronous
                            || leaf.derived
                            || leaf.class_constructor
                            || self.program.observes_arguments(other.index)
                            || (base + width + size) * size_of::<Slot>() > available
                        {
                            return None;
                        }
                        let count = 2 + usize::from(word.c.min(leaf.parameters));
                        let from = base + src;
                        let next = base + width;
                        let scratch = registers.get_mut(..next + size)?;
                        scratch.copy_within(from..from + count, next);
                        scratch[next + count..].fill(Value::Undefined);
                        let (value, cost) = Self::scalar_body(
                            &self.program,
                            &self.strings,
                            leaf.start as usize,
                            leaf_environment,
                            &mut scratch[next..],
                            limit - spent,
                            None,
                        )?;
                        spent += cost;
                        registers[base + dst] = value;
                        continue;
                    }
                    if end * size_of::<Slot>() > available {
                        return None;
                    }
                    let count = 2 + usize::from(word.c.min(body.parameters));
                    returns[depth] = (pc, word.a);
                    depth += 1;
                    let from = base + src;
                    base += width;
                    registers.copy_within(from..from + count, base);
                    registers[base + count..end].fill(Value::Undefined);
                    pc = start;
                }
                Jump | IfTrue | IfFalse => {
                    let taken = match (word.op, frame.get(dst)) {
                        (Jump, _) => true,
                        (_, Some(Value::Boolean(flag))) => *flag == (word.op == IfTrue),
                        _ => return None,
                    };
                    if taken {
                        pc = pc.checked_add(usize::try_from(word.displacement()).ok()?)?;
                    }
                }
                LoadCell => frame[dst] = self.strings.cell(environment?, word.b, word.c).ok()??,
                _ => frame[dst] = scalar::evaluate(word, frame, &self.program, &self.strings)?,
            }
        }
        None
    }
}
