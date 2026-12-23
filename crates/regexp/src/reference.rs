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

struct AssertionHead {
    backward: bool,
    first: (u32, u32, u64),
    second: Option<(u32, u32, u64)>,
}

impl Pattern {
    fn previous_unit(&self, text: &[u16], at: usize) -> Option<usize> {
        if at >= 2 && self.read(text, at - 2).is_some_and(|(_, w)| w == 2) {
            Some(at - 2)
        } else {
            at.checked_sub(1)
        }
    }

    fn next_test(&self, mut pc: usize) -> Option<(u32, u32, u64)> {
        for extra in 1..=8 {
            match *self.code.get(pc)? {
                Op::Jump(to) => pc = to,
                Op::Consume(Predicate(Test::Range(a, b), false)) => return Some((a, b, extra)),
                _ => return None,
            }
        }
        None
    }

    // Follow only the compulsory prefix of a positive assertion. In a
    // lookbehind the compiler links atoms in reverse execution order.
    // No alternative or capture writes may precede the tested scalar.
    #[inline(never)]
    fn assertion_head(&self) -> Option<AssertionHead> {
        if !self.assertions
            || self.sticky
            || !self.modes.is_empty()
            || self.flags & IGNORE_CASE != 0
        {
            return None;
        }
        let mut pc = 0;
        let mut direction = None;
        for visits in 1..=32 {
            match *self.code.get(pc)? {
                Op::Jump(to) => pc = to,
                Op::Look {
                    negative: false,
                    backward,
                    ..
                } if direction.is_none() => {
                    direction = Some(backward);
                    pc += 1;
                }
                Op::Consume(Predicate(Test::Range(lo, hi), false)) => {
                    // An unsuccessful assertion pays one more visit to unwind.
                    return Some(AssertionHead {
                        backward: direction?,
                        first: (lo, hi, visits + 1),
                        second: self.next_test(pc + 1),
                    });
                }
                Op::Class(a, b, false, _) if b == a + 1 => {
                    if let Predicate(Test::Range(lo, hi), false) = self.members[a] {
                        return Some(AssertionHead {
                            backward: direction?,
                            first: (lo, hi, visits + 2),
                            second: self.next_test(pc + 1),
                        });
                    }
                    return None;
                }
                _ => return None,
            }
        }
        None
    }

    #[inline(never)]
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
        if !self.sticky
            && self.modes.is_empty()
            && self.flags & IGNORE_CASE == 0
            && let Some(((lo, hi, cost), _)) = self.leading_range(true)
        {
            start = self.skip_range(text, start, (lo, hi, cost), fuel)?;
        }
        let head = self.assertion_head();
        let mut choices = Vec::new();
        let mut assertions = Vec::<Assertion>::new();
        loop {
            // Leave the missing-neighbor probe to the interpreter. A
            // backward assertion at i tests the scalar ending at i.
            if let Some(ref filter) = head
                && (!filter.backward || start > 0)
            {
                let mut at = if filter.backward {
                    self.previous_unit(text, start).ok_or(Error::Invalid)?
                } else {
                    start
                };
                loop {
                    at = self.skip_range(text, at, filter.first, fuel)?;
                    let Some((_, width)) = self.read(text, at) else {
                        if filter.backward {
                            return Ok(None);
                        }
                        start = at;
                        break;
                    };
                    if let Some((lo, hi, extra)) = filter.second {
                        let next = if filter.backward {
                            self.previous_unit(text, at)
                        } else {
                            Some(at + width)
                        };
                        if !next
                            .and_then(|n| self.read(text, n))
                            .is_some_and(|(cp, _)| (lo..=hi).contains(&cp))
                        {
                            runs::charge(fuel, filter.first.2 + extra)?;
                            at += width;
                            continue;
                        }
                    }
                    start = if filter.backward { at + width } else { at };
                    break;
                }
            }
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
                let scoped = self.scoped(pc);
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
                                    scoped.same_text(&text[range], &text[lo..lo + n])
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
                        Op::Start => pos == 0 || scoped.multiline && line(text[pos - 1].into()),
                        Op::End => pos == text.len() || scoped.multiline && line(text[pos].into()),
                        Op::Boundary(inv) => {
                            ((pos > 0 && scoped.is_word(text[pos - 1].into()))
                                != (pos < text.len() && scoped.is_word(text[pos].into())))
                                != inv
                        }
                        Op::Consume(_) | Op::Class(..) | Op::Set(..) => {
                            let unit = if backward {
                                self.previous_unit(text, pos)
                                    .and_then(|i| self.read(text, i))
                            } else {
                                self.read(text, pos)
                            };
                            if let Some((c, n)) = unit {
                                next.pos = if backward { pos - n } else { pos + n };
                                next.guard = UNSET;
                                match self.code[pc] {
                                    Op::Consume(test) => test.matches(c, &scoped),
                                    Op::Set(lo, hi, inv) => {
                                        scoped.set_member(lo, hi, c, fuel)? != inv
                                    }
                                    Op::Class(lo, hi, inv, ordered) => {
                                        scoped.class_member(lo, hi, ordered, c, fuel)? != inv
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assertion_filter_matches_ordered_search() {
        for expr in [
            "(?<=ab)c",
            "(?=ab)(ab)",
            "(?<=a[bc])d",
            "(?<=ab)(c)?",
            "(?<=😀b)c",
            "(?=😀b)c",
            "(?<=[a-z]b)c",
            "(?=ab)c",
            "(?<=[a-z])c",
            "(?=[a-c])a",
            "(?<=😀)(b)",
            "(?<=ab|c)d",
            "(?<!a)b",
            "(?<=a*)b",
            "(?<=(a))b",
        ] {
            for flags in ["", "u", "uy", "i"] {
                let fast = Pattern::compile(expr, flags).unwrap();
                if expr == "(?<=ab)c" && flags == "u" {
                    assert_eq!(fast.assertion_head().unwrap().first.0, 98);
                }
                let mut slow = Pattern::compile(expr, flags).unwrap();
                slow.modes.resize(slow.code.len(), slow.flags);
                for text in ["", "a", "abc", "bbcabc", "😀b", "😀😀", "abc😀bc", "abxabc"] {
                    let input: Vec<_> = text.encode_utf16().collect();
                    for start in 0..=input.len() {
                        for n in 0..=100 {
                            let run = |p: &Pattern| {
                                let mut f = n;
                                let mut groups = Vec::new();
                                let result = p.find_captures(
                                    &input,
                                    start,
                                    &mut f,
                                    &mut Scratch::default(),
                                    &mut groups,
                                );
                                (result, groups, f)
                            };
                            assert_eq!(run(&fast), run(&slow), "{expr}/{flags} {text} {start} {n}");
                        }
                    }
                }
            }
        }
    }
}
