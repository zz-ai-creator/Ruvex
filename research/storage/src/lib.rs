//! Value representation, code unit and record layout experiments.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;
use alloc::{collections::BTreeMap, vec::Vec};
use core::hint::black_box;
pub mod tracing;

#[derive(Clone, Copy, Debug)]
pub enum Scalar {
    Number(f64),
    Index(u32),
}
// An immediate bit pattern stores an index, never a machine address.
const INDEX: u64 = 0x7ff9_0000_0000_0000;
#[derive(Clone, Copy)]
pub struct Bits(u64);
impl Bits {
    pub fn put(x: Scalar) -> Self {
        Self(match x {
            Scalar::Number(n) if n.is_nan() => 0x7ff8_0000_0000_0000,
            Scalar::Number(n) => n.to_bits(),
            Scalar::Index(i) => INDEX | i as u64,
        })
    }
    pub fn read(self) -> Scalar {
        if self.0 & 0xffff_ffff_0000_0000 == INDEX {
            Scalar::Index(self.0 as u32)
        } else {
            Scalar::Number(f64::from_bits(self.0))
        }
    }
}
fn step(value: Scalar) -> Scalar {
    match value {
        Scalar::Number(n) => Scalar::Number(n * 0.9999 + 0.03125),
        Scalar::Index(i) => Scalar::Index(i.wrapping_mul(1234567).wrapping_add(31)),
    }
}
fn checksum(values: impl Iterator<Item = Scalar>) -> u64 {
    values.fold(0u64, |a, x| a.rotate_left(11) ^ Bits::put(x).0)
}
pub fn values(len: usize, rounds: usize, packed: bool) -> u64 {
    let make = |i: usize| {
        if i.wrapping_mul(0x963c297b) & 31 < 7 {
            Scalar::Index(i as u32)
        } else {
            Scalar::Number(i as f64)
        }
    };
    if packed {
        let mut v: Vec<_> = (0..len).map(|i| Bits::put(make(i))).collect();
        for _ in 0..rounds {
            for x in black_box(&mut v) {
                *x = Bits::put(step(x.read()));
            }
        }
        checksum(v.into_iter().map(Bits::read))
    } else {
        let mut v: Vec<_> = (0..len).map(make).collect();
        for _ in 0..rounds {
            for x in black_box(&mut v) {
                *x = step(*x);
            }
        }
        checksum(v.into_iter())
    }
}

pub struct Records {
    raw: Vec<[u32; 8]>,
    maps: Vec<BTreeMap<u8, u32>>,
}
impl Records {
    pub fn new(n: usize) -> Self {
        let raw: Vec<[u32; 8]> = (0..n)
            .map(|i| core::array::from_fn(|k| (i as u32).rotate_left(k as u32) ^ 183))
            .collect();
        let maps = raw
            .iter()
            .map(|v| (0..8u8).map(|k| (k, v[k as usize])).collect())
            .collect();
        Self { raw, maps }
    }
    pub fn lookup(&self, n: usize, dictionary: bool) -> u64 {
        let mut sum = 0u64;
        for i in 0..n {
            let obj = (i * 71) % self.raw.len();
            let key = (i * 37) & 7;
            let value = if dictionary {
                self.maps[obj][&(key as u8)]
            } else {
                self.raw[obj][key]
            };
            sum = sum.wrapping_add(u64::from(value));
        }
        sum
    }
}

fn chunks(len: usize) -> Vec<[u8; 8]> {
    let mut state = 0x752e_41bau32;
    (0..len)
        .map(|_| {
            core::array::from_fn(|_| {
                state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                (state >> 24) as u8
            })
        })
        .collect()
}
enum Units {
    Wide(Vec<u16>),
    Latin(Vec<u8>),
}
fn flatten(input: &[[u8; 8]], variant: u8) -> Units {
    let len = input.len() * 8;
    match variant {
        0 => {
            let mut units = Vec::<u16>::with_capacity(len);
            for chunk in input {
                units.extend(chunk.iter().copied().map(u16::from));
            }
            Units::Wide(units)
        }
        1 => {
            let mut units = Vec::with_capacity(len);
            for chunk in input {
                units.extend_from_slice(chunk);
            }
            Units::Latin(units)
        }
        _ => {
            let leaves: Vec<_> = input.iter().collect();
            let mut units = Vec::with_capacity(len);
            for leaf in black_box(leaves) {
                units.extend_from_slice(leaf);
            }
            Units::Latin(units)
        }
    }
}
fn digest<T: Copy + Into<u64>>(units: &[T], seed: u64) -> u64 {
    units.iter().fold(seed, |acc, &unit| {
        (acc ^ unit.into()).wrapping_mul(0x100000001b3)
    })
}
pub fn text(len: usize, rounds: usize, variant: u8) -> u64 {
    let input = chunks(len);
    let mut sum = 0xcbf29ce484222325;
    for k in 0..rounds {
        let units = flatten(black_box(&input), variant);
        let seed = sum ^ (k as u64);
        sum = match black_box(units) {
            Units::Wide(v) => digest(&v, seed),
            Units::Latin(v) => digest(&v, seed),
        };
    }
    sum
}

#[test]
fn text_order_and_corruption() {
    for n in [1, 5, 128, 131] {
        let original = chunks(n);
        let expected: Vec<u16> = original.iter().flatten().map(|&x| u16::from(x)).collect();
        for mode in 0..=2 {
            let observed = match flatten(&original, mode) {
                Units::Wide(v) => v,
                Units::Latin(v) => v.into_iter().map(u16::from).collect(),
            };
            assert_eq!(observed, expected);
            let mut corrupt = observed.clone();
            for i in [0, 4 * n, 8 * n - 1] {
                corrupt[i] ^= 1;
                assert_ne!(digest(&observed, 7), digest(&corrupt, 7));
                corrupt[i] ^= 1;
            }
        }
    }
    assert_ne!(text(131, 2048, 1), 2096128);
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn payloads_cannot_forge_indices() {
        for high in [0x7ff8, 0x7ff9, 0xfff8, 0xfff9, 0, 0x8000, 0x7ff0, 0xfff0] {
            for low in [0, 1, u32::MAX as u64] {
                let n = f64::from_bits((high << 48) | low);
                let Scalar::Number(back) = Bits::put(Scalar::Number(n)).read() else {
                    panic!()
                };
                assert!(n.to_bits() == back.to_bits() || n.is_nan() && back.is_nan());
            }
        }
        assert!(matches!(
            Bits::put(Scalar::Index(u32::MAX)).read(),
            Scalar::Index(u32::MAX)
        ));
    }
}
