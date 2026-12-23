//! Execution facts rebuilt after verification. Neither source nor an image
//! can assert that a call is safe to replace.
use super::*;

// A return register plus one is at most 256. A distinct sentinel marks
// the call word itself and must never propagate to an incoming jump.
const TAIL: u16 = u16::MAX;
const DIRECT_RESULT: u8 = 8;
const OBSERVES_ARGUMENTS: u8 = 1;
const WRITES_CELL: u8 = 2;
const NONTERMINAL_WRITE: u8 = 4;

#[derive(Debug, Default)]
pub(super) struct Transfers {
    // Return registers and forward jumps are scratch facts for the reverse
    // pass. Only TAIL is queried by the interpreter.
    returns: Vec<u16>,
    flags: Vec<u8>,
}

impl Program {
    pub(super) fn plan_transfers(&mut self) -> Result<(), Invalid> {
        if self.functions.len() <= 1 {
            return Ok(());
        }
        let err = Invalid {
            pc: 0,
            fault: Fault::Allocation,
        };
        let mut returns = Vec::new();
        // Callback argument retention applies in both language modes.
        // Only strict functions need the per-instruction tail-call table.
        if self
            .functions
            .iter()
            .skip(1)
            .any(|f| f.strict && !f.suspends())
        {
            returns
                .try_reserve_exact(self.words.len())
                .map_err(|_| err)?;
            returns.resize(self.words.len(), 0);
        }
        let mut flags = Vec::new();
        flags
            .try_reserve_exact(self.functions.len())
            .map_err(|_| err)?;
        flags.resize(self.functions.len(), 0);
        flags[0] = OBSERVES_ARGUMENTS | WRITES_CELL | NONTERMINAL_WRITE;
        let mut end = self.words.len();
        for (index, f) in self.functions.iter().enumerate().skip(1).rev() {
            let start = f.start as usize;
            let first = self.at(start).expect("verified entry");
            if first.op == Op::Return
                || (start + 1 < end
                    && self
                        .at(start + 1)
                        .is_some_and(|d| d.op == Op::Return && d.a == first.a))
            {
                flags[index] |= DIRECT_RESULT;
            }
            for pc in (start..end).rev() {
                let ins = self.at(pc).expect("verified opcode");
                if matches!(ins.op, Op::Arguments | Op::Rest) {
                    flags[index] |= OBSERVES_ARGUMENTS;
                }
                if matches!(ins.op, Op::StoreCell | Op::InitCell) {
                    flags[index] |= WRITES_CELL;
                    if ins.op != Op::StoreCell
                        || pc + 1 >= end
                        || self.at(pc + 1).expect("verified opcode").op != Op::Return
                    {
                        flags[index] |= NONTERMINAL_WRITE;
                    }
                }
                if f.strict && !f.suspends() {
                    returns[pc] = match ins.op {
                        Op::Return => u16::from(ins.a) + 1,
                        Op::Jump if ins.displacement() >= 0 => {
                            match returns[pc + 1 + ins.displacement() as usize] {
                                TAIL => 0,
                                dest => dest,
                            }
                        }
                        Op::Call
                        | Op::CallList
                        | Op::EvalCall
                        | Op::StrictEvalCall
                        | Op::EvalList
                        | Op::StrictEvalList
                            if pc + 1 < end
                                && returns[pc + 1] == u16::from(ins.a) + 1
                                && self.handler(pc).is_none() =>
                        {
                            TAIL
                        }
                        _ => 0,
                    };
                }
            }
            end = start;
        }
        self.transfers = Transfers { returns, flags };
        Ok(())
    }

    /// Only verified strict functions, with exactly the call result returned
    /// and no local catch or pending cleanup that might intercept the call.
    #[inline]
    pub fn tail_call(&self, pc: usize) -> bool {
        self.transfers.returns.get(pc) == Some(&TAIL)
    }

    #[inline]
    pub fn observes_arguments(&self, function: u16) -> bool {
        self.transfers
            .flags
            .get(usize::from(function))
            .is_none_or(|flags| flags & OBSERVES_ARGUMENTS != 0)
    }

    /// Entry returns immediately or returns the first destination.
    /// The interpreter must still check purity, inputs and available fuel.
    #[inline]
    pub fn direct_result(&self, function: u16) -> bool {
        self.transfers
            .flags
            .get(usize::from(function))
            .is_some_and(|v| v & DIRECT_RESULT != 0)
    }

    /// A write followed by further work cannot retire atomically with Return.
    #[inline]
    pub fn has_nonterminal_write(&self, function: u16) -> bool {
        self.transfers
            .flags
            .get(usize::from(function))
            .is_none_or(|flags| flags & NONTERMINAL_WRITE != 0)
    }

    /// Avoid speculative read-only execution for closures with cell writes.
    #[inline]
    pub fn writes_cell(&self, function: u16) -> bool {
        self.transfers
            .flags
            .get(usize::from(function))
            .is_none_or(|flags| flags & WRITES_CELL != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn a_jump_to_a_tail_call_is_not_a_jump_to_a_return() {
        let entry = Function {
            slots: 1,
            ..Function::default()
        };
        let mut body = Function {
            start: 2,
            slots: 3,
            strict: true,
            ..Function::default()
        };
        for strict in [true, false] {
            body.strict = strict;
            let code = Program::verify_unit(
                body.slots,
                vec![
                    Op::Empty.abc(0, 0, 0),
                    Op::Return.abc(0, 0, 0),
                    Op::Call.abc(2, 0, 0),
                    Op::Jump.branch(0, 0).unwrap(),
                    Op::Call.abc(2, 0, 0),
                    Op::Jump.branch(0, 0).unwrap(),
                    Op::Return.abc(2, 0, 0),
                ],
                vec![],
                vec![],
                vec![],
                vec![entry, body],
            )
            .unwrap();
            for pc in 0..=code.words().len() {
                assert_eq!(code.tail_call(pc), strict && pc == 4);
            }
            assert!(!code.tail_call(usize::MAX));
        }
    }
}
