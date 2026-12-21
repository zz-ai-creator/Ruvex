//! Capture-dependent transitions cannot merge at a common instruction.
//! Keep ordered alternatives and reversible capture assignments off the
//! native call stack. Assertions, counters and references use this path.
use super::*;

const UNSET: usize = usize::MAX;
const MAX_RECORDS: usize = 65536;
type Pair = (usize, usize);

#[derive(Default)]
struct Registers {
    values: Vec<Pair>,
    undo: Vec<(usize, Pair)>,
}
impl Registers {
    fn write(&mut self, id: usize, new: Pair) -> Result<()> {
        let current = &mut self.values[id];
        if *current != new {
            if self.undo.len() >= MAX_RECORDS {
                return Err(Error::Limit);
            }
            push(&mut self.undo, (id, *current))?;
            *current = new;
        }
        Ok(())
    }
    fn restore(&mut self, checkpoint: usize, fuel: &mut u64) -> Result<()> {
        while self.undo.len() > checkpoint {
            spend(fuel)?;
            let (id, pair) = self.undo.pop().ok_or(Error::Invalid)?;
            self.values[id] = pair;
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct State {
    pc: usize,
    pos: usize,
    guard: usize,
}

struct Assertion {
    resume: State,
    alternatives: usize,
    checkpoint: usize,
    negative: bool,
    backward: bool,
}

impl Pattern {
    pub(super) fn dependent(
        &self,
        text: &[u16],
        mut start: usize,
        fuel: &mut u64,
        groups: Option<&mut Vec<Option<Range<usize>>>>,
    ) -> Result<Option<Range<usize>>> {
        let mut regs = Registers::default();
        let slots = self.captures + self.counters as usize;
        *fuel = fuel.checked_sub(slots as u64).ok_or(Error::Budget)?;
        regs.values
            .try_reserve_exact(slots)
            .map_err(|_| Error::Allocation)?;
        regs.values.resize(slots, (UNSET, UNSET));
        let mut choices = Vec::new();
        let mut assertions = Vec::<Assertion>::new();
        loop {
            let mut next = State {
                pc: 0,
                pos: start,
                guard: UNSET,
            };
            'run: loop {
                spend(fuel)?;
                let State { pc, pos, guard } = next;
                next.pc += 1;
                let backward = assertions.last().is_some_and(|frame| frame.backward);
                let pass = if pc == guard {
                    false
                } else {
                    match self.code[pc] {
                        Op::Count { .. } | Op::EndCount(_) => {
                            let head = if let Op::EndCount(h) = self.code[pc] {
                                h
                            } else {
                                pc
                            };
                            let Op::Count {
                                slot,
                                end,
                                min,
                                max,
                                lazy,
                            } = self.code[head]
                            else {
                                return Err(Error::Invalid);
                            };
                            let id = self.captures + slot as usize;
                            // Only optional iterations must advance the cursor. Rollback
                            // restores the count and cursor along with the captures.
                            let (done, from) = if pc == head {
                                (0, pos)
                            } else {
                                regs.values[id]
                            };
                            if pc != head && done >= min as usize && from == pos {
                                false
                            } else {
                                let count = done + usize::from(pc != head);
                                let stop = State {
                                    pc: end as usize + 1,
                                    ..next
                                };
                                if count == max as usize {
                                    next = stop;
                                } else {
                                    regs.write(id, (count, pos))?;
                                    let enter = State {
                                        pc: head + 1,
                                        ..next
                                    };
                                    next = enter;
                                    if count >= min as usize {
                                        if choices.len() >= MAX_RECORDS {
                                            return Err(Error::Limit);
                                        }
                                        let fallback = if lazy {
                                            next = stop;
                                            enter
                                        } else {
                                            stop
                                        };
                                        push(&mut choices, (fallback, regs.undo.len()))?;
                                    }
                                }
                                true
                            }
                        }
                        Op::Look {
                            after,
                            negative,
                            backward,
                        } => {
                            push(
                                &mut assertions,
                                Assertion {
                                    resume: State { pc: after, ..next },
                                    alternatives: choices.len(),
                                    checkpoint: regs.undo.len(),
                                    backward,
                                    negative,
                                },
                            )?;
                            next.guard = UNSET;
                            true
                        }
                        Op::EndLook => {
                            let frame = assertions.pop().ok_or(Error::Invalid)?;
                            // The first success commits the assertion: alternatives inside
                            // cannot be revisited by a later failure outside.
                            choices.truncate(frame.alternatives);
                            next = frame.resume;
                            if frame.negative {
                                regs.restore(frame.checkpoint, fuel)?;
                            }
                            !frame.negative
                        }
                        Op::Accept => {
                            if let Some(out) = groups {
                                *fuel = fuel
                                    .checked_sub(self.captures as u64)
                                    .ok_or(Error::Budget)?;
                                out.try_reserve_exact(self.captures)
                                    .map_err(|_| Error::Allocation)?;
                                out.extend(
                                    regs.values[..self.captures]
                                        .iter()
                                        .map(|&(a, b)| (b != UNSET).then_some(a..b)),
                                );
                            }
                            return Ok(Some(start..pos));
                        }
                        Op::Jump(to) => {
                            next.pc = to;
                            true
                        }
                        Op::Fork(..) | Op::Repeat { .. } => {
                            if choices.len() >= MAX_RECORDS {
                                return Err(Error::Limit);
                            }
                            let (first, second) = match self.code[pc] {
                                Op::Fork(a, b) => {
                                    (State { pc: a, ..next }, State { pc: b, ..next })
                                }
                                Op::Repeat { body, end, lazy } => {
                                    let enter = State {
                                        pc: body,
                                        guard: end,
                                        ..next
                                    };
                                    let skip = State {
                                        pc: end + 1,
                                        ..next
                                    };
                                    if lazy { (skip, enter) } else { (enter, skip) }
                                }
                                _ => unreachable!(),
                            };
                            push(&mut choices, (second, regs.undo.len()))?;
                            next = first;
                            true
                        }
                        Op::Open(first, end, capturing) => {
                            for id in first..end {
                                spend(fuel)?;
                                regs.write(
                                    id,
                                    if id == first && capturing {
                                        (pos, UNSET)
                                    } else {
                                        (UNSET, UNSET)
                                    },
                                )?;
                            }
                            true
                        }
                        Op::Close(id) => {
                            let from = regs.values[id].0;
                            regs.write(id, (from.min(pos), from.max(pos)))?;
                            true
                        }
                        Op::Reference(lo, hi) => {
                            // An unmatched or still-open group matches the empty string.
                            let mut span = None;
                            for &id in &self.targets[lo..hi] {
                                spend(fuel)?;
                                let (a, b) = regs.values[id];
                                if b != UNSET {
                                    span = Some(a..b);
                                    break;
                                }
                            }
                            if let Some(range) = span
                                && !range.is_empty()
                            {
                                let n = range.len();
                                if n > if backward { pos } else { text.len() - pos } {
                                    false
                                } else {
                                    *fuel = fuel.checked_sub(n as u64).ok_or(Error::Budget)?;
                                    let lo = if backward { pos - n } else { pos };
                                    next.pos = if backward { lo } else { lo + n };
                                    next.guard = UNSET;
                                    self.same_text(&text[range], &text[lo..lo + n])
                                        && !(self.unicode
                                            && next.pos > 0
                                            && self
                                                .read(text, next.pos - 1)
                                                .is_some_and(|(_, width)| width == 2))
                                }
                            } else {
                                true
                            }
                        }
                        Op::Start => pos == 0 || self.multiline && line(text[pos - 1].into()),
                        Op::End => pos == text.len() || self.multiline && line(text[pos].into()),
                        Op::Boundary(inv) => {
                            ((pos > 0 && self.is_word(text[pos - 1].into()))
                                != (pos < text.len() && self.is_word(text[pos].into())))
                                != inv
                        }
                        Op::Consume(_) | Op::Class(..) | Op::Set(..) => {
                            let unit = if backward {
                                if pos >= 2 && self.read(text, pos - 2).is_some_and(|(_, n)| n == 2)
                                {
                                    self.read(text, pos - 2)
                                } else {
                                    pos.checked_sub(1).and_then(|i| self.read(text, i))
                                }
                            } else {
                                self.read(text, pos)
                            };
                            if let Some((c, n)) = unit {
                                next.pos = if backward { pos - n } else { pos + n };
                                next.guard = UNSET;
                                match self.code[pc] {
                                    Op::Consume(test) => test.matches(c, self),
                                    Op::Set(lo, hi, inv) => {
                                        self.set_member(lo, hi, c, fuel)? != inv
                                    }
                                    Op::Class(lo, hi, inv) => {
                                        let mut found = false;
                                        for test in &self.members[lo..hi] {
                                            spend(fuel)?;
                                            if test.matches(c, self) {
                                                found = true;
                                                break;
                                            }
                                        }
                                        found != inv
                                    }
                                    _ => unreachable!(),
                                }
                            } else {
                                false
                            }
                        }
                    }
                };
                if !pass {
                    while assertions
                        .last()
                        .is_some_and(|f| f.alternatives == choices.len())
                    {
                        spend(fuel)?;
                        let frame = assertions.pop().ok_or(Error::Invalid)?;
                        regs.restore(frame.checkpoint, fuel)?;
                        if frame.negative {
                            next = frame.resume;
                            continue 'run;
                        }
                    }
                    let Some((fallback, mark)) = choices.pop() else {
                        break;
                    };
                    regs.restore(mark, fuel)?;
                    next = fallback;
                }
            }
            if self.sticky || start == text.len() {
                return Ok(None);
            }
            regs.restore(0, fuel)?;
            start += self.read(text, start).ok_or(Error::Invalid)?.1;
        }
    }
}
