//! Alternate independent magnitudes under tight and loose spare budgets.
//! Run with a nonzero seed and optionally --match to use capacity hints.
use ruvex_kernel::{
    bigint::{BigInt, Buffers, Limits},
    primitive::Unary,
};
use std::{hint::black_box, time::Instant};
fn main() {
    let matching = match std::env::args().nth(2).as_deref() {
        None => false,
        Some("--match") => true,
        _ => panic!("expected --match"),
    };
    let seed = std::env::args().nth(1).unwrap().parse::<u32>().unwrap();
    let limits = Limits {
        words: 512,
        work: 100000,
    };
    for widths in [
        [32; 8],
        [128; 8],
        [4, 128, 4, 128, 4, 128, 4, 128],
        [96, 3, 52, 16, 72, 27, 31, 9],
        [128, 127, 126, 125, 124, 123, 122, 121],
    ] {
        let inputs = widths.map(|n| BigInt::from_words(false, &vec![seed | 1; n], limits).unwrap());
        let tight = widths.iter().sum::<usize>();
        for budget in [tight, 1024] {
            for order in 0..3 {
                let mut spare = Buffers::<8>::new(budget);
                let mut sums = 0usize;
                let mut state = seed;
                let start = Instant::now();
                for pass in 0..4096 {
                    state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                    let offset = match order {
                        0 => 0,
                        1 => pass % 8,
                        _ => (state >> 29) as usize,
                    };
                    let result: [_; 8] = std::array::from_fn(|i| {
                        let x = black_box(&inputs[(i + offset) % 8]);
                        if matching {
                            spare.prefer_capacity(x.words().len());
                        }
                        x.unary_in(Unary::Negate, limits, &mut spare).unwrap()
                    });
                    for x in black_box(result) {
                        sums = sums
                            .wrapping_mul(31)
                            .wrapping_add(x.words().len())
                            .wrapping_add(x.words()[0] as usize);
                        spare.recycle(x);
                    }
                }
                let elapsed = start.elapsed().as_nanos();
                assert!(spare.retained_words() <= budget);
                println!(
                    "{} {} {} {} {} {}",
                    widths[0],
                    budget,
                    order,
                    elapsed,
                    sums,
                    spare.retained_words()
                );
            }
        }
    }
}
