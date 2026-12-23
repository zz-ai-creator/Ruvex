//! Numeric CFG analysis. Function backedges converge by union of slot kinds. A slot at a join can contain several possible kinds.
use super::*;
const INPUT: u8 = 1;
const NUMBER: u8 = 2;
const BOOL: u8 = 4;
type Kinds = [u8; 256];

fn merge(dest: &mut Option<Box<Kinds>>, source: &Kinds) {
    if let Some(old) = dest {
        for (a, b) in old.iter_mut().zip(source) {
            *a |= *b
        }
    } else {
        *dest = Some(Box::new(*source))
    }
}
impl Region {
    fn return_input(&mut self, a: u8, state: &Kinds) -> Option<()> {
        let kinds = state[a as usize];
        if a == 255 || kinds & BOOL != 0 {
            return None;
        }
        if kinds & INPUT != 0 && !self.inputs.contains(&a) {
            self.inputs.push(a)
        }
        Some(())
    }
    pub(super) fn forward(mut self, program: &Code<'_>, start: usize, end: usize) -> Option<Self> {
        use Op::*;
        let count = end - start;
        let mut feedback = alloc::vec![None;count];
        // Revisit joins until backedges add no new type. Bound compile work.
        for _ in 0..8 {
            let mut incoming = feedback.clone();
            self.ops.clear();
            self.constants.clear();
            self.inputs.clear();
            self.outputs.clear();
            self.cells.clear();
            let mut changed = false;
            merge(&mut incoming[0], &[INPUT; 256]);
            let branch = program.at(end - 1)?;
            let leaf = branch.op == Return;
            for i in 0..count - 1 {
                let mut state = incoming[i].take()?;
                let d = program.at(start + i)?;
                let mut k = 0.;
                let mut kind = NUMBER;
                let reads = match d.op {
                    Jump | IfTrue | IfFalse => {
                        if d.op != Jump && state[d.a as usize] != BOOL {
                            let kind = state[d.a as usize];
                            if !self.disabled.enabled(27) || d.a == 255 || kind & BOOL != 0 {
                                return None;
                            }
                            if kind & INPUT != 0 && !self.inputs.contains(&d.a) {
                                self.inputs.push(d.a);
                            }
                        }
                        let next = (i + 1).checked_add_signed(d.displacement() as isize)?;
                        if !leaf && next >= count && d.op == Jump && self.disabled.enabled(28) {
                            self.side_exit = true;
                            self.ops.push(d);
                            self.constants.push(0.);
                            continue;
                        }
                        if next > count - 2 + usize::from(leaf) {
                            return None;
                        }
                        if next <= i {
                            if !leaf {
                                return None;
                            }
                            let before = feedback[next].clone();
                            merge(&mut feedback[next], &state);
                            changed |= before != feedback[next];
                            self.cyclic = true;
                        } else {
                            merge(&mut incoming[next], &state);
                        }
                        kind = 0;
                        0
                    }
                    Return if leaf => {
                        self.return_input(d.a, &state)?;
                        self.ops.push(d);
                        self.constants.push(0.);
                        continue;
                    }
                    Empty if leaf => {
                        kind = BOOL | INPUT;
                        0
                    }
                    Constant => {
                        k = program.constant(d.bc())?;
                        0
                    }
                    LoadCell => {
                        self.cells.push(i);
                        0
                    }
                    Less | AtMost | Greater | AtLeast | Equal | StrictEq | NotEqual | StrictNe => {
                        kind = BOOL;
                        2
                    }
                    BitNot | Copy | ToNumeric | Positive | Increment | Decrement | Negate => 1,
                    BitAnd | BitOr | BitXor | ShiftLeft | ShiftRight | LogicalRight | Plus
                    | Minus | Times | Quotient => 2,
                    _ => return None,
                };
                for reg in [d.b, d.c].into_iter().take(reads) {
                    let value = state[reg as usize];
                    if reg == 255 || value & BOOL != 0 {
                        return None;
                    }
                    if value & INPUT != 0 && !self.inputs.contains(&reg) {
                        self.inputs.push(reg)
                    }
                }
                if kind != 0 {
                    if d.a == 255 {
                        return None;
                    }
                    state[d.a as usize] = kind;
                    if d.a != branch.a && !self.outputs.contains(&d.a) {
                        self.outputs.push(d.a)
                    }
                }
                if d.op != Jump {
                    merge(&mut incoming[i + 1], &state)
                }
                self.ops.push(d);
                self.constants.push(k);
            }
            if changed {
                continue;
            }
            let last = incoming.pop()??;
            if leaf {
                self.return_input(branch.a, &last)?;
                self.outputs.clear();
                self.outputs.push(branch.a);
                self.ops.push(branch);
                self.control_flow = true;
                return Some(self);
            }
            if self.inputs.contains(&branch.a) {
                return None;
            }
            for &reg in &self.outputs {
                let types = last[reg as usize];
                if types & BOOL != 0 {
                    // An ambiguous exit type would need a runtime tag. Reject before entry.
                    if types != BOOL || self.inputs.contains(&reg) {
                        return None;
                    }
                    self.booleans.push(reg);
                } else if types & INPUT != 0 && !self.inputs.contains(&reg) {
                    self.inputs.push(reg)
                }
            }
            self.ops.push(branch);
            self.control_flow = true;
            return Some(self);
        }
        None
    }
}
