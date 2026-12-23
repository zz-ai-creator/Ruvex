//! Ordered, budgeted regular expression search over UTF-16.
//! Unsupported productions are explicit and never treated as literal text.
#![no_std]
extern crate alloc;
use alloc::vec::Vec;
use core::ops::Range;
mod compile;
mod cycles;
mod emoji;
mod fold;
mod reference;
mod runs;
mod sets;

/// Query a generated Unicode range set without compiling a pattern.
/// Unknown property names are distinct from negative membership.
pub fn unicode_property(name: &str, ch: char) -> Option<bool> {
    let i = sets::NAMES.binary_search_by(|(s, ..)| s.cmp(&name)).ok()?;
    let (_, lo, hi) = sets::NAMES[i];
    let ranges = &sets::RANGES[lo as usize..hi as usize];
    let cp = u32::from(ch);
    let i = ranges.partition_point(|&(_, end)| end < cp);
    Some(ranges.get(i).is_some_and(|&(start, _)| start <= cp))
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Unsupported,
    Invalid,
    Limit,
    Allocation,
    Budget,
}
type Result<T> = core::result::Result<T, Error>;

#[derive(Clone, Copy)]
enum Test {
    Range(u32, u32),
    Choices(usize, usize),
    Property(u16, u16, bool),
    Digit,
    Space,
    Word,
    Dot,
}
#[derive(Clone, Copy)]
struct Predicate(Test, bool);
#[derive(Clone, Copy)]
enum Op {
    Consume(Predicate),
    Class(usize, usize, bool, bool),
    Set(usize, usize, bool),
    Start,
    End,
    Boundary(bool),
    Jump(usize),
    Fork(usize, usize),
    Repeat {
        body: usize,
        end: usize,
        lazy: bool,
    },
    Open(usize, usize, bool),
    Close(usize),
    Reference(usize, usize),
    Look {
        after: usize,
        negative: bool,
        backward: bool,
    },
    EndLook,
    Count {
        slot: u32,
        end: u32,
        min: u32,
        max: u32,
        lazy: bool,
    },
    EndCount(usize),
    Accept,
}

type Thread = (usize, usize, usize, usize);

// A thread owns only the tail of a persistent log. Forking does not copy
// captures, and abandoned alternatives never write the winning path's slots.
struct Mark {
    parent: usize,
    pc: usize,
    pos: usize,
}
#[derive(Default)]
struct History(Vec<Mark>);
impl History {
    fn record(&mut self, parent: usize, pc: usize, pos: usize) -> Result<usize> {
        if self.0.len() >= 131072 {
            return Err(Error::Limit);
        }
        push(&mut self.0, Mark { parent, pc, pos })?;
        Ok(self.0.len())
    }
    fn resolve(
        &mut self,
        pattern: &Pattern,
        mut tail: usize,
        fuel: &mut u64,
        groups: &mut Vec<Option<Range<usize>>>,
    ) -> Result<()> {
        // Reverse just the winning chain after all competing threads retire.
        let mut head = 0;
        while tail != 0 {
            spend(fuel)?;
            let link = &mut self.0[tail - 1].parent;
            let prev = *link;
            *link = head;
            head = tail;
            tail = prev;
        }
        *fuel = fuel
            .checked_sub(pattern.captures as u64)
            .ok_or(Error::Budget)?;
        groups
            .try_reserve_exact(pattern.captures)
            .map_err(|_| Error::Allocation)?;
        groups.resize(pattern.captures, None);
        while head != 0 {
            spend(fuel)?;
            let Mark { parent, pc, pos } = self.0[head - 1];
            match pattern.code[pc] {
                Op::Open(first, end, capturing) => {
                    *fuel = fuel
                        .checked_sub((end - first) as u64)
                        .ok_or(Error::Budget)?;
                    groups[first..end].fill(None);
                    if capturing {
                        groups[first] = Some(pos..pos);
                    }
                }
                Op::Close(index) => groups[index].as_mut().ok_or(Error::Invalid)?.end = pos,
                _ => return Err(Error::Invalid),
            }
            head = parent;
        }
        Ok(())
    }
}

/// Reusable search storage. Contains no references to programs or input text.
#[derive(Default)]
pub struct Scratch {
    seen: Vec<(usize, usize)>,
    current: Vec<Thread>,
    next: Vec<Thread>,
}
impl Scratch {
    pub fn reserved_bytes(&self) -> usize {
        self.seen.capacity() * size_of::<(usize, usize)>()
            + (self.current.capacity() + self.next.capacity()) * size_of::<Thread>()
    }
}

const IGNORE_CASE: u8 = 1;
const MULTILINE: u8 = 2;
const DOT_ALL: u8 = 4;

// Each instruction is compiled in one lexical context, even when a
// backtracking edge re-enters the middle of a modified group.
struct Scoped<'a> {
    pattern: &'a Pattern,
    ignore_case: bool,
    multiline: bool,
    dot_all: bool,
}
impl Scoped<'_> {
    fn class_member(
        &self,
        lo: usize,
        hi: usize,
        ordered: bool,
        cp: u32,
        fuel: &mut u64,
    ) -> Result<bool> {
        let mut tests = &self.members[lo..hi];
        if ordered && !self.ignore_case {
            while !tests.is_empty() {
                spend(fuel)?;
                let mid = tests.len() / 2;
                let Test::Range(a, b) = tests[mid].0 else {
                    unreachable!()
                };
                if cp < a {
                    tests = &tests[..mid];
                } else if cp > b {
                    tests = &tests[mid + 1..];
                } else {
                    return Ok(true);
                }
            }
        } else {
            for test in tests {
                spend(fuel)?;
                if test.matches(cp, self) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}
impl core::ops::Deref for Scoped<'_> {
    type Target = Pattern;
    fn deref(&self) -> &Pattern {
        self.pattern
    }
}
impl Pattern {
    fn scoped(&self, pc: usize) -> Scoped<'_> {
        let flags = self.modes.get(pc).copied().unwrap_or(self.flags);
        Scoped {
            pattern: self,
            ignore_case: flags & IGNORE_CASE != 0,
            multiline: flags & MULTILINE != 0,
            dot_all: flags & DOT_ALL != 0,
        }
    }
}
pub struct Pattern {
    code: Vec<Op>,
    members: Vec<Predicate>,
    singles: Vec<u32>,
    flags: u8,
    modes: Vec<u8>,
    unicode: bool,
    unicode_sets: bool,
    steps: Vec<compile::set::Step>,
    sticky: bool,
    captures: usize,
    targets: Vec<usize>,
    assertions: bool,
    counters: u32,
    names: Vec<(usize, alloc::string::String)>,
}

fn line(c: u32) -> bool {
    matches!(c, 10 | 13 | 0x2028 | 0x2029)
}
fn word(c: u32) -> bool {
    matches!(c,48..=57|65..=90|95|97..=122)
}
impl Predicate {
    fn matches(self, c: u32, p: &Scoped<'_>) -> bool {
        let yes = match self.0 {
            Test::Choices(lo, hi) => p.singles[lo..hi]
                .binary_search(&if p.ignore_case {
                    fold::representative(c)
                } else {
                    c
                })
                .is_ok(),
            Test::Range(a, b) => p.in_range(c, a, b),
            Test::Property(start, end, negative) => p.property(c, start, end, negative),
            Test::Digit => (48..=57).contains(&c),
            Test::Word => p.is_word(c),
            Test::Space => {
                line(c)
                    || matches!(
                        c,
                        9 | 11 | 12 | 32 | 160 | 0x1680 | 0x2000
                            ..=0x200a | 0x202f | 0x205f | 0x3000 | 0xfeff
                    )
            }
            Test::Dot => p.dot_all || !line(c),
        };
        yes != self.1
    }
}
fn spend(fuel: &mut u64) -> Result<()> {
    *fuel = fuel.checked_sub(1).ok_or(Error::Budget)?;
    Ok(())
}
fn push<T>(v: &mut Vec<T>, value: T) -> Result<()> {
    v.try_reserve(1).map_err(|_| Error::Allocation)?;
    v.push(value);
    Ok(())
}

impl Pattern {
    /// One-based capture numbers in declaration order, including disjoint alternatives.
    pub fn names(&self) -> impl ExactSizeIterator<Item = (usize, &str)> {
        self.names.iter().map(|(i, s)| (*i, s.as_str()))
    }
    pub fn has_captures(&self) -> bool {
        self.captures != 0
    }
    fn read(&self, input: &[u16], i: usize) -> Option<(u32, usize)> {
        let a = *input.get(i)?;
        if self.unicode
            && (0xd800..=0xdbff).contains(&a)
            && let Some(&b @ 0xdc00..=0xdfff) = input.get(i + 1)
        {
            return Some((
                0x10000 + ((u32::from(a) - 0xd800) << 10) + u32::from(b) - 0xdc00,
                2,
            ));
        }
        Some((a.into(), 1))
    }

    /// Find the leftmost prioritized match. Offsets and start are UTF-16 units.
    /// Each visited edge and tested class member consumes caller-owned fuel.
    pub fn find(
        &self,
        input: &[u16],
        start: usize,
        fuel: &mut u64,
    ) -> Result<Option<Range<usize>>> {
        self.find_with_scratch(input, start, fuel, &mut Scratch::default())
    }
    pub fn reserved_bytes(&self) -> usize {
        self.targets.capacity() * size_of::<usize>()
            + self.code.capacity() * size_of::<Op>()
            + self.modes.capacity()
            + self.steps.capacity() * size_of::<compile::set::Step>()
            + self.members.capacity() * size_of::<Predicate>()
            + self.names.capacity() * size_of::<(usize, alloc::string::String)>()
            + self.names.iter().map(|(_, s)| s.capacity()).sum::<usize>()
    }
    /// Clear all pending paths even after an interrupted search.
    pub fn find_with_scratch(
        &self,
        input: &[u16],
        start: usize,
        fuel: &mut u64,
        scratch: &mut Scratch,
    ) -> Result<Option<Range<usize>>> {
        self.search(input, start, fuel, scratch, None)
    }

    /// The returned range covers the full match. Group one occupies slot zero.
    /// Unmatched groups remain None, distinct from matched empty ranges.
    pub fn find_captures(
        &self,
        input: &[u16],
        start: usize,
        fuel: &mut u64,
        scratch: &mut Scratch,
        groups: &mut Vec<Option<Range<usize>>>,
    ) -> Result<Option<Range<usize>>> {
        groups.clear();
        let result = self.search(input, start, fuel, scratch, Some(groups));
        if result.is_err() {
            groups.clear();
        }
        result
    }
    fn search(
        &self,
        input: &[u16],
        start: usize,
        fuel: &mut u64,
        scratch: &mut Scratch,
        groups: Option<&mut Vec<Option<Range<usize>>>>,
    ) -> Result<Option<Range<usize>>> {
        let mut history = History::default();
        let mut winner = 0;
        let Scratch {
            seen,
            current,
            next,
        } = scratch;
        seen.clear();
        current.clear();
        next.clear();
        if start > input.len() {
            return Ok(None);
        }
        let mut pos = start;
        if self.unicode && pos > 0 && self.read(input, pos - 1).is_some_and(|(_, n)| n == 2) {
            pos -= 1;
        }

        if self.counters != 0 || self.assertions || !self.targets.is_empty() {
            return self.dependent(input, pos, fuel, groups);
        }
        if let [
            Op::Jump(1),
            Op::Jump(2),
            atom @ (Op::Consume(_) | Op::Class(..) | Op::Set(..)),
            Op::Accept,
        ] = self.code.as_slice()
            && self.modes.is_empty()
        {
            return self.scan_atom(*atom, input, pos, fuel);
        }
        if let Some(plan) = self.run_plan() {
            return self.scan_run(plan, input, pos, fuel);
        }
        seen.try_reserve_exact(self.code.len())
            .map_err(|_| Error::Allocation)?;
        seen.resize(self.code.len(), (usize::MAX, usize::MAX));

        let mut best = None;
        loop {
            // Earlier arrivals dominate later ones at the same instruction
            // because this executor has no capture-dependent transitions.
            if best.is_none() && (!self.sticky || pos <= start) {
                push(current, (0, pos, usize::MAX, 0))?;
            }
            current.reverse();
            let before = pos.checked_sub(1).map(|i| u32::from(input[i]));
            let read = self.read(input, pos);
            let after = read.map(|(c, _)| c);
            while let Some((mut pc, origin, mut guard, mut log)) = current.pop() {
                // Follow the preferred epsilon path in registers. Only pending
                // alternatives and consuming edges need a queue entry.
                loop {
                    spend(fuel)?;
                    if guard == pc || seen[pc] == (pos, guard) {
                        break;
                    }
                    seen[pc] = (pos, guard);
                    let scoped = self.scoped(pc);
                    let pass = match self.code[pc] {
                        Op::Open(..) | Op::Close(_) => {
                            if groups.is_some() {
                                log = history.record(log, pc, pos)?;
                            }
                            true
                        }
                        Op::Count { .. }
                        | Op::EndCount(_)
                        | Op::Reference(..)
                        | Op::Look { .. }
                        | Op::EndLook => {
                            return Err(Error::Invalid);
                        }
                        Op::Accept => {
                            winner = log;
                            best = Some(origin..pos);
                            current.clear();
                            break;
                        }
                        Op::Jump(to) => {
                            pc = to;
                            continue;
                        }
                        Op::Repeat { body, end, lazy } => {
                            // A successful optional iteration must consume input.
                            // A nested iteration either consumes (clearing every
                            // guard) or fails, leaving the skip path untouched.
                            let enter = (body, origin, end, log);
                            let skip = (end + 1, origin, guard, log);
                            let (first, second) = if lazy { (skip, enter) } else { (enter, skip) };
                            push(current, second)?;
                            pc = first.0;
                            guard = first.2;
                            continue;
                        }
                        Op::Fork(a, b) => {
                            push(current, (b, origin, guard, log))?;
                            pc = a;
                            continue;
                        }
                        Op::Start => {
                            before.is_none() || scoped.multiline && before.is_some_and(line)
                        }
                        Op::End => after.is_none() || scoped.multiline && after.is_some_and(line),
                        Op::Boundary(inv) => {
                            (before.is_some_and(|c| scoped.is_word(c))
                                != after.is_some_and(|c| scoped.is_word(c)))
                                != inv
                        }
                        Op::Consume(test) => {
                            if after.is_some_and(|c| test.matches(c, &scoped)) {
                                push(next, (pc + 1, origin, usize::MAX, log))?;
                            }
                            break;
                        }
                        Op::Set(lo, hi, inv) => {
                            if let Some(c) = after
                                && scoped.set_member(lo, hi, c, fuel)? != inv
                            {
                                push(next, (pc + 1, origin, usize::MAX, log))?;
                            }
                            break;
                        }
                        Op::Class(lo, hi, inv, ordered) => {
                            if let Some(c) = after {
                                let hit = scoped.class_member(lo, hi, ordered, c, fuel)?;
                                if hit != inv {
                                    push(next, (pc + 1, origin, usize::MAX, log))?;
                                }
                            }
                            break;
                        }
                    };
                    if !pass {
                        break;
                    }
                    pc += 1;
                }
            }
            if next.is_empty() && (best.is_some() || self.sticky) {
                break;
            }
            let Some((_, width)) = read else {
                break;
            };
            pos += width;
            core::mem::swap(current, next);
        }
        if best.is_some()
            && let Some(output) = groups
        {
            history.resolve(self, winner, fuel, output)?;
        }
        Ok(best)
    }
}
