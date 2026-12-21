//! A class expression uses one Boolean register per nesting level. No
//! recursion or set materialization is needed while matching a code point.
use super::*;

#[derive(Clone, Copy, PartialEq, Default)]
enum OpKind {
    #[default]
    First,
    Union,
    Intersection,
    Difference,
}

#[derive(Clone, Copy)]
pub(crate) struct Step {
    register: u8,
    kind: OpKind,
    operand: Option<Predicate>,
    invert: bool,
}

impl Pattern {
    pub(crate) fn set_member(&self, lo: usize, hi: usize, c: u32, fuel: &mut u64) -> Result<bool> {
        let mut values = 0u128;
        for step in &self.steps[lo..hi] {
            spend(fuel)?;
            let bit = 1u128 << step.register;
            let rhs = match step.operand {
                Some(test) => test.matches(c, self),
                None => values & (bit << 1) != 0,
            } != step.invert;
            let lhs = values & bit != 0;
            let yes = match step.kind {
                OpKind::First => rhs,
                OpKind::Union => lhs || rhs,
                OpKind::Intersection => lhs && rhs,
                OpKind::Difference => lhs && !rhs,
            };
            if yes { values |= bit } else { values &= !bit }
        }
        Ok(values & 1 != 0)
    }
}

#[derive(Default)]
struct Level {
    kind: OpKind,
    negative: bool,
    ready: bool,
}

impl Builder<'_> {
    fn set_atom(&mut self) -> Result<Predicate> {
        let c = self.read()?;
        if "()[]{}/-|".contains(c)
            || ("!#$%&*+,.:;<=>?@^~\u{60}".contains(c) && self.s.starts_with(c))
        {
            return Err(Invalid);
        }
        self.predicate(c, true)
    }
    pub(super) fn set_class(&mut self) -> Result<()> {
        let start = self.p.steps.len();
        let mut levels = Vec::new();
        push(
            &mut levels,
            Level {
                negative: self.take('^'),
                ..Level::default()
            },
        )?;
        loop {
            let depth = levels.len() - 1;
            let state = &mut levels[depth];
            if self.take(']') {
                let negative = state.negative;
                if !state.ready {
                    if state.kind != OpKind::First {
                        return Err(Invalid);
                    }
                    // No code point has this value.
                    push(
                        &mut self.p.steps,
                        Step {
                            register: depth as u8,
                            kind: OpKind::First,
                            operand: Some(single(0x110000)),
                            invert: false,
                        },
                    )?;
                }
                levels.pop();
                let Some(parent) = levels.last_mut() else {
                    self.emit(Op::Set(start, self.p.steps.len(), negative))?;
                    return Ok(());
                };
                push(
                    &mut self.p.steps,
                    Step {
                        register: (depth - 1) as u8,
                        kind: parent.kind,
                        operand: None,
                        invert: negative,
                    },
                )?;
                parent.ready = true;
                continue;
            }
            if state.ready {
                let operation = if self.s.starts_with("&&") {
                    if self.s.starts_with("&&&") {
                        return Err(Invalid);
                    }
                    self.s = &self.s[2..];
                    OpKind::Intersection
                } else if self.s.starts_with("--") {
                    self.s = &self.s[2..];
                    OpKind::Difference
                } else {
                    OpKind::Union
                };
                if state.kind != OpKind::First && state.kind != operation {
                    return Err(Invalid);
                }
                state.kind = operation;
                state.ready = false;
            }
            if self.take('[') {
                if depth >= 95 {
                    return Err(Limit);
                }
                push(
                    &mut levels,
                    Level {
                        negative: self.take('^'),
                        ..Level::default()
                    },
                )?;
                continue;
            }
            if self.s.starts_with("\\q{") {
                return Err(Unsupported);
            }
            let mut test = self.set_atom()?;
            if !self.s.starts_with("--") && self.take('-') {
                let end = self.set_atom()?;
                let (Test::Range(a, _), Test::Range(b, _)) = (test.0, end.0) else {
                    return Err(Invalid);
                };
                if a > b || !matches!(state.kind, OpKind::First | OpKind::Union) {
                    return Err(Invalid);
                }
                // Ranges only occur in union productions.
                let kind = state.kind;
                state.kind = OpKind::Union;
                test = Predicate(Test::Range(a, b), false);
                push(
                    &mut self.p.steps,
                    Step {
                        register: depth as u8,
                        kind,
                        operand: Some(test),
                        invert: false,
                    },
                )?;
            } else {
                push(
                    &mut self.p.steps,
                    Step {
                        register: depth as u8,
                        kind: state.kind,
                        operand: Some(test),
                        invert: false,
                    },
                )?;
            }
            state.ready = true;
        }
    }
}
