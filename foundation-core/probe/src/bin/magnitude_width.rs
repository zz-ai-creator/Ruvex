//! Isolate allocation, initialization and signed magnitude costs by word count.
use ruvex_kernel::{
    bigint::{BigInt, Limits},
    primitive::Unary,
};
use std::{hint::black_box, time::Instant};
const LIMITS: Limits = Limits {
    words: 256,
    work: 2000000,
};
fn cost<T>(mut run: impl FnMut() -> T) -> u128 {
    for _ in 0..128 {
        black_box(run());
    }
    let start = Instant::now();
    for _ in 0..16384 {
        black_box(run());
    }
    start.elapsed().as_nanos()
}
fn main() {
    let mut args = std::env::args().skip(1);
    let live: usize = args.next().expect("expected live count").parse().unwrap();
    assert!((1..=1024).contains(&live));
    let only = args
        .next()
        .map(|x| x.parse::<usize>().expect("expected width"));
    assert!(only.is_none_or(|n| (3..=40).contains(&n)) && args.next().is_none());
    for n in 3..=40 {
        if only.is_some_and(|k| k != n) {
            continue;
        }
        let words = &[0x23456789u32; 40][..n];
        let held: Vec<_> = (1..live).map(|_| words.to_vec()).collect();
        let value = BigInt::from_words(false, words, LIMITS).unwrap();
        let raw = cost(|| Vec::<u32>::with_capacity(black_box(n)));
        let copy = cost(|| black_box(words).to_vec());
        let init = cost(|| BigInt::from_words(false, black_box(words), LIMITS).unwrap());
        let inv = cost(|| black_box(&value).unary(Unary::BitNot, LIMITS).unwrap());
        println!("{n} {live} {raw} {copy} {init} {inv}");
        black_box((held, value));
    }
}
