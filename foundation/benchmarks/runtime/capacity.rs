//! Standalone capacity and lifetime controls. Run in an optimized build.
use ruvex_memory::{AdaptivePool, Block, StdVec};
use ruvex_table::{edits::Tail, positions::Identity};
use std::{hint::black_box, num::NonZeroU64, time::Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Name(NonZeroU64);
impl Identity for Name {
    fn identity(self) -> u64 {
        self.0.get()
    }
}
fn name(i: usize) -> Name {
    Name(NonZeroU64::new(i as u64 + 1).unwrap())
}
type Cell = [u64; 2];
const COUNT: usize = 1024;
fn measure(f: impl FnOnce()) -> u128 {
    let start = Instant::now();
    f();
    start.elapsed().as_nanos()
}
fn push(t: &mut Tail<Name>, i: usize, slot: u32) {
    let k = name(i);
    let (p, old) = t.probe(k);
    assert!(old.is_none());
    let p = t.prepare(k, p).unwrap();
    t.publish(k, p, slot);
}

fn layers(n: usize) {
    let mut src: Vec<_> = (0..COUNT).map(|_| StdVec::<Cell>::new()).collect();
    let alloc = measure(|| {
        for v in &mut src {
            v.try_reserve_exact(n).unwrap();
        }
    });
    for v in &mut src {
        v.resize_reserved(n, [7, 9]);
    }
    let mut dst: Vec<_> = (0..COUNT).map(|_| StdVec::<Cell>::new()).collect();
    for v in &mut dst {
        v.try_reserve_exact(2 * n).unwrap();
        v.resize_reserved(n, [0; 2]);
    }
    let copy = measure(|| {
        for (v, w) in dst.iter_mut().zip(&src) {
            v.copy_from_slice(w);
        }
    });
    black_box(&dst);
    let old: Vec<_> = src.iter().map(|v| v.as_ptr()).collect();
    let resize = measure(|| {
        for v in &mut src {
            v.try_reserve_exact(n).unwrap();
        }
    });
    let moved = src
        .iter()
        .zip(old)
        .filter(|(v, p)| v.as_ptr() != *p)
        .count();
    assert!(src.iter().zip(dst.iter()).all(|(a, b)| a[..] == b[..]));
    // Reindex already allocated names without moving their values.
    let mut tables: Vec<_> = (0..COUNT).map(|_| vec![0u32; n * 2]).collect();
    let rehash = measure(|| {
        for t in &mut tables {
            t.fill(0);
            let mask = t.len() - 1;
            for i in 0..n {
                let mut p = name(i).bucket(mask);
                while t[p] != 0 {
                    p = (p + 1) & mask;
                }
                t[p] = i as u32 + 1;
            }
        }
    });
    black_box(&tables);
    println!("layers {n} {alloc} {copy} {resize} {moved} {rehash}");
}

fn suffix(n: usize) {
    let mut tails: Vec<_> = (0..COUNT).map(|_| Tail::new()).collect();
    let build = measure(|| {
        for t in &mut tails {
            for i in 0..n {
                push(t, i, i as u32);
            }
        }
    });
    let b = tails[0].retained_bytes();
    let append = measure(|| {
        for t in &mut tails {
            push(t, n, n as u32);
        }
    });
    let a = tails[0].retained_bytes();
    let reuse = measure(|| {
        for t in &mut tails {
            for j in 0..32 {
                let (p, slot) = t.probe(name(n + j));
                t.remove(p);
                push(t, n + j + 1, slot.unwrap());
            }
        }
    });
    let c = tails[0].retained_bytes();
    for t in &tails {
        assert_eq!(t.probe(name(n + 32)).1, Some(n as u32));
    }
    let fifo = measure(|| {
        for t in &mut tails {
            for i in 0..n {
                let (p, slot) = t.probe(name(i));
                t.remove(p);
                push(t, n + 33 + i, slot.unwrap());
            }
        }
    });
    for t in &tails {
        assert!(
            t.entries()
                .iter()
                .filter_map(|e| e.name)
                .eq((n + 32..2 * n + 33).map(name))
        );
    }
    println!(
        "suffix {n} {build} {append} {reuse} {fifo} {b} {a} {c} {}",
        tails[0].retained_bytes()
    );
}
fn pool(n: usize, budget: usize) {
    let mut p = AdaptivePool::<Cell>::new(budget);
    let mut live = Vec::with_capacity(COUNT);
    let mut hits = 0;
    let mut sum = 0;
    let elapsed = measure(|| {
        for i in 0..8 {
            for j in 0..COUNT {
                let mut b = if budget == 0 {
                    Block::try_new(n).unwrap()
                } else if let Some(b) = p.take(n) {
                    hits += 1;
                    b
                } else {
                    Block::try_new(n).unwrap()
                };
                b.as_mut_slice().fill([i, j as u64]);
                live.push(b);
            }
            for b in live.drain(..) {
                sum += black_box(b.as_slice())[n - 1][1];
                if budget > 0 {
                    p.recycle(b);
                }
            }
        }
    });
    assert_eq!(sum, 4 * (COUNT * (COUNT - 1)) as u64);
    println!("pool {n} {budget} {elapsed} {hits} {}", p.retained_bytes());
}
fn main() {
    for n in [8, 16, 32, 64, 128] {
        layers(n);
        for width in [n - 1, n, n + 1] {
            suffix(width);
        }
        for b in [0, 256 * 1024, 4 * 1024 * 1024] {
            pool(n, b);
        }
    }
}
