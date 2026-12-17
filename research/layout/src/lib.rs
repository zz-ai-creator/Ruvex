//! Arithmetic trace shared by the encoding and allocation experiments.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;
use alloc::vec::Vec;

#[derive(Clone, Copy, Debug)]
pub struct Word {
    pub kind: u8,
    pub out: u16,
    pub x: u16,
    pub y: u16,
}
#[derive(Clone, Copy, Debug)]
pub struct Rng(pub u32);
impl Rng {
    pub fn draw(&mut self) -> u32 {
        let mut n = self.0;
        n ^= n << 13;
        n ^= n >> 17;
        n ^= n << 5;
        self.0 = n;
        n
    }
}
pub const fn arithmetic(tag: u8, x: u32, y: u32) -> u32 {
    match tag {
        0 => x.wrapping_add(y),
        1 => x.wrapping_sub(y),
        2 => x.wrapping_mul(y | 1),
        3 => x ^ y,
        _ => x.rotate_left(y),
    }
}
pub fn trace(count: usize, width: u16, dependence: bool, seed: u32) -> Vec<Word> {
    assert!(width > 1);
    let mut rng = Rng(seed);
    let mut last = 0;
    (0..count)
        .map(|_| {
            let op = Word {
                kind: (rng.draw() % 5) as u8,
                out: rng.draw() as u16 % width,
                x: if dependence {
                    last
                } else {
                    rng.draw() as u16 % width
                },
                y: rng.draw() as u16 % width,
            };
            last = op.out;
            op
        })
        .collect()
}
pub fn seed_lanes(width: u16) -> Vec<u32> {
    let mut rng = Rng(0x9e3779b9);
    (0..width).map(|_| rng.draw()).collect()
}
pub fn fold(words: &[u32]) -> u64 {
    words.iter().fold(0xcbf29ce484222325u64, |x, &v| {
        (x ^ u64::from(v)).wrapping_mul(0x100000001b3)
    })
}
