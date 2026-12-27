//! Shared workload clock. Each sample consumes its checksum and covers all
//! requested operations. Process setup and warm-up are outside the timer.
#![forbid(unsafe_code)]
use std::{hint::black_box, time::Instant};

pub fn next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e3779b97f4a7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^ (z >> 31)
}
pub fn shuffle<T>(v: &mut [T], seed: &mut u64) {
    for i in (1..v.len()).rev() {
        v.swap(i, next(seed) as usize % (i + 1));
    }
}
#[inline(never)]
pub fn measure(
    name: &str,
    arm: &str,
    operations: usize,
    retained: usize,
    reps: usize,
    mut f: impl FnMut() -> u64,
) {
    assert!(operations > 0 && reps > 0);
    let expected = black_box(f());
    assert_eq!(expected, black_box(f()));
    let start = Instant::now();
    let mut different = 0;
    for _ in 0..reps {
        different |= black_box(f()) ^ expected;
    }
    let elapsed = start.elapsed().as_nanos();
    assert_eq!(different, 0);
    println!("{name},{arm},{operations},{reps},{retained},{expected},{elapsed}");
}

#[cfg(test)]
mod runtime_storage;
