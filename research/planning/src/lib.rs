//! Compare virtual names and last-use recycling on the same generated DAG.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;
use alloc::{vec, vec::Vec};
use core::hint::black_box;
use study_layout::{Rng, Word, arithmetic};

pub struct Schedule {
    items: Vec<Word>,
    pub width: usize,
    result: u16,
}
impl Schedule {
    pub fn expression(len: u16, seed: u32) -> Self {
        assert!(len > 1 && len < 60000);
        let mut rng = Rng(seed);
        let items = (2..len + 2)
            .map(|i| Word {
                kind: (rng.draw() % 5) as u8,
                out: i,
                x: i - 1,
                y: i - 1 - (rng.draw() as u16 % i.min(23)),
            })
            .collect();
        Self {
            items,
            width: len as usize + 2,
            result: len + 1,
        }
    }
    pub fn recycle(&self) -> Self {
        let mut last = vec![None; self.width];
        for (pc, w) in self.items.iter().enumerate() {
            last[w.x as usize] = Some(pc);
            last[w.y as usize] = Some(pc);
        }
        let mut map = vec![0; self.width];
        map[1] = 1;
        let mut free = Vec::new();
        let mut width = 2u16;
        let items = self
            .items
            .iter()
            .enumerate()
            .map(|(pc, w)| {
                let x = map[w.x as usize];
                let y = map[w.y as usize];
                if last[w.x as usize] == Some(pc) {
                    free.push(x);
                }
                if w.x != w.y && last[w.y as usize] == Some(pc) {
                    free.push(y);
                }
                let out = free.pop().unwrap_or_else(|| {
                    width += 1;
                    width - 1
                });
                map[w.out as usize] = out;
                Word {
                    kind: w.kind,
                    out,
                    x,
                    y,
                }
            })
            .collect();
        Self {
            items,
            width: width as usize,
            result: map[self.result as usize],
        }
    }
    pub fn run(&self, repeats: u32) -> u64 {
        let mut regs = vec![0; self.width];
        let mut acc = 0;
        for i in 0..repeats {
            regs[0] = black_box(i);
            regs[1] = black_box(i ^ 0xa583ba);
            for op in &self.items {
                regs[op.out as usize] =
                    arithmetic(op.kind, regs[op.x as usize], regs[op.y as usize]);
            }
            acc ^= (regs[self.result as usize] as u64).rotate_left(i % 64);
        }
        acc
    }
}
#[inline(never)]
fn callee(args: &[u32]) -> u32 {
    args.iter()
        .fold(41u32, |s, &x| s.rotate_left(9).wrapping_add(x))
}
pub fn calls(width: usize, repeats: u32, strategy: u8) -> u64 {
    let mut arguments = vec![1; width];
    let mut scratch = Vec::with_capacity(width);
    let mut result = 0u32;
    for n in 0..repeats {
        arguments[(n as usize) % width] = n ^ result;
        let args = black_box(arguments.as_slice());
        result = match strategy {
            0 => callee(&black_box(args.to_vec())),
            1 => {
                scratch.clear();
                scratch.extend_from_slice(args);
                callee(black_box(&scratch))
            }
            _ => callee(args),
        };
    }
    result as u64
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aliases_keep_last_reads() {
        for seed in 1..20 {
            let expr = Schedule::expression(4096, seed);
            let dense = expr.recycle();
            assert!(dense.width <= 25);
            assert_eq!(expr.run(5), dense.run(5));
        }
    }
    #[test]
    fn calling_conventions_agree() {
        for width in [1, 3, 29] {
            assert_eq!(calls(width, 131, 0), calls(width, 131, 1));
            assert_eq!(calls(width, 131, 0), calls(width, 131, 2));
        }
    }
}
