//! Execution facts rebuilt after verification. Neither source nor an image
//! can assert that a call is safe to replace.
use super::*;

// A return register plus one is at most 256. A distinct sentinel marks
// the call word itself and must never propagate to an incoming jump.
const TAIL: u16 = u16::MAX;

#[derive(Debug, Default)]
pub(super) struct Transfers {
    // Return registers and forward jumps are scratch facts for the reverse
    // pass. Only TAIL is queried by the interpreter.
    returns: Vec<u16>,
    inputs: Vec<bool>,
}

impl Program {
    pub(super) fn plan_transfers(&mut self) -> Result<(), Invalid> {
        if !self.functions.iter().skip(1).any(|f| f.strict) {
            return Ok(());
        }
        let err = Invalid {
            pc: 0,
            fault: Fault::Allocation,
        };
        let mut returns = Vec::new();
        returns
            .try_reserve_exact(self.words.len())
            .map_err(|_| err)?;
        returns.resize(self.words.len(), 0);
        let mut inputs = Vec::new();
        inputs
            .try_reserve_exact(self.functions.len())
            .map_err(|_| err)?;
        inputs.resize(self.functions.len(), false);
        let mut end = self.words.len();
        for (index, f) in self.functions.iter().enumerate().skip(1).rev() {
            let start = f.start as usize;
            for pc in (start..end).rev() {
                let ins = self.at(pc).expect("verified opcode");
                if matches!(ins.op, Op::Arguments | Op::Rest) {
                    inputs[index] = true;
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
        self.transfers = Transfers { returns, inputs };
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
            .inputs
            .get(usize::from(function))
            .copied()
            .unwrap_or(true)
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
