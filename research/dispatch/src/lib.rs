//! Same unsigned data flow, different instruction records and dispatch strategies.
//! All formats are internal to this laboratory. No external decoding.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;
use alloc::{vec, vec::Vec};
use core::mem::size_of;
use study_layout::{Word, arithmetic, fold, seed_lanes};

type Handler = fn(u32, u32) -> u32;
const TABLE: [Handler; 5] = [
    |x, y| x.wrapping_add(y),
    |x, y| x.wrapping_sub(y),
    |x, y| x.wrapping_mul(y | 1),
    |x, y| x ^ y,
    u32::rotate_left,
];
fn pack(op: Word) -> u32 {
    u32::from(op.kind) | u32::from(op.out) << 8 | u32::from(op.x) << 16 | u32::from(op.y) << 24
}
fn issue(op: Word, bank: &mut [u32]) {
    let a = bank[op.x as usize];
    let b = bank[op.y as usize];
    bank[op.out as usize] = arithmetic(op.kind, a, b);
}
fn compact(bits: u32, bank: &mut [u32]) {
    let a = bank[(bits >> 16 & 255) as usize];
    let b = bank[(bits >> 24) as usize];
    bank[(bits >> 8 & 255) as usize] = arithmetic(bits as u8, a, b);
}

pub enum Tape {
    Direct(Vec<Word>),
    Bytes(Vec<u8>),
    Indirect(Vec<Word>),
    Extended(Vec<u32>),
    Cached(Vec<(Word, bool)>),
}
impl Tape {
    pub fn encode(raw: &[Word]) -> [(&'static str, Self); 5] {
        let mut bytes = Vec::new();
        let mut packed = Vec::new();
        let mut previous = None;
        let mut cached = vec![];
        for &op in raw {
            assert!(op.kind < 5);
            cached.push((op, previous == Some(op.x)));
            previous = Some(op.out);
            if op.x.max(op.y).max(op.out) < 256 {
                let bits = pack(op);
                packed.push(bits);
                bytes.extend(bits.to_le_bytes());
            } else {
                bytes.push(op.kind | 128);
                for n in [op.out, op.x, op.y] {
                    bytes.extend(n.to_le_bytes());
                }
                packed.push(u32::from(op.kind) | 128 | (u32::from(op.out) << 16));
                packed.push(u32::from(op.x) | (u32::from(op.y) << 16));
            }
        }
        [
            ("direct", Self::Direct(raw.to_vec())),
            ("word", Self::Extended(packed)),
            ("bytes", Self::Bytes(bytes)),
            ("fn_table", Self::Indirect(raw.to_vec())),
            ("last_result", Self::Cached(cached)),
        ]
    }
    pub fn size(&self) -> usize {
        match self {
            Self::Direct(t) | Self::Indirect(t) => t.len() * size_of::<Word>(),
            Self::Extended(t) => t.len() * 4,
            Self::Bytes(t) => t.len(),
            Self::Cached(t) => t.len() * size_of::<(Word, bool)>(),
        }
    }
    pub fn run(&self, width: u16, rounds: usize) -> u64 {
        let mut bank = seed_lanes(width);
        for _ in 0..rounds {
            match self {
                Self::Direct(t) => {
                    for &op in t {
                        issue(op, &mut bank);
                    }
                }
                Self::Indirect(t) => {
                    for &op in t {
                        let a = bank[op.x as usize];
                        let b = bank[op.y as usize];
                        bank[op.out as usize] = TABLE[op.kind as usize](a, b);
                    }
                }
                Self::Extended(t) => {
                    let mut it = t.iter();
                    while let Some(&bits) = it.next() {
                        if bits & 128 == 0 {
                            compact(bits, &mut bank);
                        } else {
                            let wide = *it.next().unwrap();
                            issue(
                                Word {
                                    kind: bits as u8 & 127,
                                    out: (bits >> 16) as u16,
                                    x: wide as u16,
                                    y: (wide >> 16) as u16,
                                },
                                &mut bank,
                            );
                        }
                    }
                }
                Self::Bytes(t) => {
                    let mut pc = 0;
                    while pc < t.len() {
                        if t[pc] & 128 == 0 {
                            compact(
                                u32::from_le_bytes(t[pc..pc + 4].try_into().unwrap()),
                                &mut bank,
                            );
                            pc += 4;
                        } else {
                            let get = |i: usize| u16::from_le_bytes([t[pc + i], t[pc + i + 1]]);
                            issue(
                                Word {
                                    kind: t[pc] & 127,
                                    out: get(1),
                                    x: get(3),
                                    y: get(5),
                                },
                                &mut bank,
                            );
                            pc += 7;
                        }
                    }
                }
                Self::Cached(t) => {
                    let mut acc = 0;
                    for &(op, hit) in t {
                        let a = if hit { acc } else { bank[op.x as usize] };
                        acc = arithmetic(op.kind, a, bank[op.y as usize]);
                        bank[op.out as usize] = acc;
                    }
                }
            }
        }
        fold(&bank)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn odd_lengths_and_wide_names() {
        for n in [2, 23, 256, 257, 768] {
            for dependent in [true, false] {
                let words = study_layout::trace(703, n, dependent, 83629);
                let tapes = Tape::encode(&words);
                let reference = tapes[0].1.run(n, 11);
                for (tag, tape) in tapes {
                    assert_eq!(tape.run(n, 11), reference, "{tag}");
                }
            }
        }
    }
}
