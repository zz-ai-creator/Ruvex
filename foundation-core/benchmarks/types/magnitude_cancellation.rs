//! Repeated independent results with cancelling or surviving high words.
use ruvex_kernel::{
    bigint::{BigInt, Buffers, Limits},
    primitive::Binary,
};
use std::{hint::black_box, time::Instant};

fn main() {
    let seed = std::env::args().nth(1).unwrap().parse::<u32>().unwrap() | 1;
    let limits = Limits {
        words: 256,
        work: 100000,
    };
    for n in [3, 4, 8, 16, 32, 64, 128] {
        let digits = vec![seed; n];
        let x = BigInt::from_words(false, &digits, limits).unwrap();
        for keep in [0, 1, 2, 3, n] {
            let mut other = digits.clone();
            for d in &mut other[..keep] {
                *d ^= 1;
            }
            let y = BigInt::from_words(false, &other, limits).unwrap();
            let mut pool = Buffers::<1>::new(n);
            let mut run = || {
                let v = black_box(&x)
                    .binary_in(Binary::Xor, black_box(&y), limits, &mut pool)
                    .unwrap();
                let len = black_box(&v).words().len();
                pool.recycle(v);
                len
            };
            for _ in 0..128 {
                assert_eq!(run(), keep);
            }
            let start = Instant::now();
            let sum: usize = (0..16384).map(|_| run()).sum();
            let elapsed = start.elapsed().as_nanos();
            assert_eq!(sum, keep * 16384);
            assert!(pool.retained_words() <= n);
            println!("{n} {keep} {elapsed} {sum} {}", pool.retained_words());
        }
    }
}
