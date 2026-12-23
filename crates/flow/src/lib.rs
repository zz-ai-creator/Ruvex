//! Bounded, per-body simplification of compiler-generated register code.
//! The compiler verifies after rewriting. Image loading never enters this pass.
#![no_std]
extern crate alloc;
mod edges;
use alloc::vec::Vec;
pub use edges::direct_catch;
use ruvex_bytecode::{Decoded, MAX_WORDS, Op};

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Malformed,
    Allocation,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Fact {
    #[default]
    Unknown,
    Undefined,
    Null,
    Bool(bool),
    Number(u16),
}

impl Fact {
    fn same(self, other: Self, pool: &[f64]) -> bool {
        match (self, other) {
            (Self::Number(a), Self::Number(b)) => pool[a as usize] == pool[b as usize],
            _ => self == other,
        }
    }

    fn truth(self, pool: &[f64]) -> Option<bool> {
        match self {
            Self::Unknown => None,
            Self::Undefined | Self::Null => Some(false),
            Self::Bool(b) => Some(b),
            Self::Number(id) => {
                let n = pool[id as usize];
                Some(n != 0. && !n.is_nan())
            }
        }
    }
}

#[derive(Default, Clone, Copy)]
struct Mask([u64; 4]);

impl Mask {
    fn set(&mut self, r: u8) {
        self.0[usize::from(r / 64)] |= 1 << (r % 64);
    }
    fn has(self, r: u8) -> bool {
        self.0[usize::from(r / 64)] & (1 << (r % 64)) != 0
    }
    fn kill(&mut self, r: u8) -> bool {
        let word = &mut self.0[usize::from(r / 64)];
        let old = *word;
        *word &= !(1 << (r % 64));
        old != *word
    }
    fn join(&mut self, other: Self) {
        for (x, y) in self.0.iter_mut().zip(other.0) {
            *x |= y;
        }
    }
}

// Zero is an ordinary fallthrough. Before relocation a positive label
// identifies the live map of a target. The high bit marks discarded words.
const DROP: u32 = 1 << 31;
#[derive(Default)]
pub struct Pass {
    scratch: Vec<u32>,
    targets: Vec<Mask>,
}

struct Graph<'a> {
    labels: &'a mut [u32],
    handlers: &'a mut [u32],
    guarded: bool,
}

// Keep short bodies off the allocator. Larger buffers are reused across
// functions, and never retain graph state from a previous body.
fn buffer<'a, T: Copy + Default>(
    n: usize,
    inline: &'a mut [T],
    spill: &'a mut Vec<T>,
) -> Result<&'a mut [T], Error> {
    if n <= inline.len() {
        return Ok(&mut inline[..n]);
    }
    spill.clear();
    spill.try_reserve(n).map_err(|_| Error::Allocation)?;
    spill.resize(n, T::default());
    Ok(spill)
}

fn target(pc: usize, i: Decoded, len: usize) -> Result<usize, Error> {
    let pc = (pc as i64 + 1 + i64::from(i.displacement())) as usize;
    if pc >= len {
        return Err(Error::Malformed);
    }
    Ok(pc)
}

/// Cheap admission filter for the compiler. Reserve the graph only for a
/// possible static branch, constant comparison or overwritten literal.
/// No proof from this scan is used to transform code.
pub fn candidate(words: &[u32]) -> bool {
    let mut known = Mask::default();
    let mut last = None;
    let mut terminal = None;
    for (pc, &word) in words.iter().enumerate() {
        let [id, a, b, c] = word.to_le_bytes();
        if id == Op::Guard as u8 {
            return true;
        }
        if id == Op::Return as u8 || id == Op::Throw as u8 || id == Op::Raise as u8 {
            terminal = Some(pc)
        }
        if id == Op::Jump as u8 {
            let dest = (pc as i64 + 1 + i64::from((word as i32) >> 8)) as usize;
            if terminal.is_some_and(|exit| dest <= exit)
                || words.get(dest).is_some_and(|w| *w as u8 == Op::Jump as u8)
            {
                return true;
            }
        }
        if id <= Op::False as u8 || id == Op::BigInt as u8 {
            if last == Some(a) {
                return true;
            }
            known.set(a);
            last = Some(a);
            continue;
        }
        last = None;
        if id == Op::IfFalse as u8 || id == Op::IfTrue as u8 {
            // Conditional back edges also expose unreachable loop steps
            // after a terminal body. Preserve the same folding opportunity
            // as an unconditional jump to the loop header.
            let delta = i16::from_le_bytes([b, c]);
            if known.has(a)
                || terminal.is_some_and(|exit| pc as i64 + 1 + i64::from(delta) <= exit as i64)
            {
                return true;
            }
        }
        if (id == Op::StrictEq as u8
            || id == Op::StrictNe as u8
            || id == Op::Equal as u8
            || id == Op::NotEqual as u8)
            && known.has(b)
            && known.has(c)
        {
            return true;
        }
        if id == Op::Copy as u8 && known.has(b) {
            known.set(a)
        } else if (id == Op::IfFalse as u8 || id == Op::IfTrue as u8)
            || id == Op::Jump as u8
            || id == Op::Return as u8
        {
            known = Mask::default();
        } else {
            known.kill(a);
        }
    }
    false
}

impl Pass {
    /// Simplify one body at the end of the buffer. The caller discards
    /// partial output on failure. Do not pass untrusted images here.
    pub fn simplify(
        &mut self,
        code: &mut Vec<u32>,
        start: usize,
        pool: &[f64],
    ) -> Result<(), Error> {
        if code.len() > MAX_WORDS || start >= code.len() {
            return Err(Error::Malformed);
        }
        let words = &mut code[start..];
        let mut local = [0u32; 96];
        let (labels, handlers) =
            buffer(words.len() * 2, &mut local, &mut self.scratch)?.split_at_mut(words.len());
        let mut graph = Graph {
            labels,
            handlers,
            guarded: false,
        };
        graph.exceptions(words)?;
        graph.paths(words)?;
        let mut destinations = 0;
        let mut conditional = false;
        for (pc, &word) in words.iter().enumerate() {
            let i = Decoded::decode(word).ok_or(Error::Malformed)?;
            conditional |= matches!(i.op, Op::IfFalse | Op::IfTrue);
            if matches!(i.op, Op::Jump | Op::IfFalse | Op::IfTrue | Op::Guard)
                && word != Op::Jump.abc(0, 0, 0)
            {
                let next = target(pc, i, words.len())?;
                if graph.labels[next] == 0 {
                    destinations += 1;
                    graph.labels[next] = destinations as u32;
                }
            }
        }
        if conditional {
            graph.constants(words, pool)?;
        }
        let mut masks = [Mask::default(); 8];
        let targets = buffer(destinations, &mut masks, &mut self.targets)?;
        let count = graph.compact(words, targets)?;
        code.truncate(start + count);
        Ok(())
    }
}

impl Graph<'_> {
    fn constants(&self, words: &mut [u32], pool: &[f64]) -> Result<(), Error> {
        use Fact::*;
        // Timestamp each fact to forget a whole block in constant time.
        let mut facts = [(0u32, Unknown); 256];
        let mut block = 1usize;
        for (pc, word) in words.iter_mut().enumerate() {
            if self.labels[pc] != 0 {
                block = pc + 1
            }
            let i = Decoded::decode(*word).ok_or(Error::Malformed)?;
            let read = |r: u8| {
                let (tag, v) = facts[r as usize];
                if block as u32 == tag { v } else { Unknown }
            };
            if i.op == Op::Jump && i.displacement() == 0 {
                continue;
            }
            if matches!(i.op, Op::IfFalse | Op::IfTrue) {
                if let Some(b) = read(i.a).truth(pool) {
                    *word = Op::Jump
                        .branch(
                            0,
                            if b == (i.op == Op::IfTrue) {
                                i.displacement()
                            } else {
                                0
                            },
                        )
                        .ok_or(Error::Malformed)?;
                }
            }
            if matches!(
                i.op,
                Op::Jump
                    | Op::IfFalse
                    | Op::IfTrue
                    | Op::Return
                    | Op::Throw
                    | Op::Raise
                    | Op::BeginScript
            ) {
                block = pc + 2;
                continue;
            }
            let (_, dest) = i.register_effects().ok_or(Error::Malformed)?;
            let Some(r) = dest else { continue };
            let value = match i.op {
                Op::Empty => Undefined,
                Op::Null => Null,
                Op::True => Bool(true),
                Op::False => Bool(false),
                Op::Constant if usize::from(i.bc()) < pool.len() => Number(i.bc()),
                Op::Constant => return Err(Error::Malformed),
                Op::Copy => read(i.b),
                Op::Not => read(i.b).truth(pool).map_or(Unknown, |v| Bool(!v)),
                Op::Less | Op::AtMost | Op::Greater | Op::AtLeast => {
                    if let (Number(x), Number(y)) = (read(i.b), read(i.c)) {
                        let (x, y) = (pool[x as usize], pool[y as usize]);
                        Bool(match i.op {
                            Op::Less => x < y,
                            Op::AtMost => x <= y,
                            Op::Greater => x > y,
                            _ => x >= y,
                        })
                    } else {
                        Unknown
                    }
                }
                Op::StrictEq | Op::StrictNe | Op::Equal | Op::NotEqual => {
                    let (x, y) = (read(i.b), read(i.c));
                    if x == Unknown || y == Unknown {
                        Unknown
                    } else {
                        let equal = if matches!(i.op, Op::Equal | Op::NotEqual) {
                            // These facts are primitive and have no conversion hooks.
                            match (x, y) {
                                (Null | Undefined, Null | Undefined) => true,
                                (Number(n), Bool(b)) | (Bool(b), Number(n)) => {
                                    pool[n as usize] == f64::from(u8::from(b))
                                }
                                _ => x.same(y, pool),
                            }
                        } else {
                            x.same(y, pool)
                        };
                        Bool(equal == matches!(i.op, Op::StrictEq | Op::Equal))
                    }
                }
                _ => Unknown,
            };
            if let Bool(b) = value {
                *word = if b { Op::True } else { Op::False }.abc(r, 0, 0);
            }
            facts[r as usize] = (block as u32, value);
        }
        Ok(())
    }

    fn compact(&mut self, words: &mut [u32], targets: &mut [Mask]) -> Result<usize, Error> {
        let mut live = Mask::default();
        let mut removed = 0;
        let mut next_kept = words.len();
        for pc in (0..words.len()).rev() {
            let ins = Decoded::decode(words[pc]).ok_or(Error::Malformed)?;
            let label = self.labels[pc] as usize;
            let mut discard = false;
            match ins.op {
                Op::Jump
                    if ins.displacement() >= 0 && target(pc, ins, words.len())? <= next_kept =>
                {
                    discard = true
                }
                Op::IfFalse | Op::IfTrue | Op::Jump => {
                    let dest = target(pc, ins, words.len())?;
                    if ins.op == Op::Jump {
                        live = Mask::default()
                    }
                    if dest <= pc {
                        // Conservative loop cut. A full fixed point is still
                        // computed by the verifier on the resulting graph.
                        live = Mask([u64::MAX; 4]);
                    } else {
                        let id = (self.labels[dest] & !DROP) as usize;
                        if id == 0 {
                            return Err(Error::Malformed);
                        }
                        live.join(targets[id - 1]);
                    }
                }
                Op::Throw | Op::Raise | Op::Return => live = Mask::default(),
                _ => {}
            }
            let (reads, write) = ins.register_effects().ok_or(Error::Malformed)?;
            if let Some(r) = write {
                let used = live.kill(r);
                discard = !used
                    && matches!(
                        ins.op,
                        Op::Copy
                            | Op::True
                            | Op::False
                            | Op::Empty
                            | Op::Null
                            | Op::Constant
                            | Op::Text
                            | Op::BigInt
                    );
            }
            // Keep protected intervals nonempty and nested handler offsets
            // distinct. A surviving instruction can transfer before committing
            // its destination. Only the incoming exception register is defined.
            if self.guarded && (label != 0 || (pc > 0 && words[pc - 1] as u8 == Op::Guard as u8)) {
                discard = false;
            }
            if discard {
                self.labels[pc] |= DROP;
                removed += 1;
            } else {
                next_kept = pc;
                for r in reads {
                    live.set(r)
                }
                if let Some((landing, reg)) = self.handler(pc, words)? {
                    let id = (self.labels[landing] & !DROP) as usize;
                    if id == 0 {
                        return Err(Error::Malformed);
                    }
                    let mut abrupt = targets[id - 1];
                    abrupt.kill(reg);
                    live.join(abrupt);
                }
            }
            if label != 0 {
                targets[label - 1] = live
            }
        }
        if removed == 0 {
            return Ok(words.len());
        }
        let mut next = 0u32;
        for label in self.labels.iter_mut() {
            let flag = *label & DROP;
            *label = next | flag;
            next += u32::from(flag == 0);
        }
        for pc in 0..words.len() {
            let dst = self.labels[pc];
            if dst & DROP != 0 {
                continue;
            }
            let word = words[pc];
            let i = Decoded::decode(word).ok_or(Error::Malformed)?;
            words[dst as usize] = if matches!(i.op, Op::IfFalse | Op::IfTrue | Op::Jump | Op::Guard)
            {
                let dest = target(pc, i, words.len())?;
                let delta = (self.labels[dest] & !DROP) as i32 - dst as i32 - 1;
                i.op.branch(if i.op == Op::Jump { 0 } else { i.a }, delta)
                    .ok_or(Error::Malformed)?
            } else {
                word
            };
        }
        Ok(next as usize)
    }
}

#[cfg(test)]
mod tests;
