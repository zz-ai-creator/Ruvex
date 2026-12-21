//! Exceptional and ordinary control edges for one emitted register body.
use super::{Decoded, Error, Graph, Op, target};

const NEEDED: u32 = 1 << 31;
const NEXT: u32 = Op::Jump.abc(0, 0, 0);

fn decode(word: u32) -> Result<Decoded, Error> {
    Decoded::decode(word).ok_or(Error::Malformed)
}

// Keep every effect or coercion unless the interpreter cannot throw a
// guest exception. In particular, a call may throw from a nested frame.
fn quiet(op: Op) -> bool {
    matches!(
        op,
        Op::Empty
            | Op::True
            | Op::False
            | Op::Null
            | Op::Text
            | Op::Constant
            | Op::BigInt
            | Op::Copy
            | Op::Jump
            | Op::IfFalse
            | Op::IfTrue
            | Op::Return
            | Op::Not
    )
}

impl Graph<'_> {
    /// A marker points to the first instruction outside its protected range.
    /// Store parent PC + 1 so zero represents an unguarded instruction.
    pub(super) fn exceptions(&mut self, words: &mut [u32]) -> Result<(), Error> {
        if !words.iter().any(|w| *w as u8 == Op::Guard as u8) {
            return Ok(());
        }
        let mut current = 0u32;
        let mut end = words.len();
        for pc in 0..words.len() {
            if pc == end {
                current = self.handlers[current as usize - 1] & !NEEDED;
                end = if current == 0 {
                    words.len()
                } else {
                    let g = current as usize - 1;
                    target(g, decode(words[g])?, words.len())?
                };
            }
            self.handlers[pc] = current;
            let i = decode(words[pc])?;
            if i.op == Op::Guard {
                let next = target(pc, i, words.len())?;
                if next <= pc + 1 || next >= end {
                    return Err(Error::Malformed);
                }
                current = pc as u32 + 1;
                end = next;
            } else if current != 0 && !quiet(i.op) {
                let g = current as usize - 1;
                if i.op == Op::Throw && i.a == decode(words[g])?.a {
                    // An explicit guest value is already in the handler input.
                    // No coercion, materialization or intervening cleanup.
                    words[pc] = Op::Jump
                        .branch(0, (end - pc - 1) as i32)
                        .ok_or(Error::Malformed)?;
                } else {
                    self.handlers[g] |= NEEDED;
                }
            }
        }
        let mut retained = false;
        for pc in (0..words.len()).rev() {
            if words[pc] as u8 != Op::Guard as u8 {
                continue;
            }
            let parent = self.handlers[pc];
            if parent & NEEDED == 0 {
                words[pc] = NEXT;
            } else {
                retained = true;
                let outer = parent & !NEEDED;
                if outer != 0 {
                    self.handlers[outer as usize - 1] |= NEEDED;
                }
            }
        }
        if !retained {
            return Ok(());
        }
        self.guarded = true;
        // Forward order resolves the effective parent of each eliminated
        // marker exactly once, including at nested handler entries.
        for pc in 0..words.len() {
            let parent = self.handlers[pc] & !NEEDED;
            self.handlers[pc] = if parent != 0 && words[parent as usize - 1] == NEXT {
                self.handlers[parent as usize - 1]
            } else {
                parent
            };
        }
        Ok(())
    }

    pub(super) fn handler(&self, pc: usize, words: &[u32]) -> Result<Option<(usize, u8)>, Error> {
        if !self.guarded {
            return Ok(None);
        }
        let parent = self.handlers[pc];
        if parent == 0 {
            return Ok(None);
        }
        let g = parent as usize - 1;
        let marker = decode(words[g])?;
        Ok(Some((target(g, marker, words.len())?, marker.a)))
    }

    /// Bypass a bounded chain of ordinary jumps. Keep a cyclic edge as
    /// a paid back edge and keep a conditional if its new offset is too wide.
    fn thread(words: &mut [u32]) -> Result<(), Error> {
        for pc in 0..words.len() {
            let i = decode(words[pc])?;
            if !matches!(i.op, Op::Jump | Op::IfFalse | Op::IfTrue) || words[pc] == NEXT {
                continue;
            }
            let mut next = target(pc, i, words.len())?;
            for _ in 0..8 {
                let j = decode(words[next])?;
                if j.op != Op::Jump || next == pc {
                    break;
                }
                let dest = target(next, j, words.len())?;
                if dest == next {
                    break;
                }
                next = dest;
            }
            let reg = if i.op == Op::Jump { 0 } else { i.a };
            if let Some(w) = i.op.branch(reg, next as i32 - pc as i32 - 1) {
                words[pc] = w;
            }
        }
        Ok(())
    }

    /// Before target allocation, reuse labels for reachability and handlers
    /// for the worklist. Never erase the linker's terminal return. An edge
    /// into a protected interval requires the full exception graph.
    pub(super) fn paths(&mut self, words: &mut [u32]) -> Result<(), Error> {
        if self.guarded {
            return Ok(());
        }
        Self::thread(words)?;
        if !words[..words.len() - 1].iter().any(|w| {
            let op = *w as u8;
            (*w != NEXT && op == Op::Jump as u8)
                || op == Op::Return as u8
                || op == Op::Throw as u8
                || op == Op::Raise as u8
        }) {
            return Ok(());
        }
        self.labels[0] = 1;
        self.handlers[0] = 0;
        let mut pending = 1;
        while pending != 0 {
            pending -= 1;
            let pc = self.handlers[pending] as usize;
            let i = decode(words[pc])?;
            let mut add = |next: usize| {
                if self.labels[next] == 0 {
                    self.labels[next] = 1;
                    self.handlers[pending] = next as u32;
                    pending += 1;
                }
            };
            if matches!(i.op, Op::IfFalse | Op::IfTrue | Op::Jump) {
                add(target(pc, i, words.len())?);
            }
            if !matches!(i.op, Op::Jump | Op::Return | Op::Throw | Op::Raise) {
                if pc + 1 >= words.len() {
                    return Err(Error::Malformed);
                }
                add(pc + 1);
            }
        }
        for pc in 0..words.len() - 1 {
            if self.labels[pc] == 0 {
                words[pc] = NEXT
            }
        }
        self.labels.fill(0);
        Ok(())
    }
}

/// During emission, the only external entry of a structured try is its
/// first marker. If straight-line code always exits into the next catch,
/// pass the thrown value directly and skip creating either branch.
/// Zero words inside may be unresolved transfers. Reject them even if they
/// would decode as a valid literal. Bound the work under deep nesting.
pub fn direct_catch(region: &mut [u32], payload: u8) -> Option<usize> {
    if !(3..=64).contains(&region.len())
        || region[0] != 0
        || region[1] != Op::Empty.abc(payload, 0, 0)
    {
        return None;
    }
    let last = region.len() - 1;
    let exit = Decoded::decode(region[last])?;
    if exit.op != Op::Throw {
        return None;
    }
    let mut initialized = false;
    for &word in &region[2..last] {
        let i = Decoded::decode(word)?;
        if word == 0
            || !quiet(i.op)
            || matches!(i.op, Op::Jump | Op::IfFalse | Op::IfTrue | Op::Return)
        {
            return None;
        }
        if !initialized {
            let (mut reads, write) = i.register_effects()?;
            if reads.any(|r| r == payload) {
                return None;
            }
            initialized = write == Some(payload);
        }
    }
    let mut n = last - 2;
    if exit.a == payload && !initialized {
        return None;
    }
    region.copy_within(2..last, 0);
    if exit.a != payload {
        region[n] = Op::Copy.abc(payload, exit.a, 0);
        n += 1;
    }
    Some(n)
}
