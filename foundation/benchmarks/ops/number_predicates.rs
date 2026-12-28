//! Independent Number predicate throughput with a per-element truncation oracle.
use ruvex_kernel::{primitive::Predicate, value::Scalar};
use std::{hint::black_box, time::Instant};

fn measure<const SAFE: bool>(input: &[Scalar<'_>]) -> (u128, usize) {
    let p = if SAFE {
        Predicate::SafeInteger
    } else {
        Predicate::Integer
    };
    let expected=input.iter().map(|&v|{
        let ok=matches!(v,Scalar::Number(n) if n.is_finite() && n.trunc()==n && (!SAFE || n.abs()<9_007_199_254_740_992.0));
        assert_eq!(p.test(v),ok);
        usize::from(ok)
    }).sum::<usize>();
    let run = || {
        black_box(input)
            .iter()
            .map(|&v| usize::from(p.test(v)))
            .sum::<usize>()
    };
    assert_eq!(run(), expected);
    let start = Instant::now();
    let mut sum = 0;
    for _ in 0..64 {
        sum += black_box(run());
    }
    let ns = start.elapsed().as_nanos();
    assert_eq!(sum, expected * 64);
    (ns, sum)
}

fn main() {
    let mut seed = std::env::args().nth(1).unwrap().parse::<u64>().unwrap();
    for kind in ["integer", "fraction", "small", "boundary", "bits", "mixed"] {
        let input: Vec<_> = (0..4096)
            .map(|i| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                let n = f64::from((seed >> 32) as i32);
                use Scalar::*;
                match kind {
                    "integer" => Number(n),
                    "fraction" => Number(n + 0.25),
                    "small" => Number(n / 4.0),
                    "boundary" => Number(
                        [
                            0.0,
                            -0.0,
                            f64::from_bits(1),
                            -0.5,
                            1.0,
                            f64::INFINITY,
                            f64::NEG_INFINITY,
                            f64::NAN,
                            f64::MAX,
                            4503599627370495.5,
                            4503599627370496.,
                            9007199254740991.,
                            -9007199254740992.,
                        ][(seed >> 32) as usize % 13],
                    ),
                    "bits" => Number(f64::from_bits(seed)),
                    _ => match seed >> 61 {
                        0 => Null,
                        1 => Undefined,
                        2 => Bool(true),
                        3 => Number(f64::from_bits(seed)),
                        _ => Number(n / f64::from(i % 5 + 1)),
                    },
                }
            })
            .collect();
        for safe in [seed & 1 == 0, seed & 1 != 0] {
            let (ns, sum) = if safe {
                measure::<true>(&input)
            } else {
                measure::<false>(&input)
            };
            println!("{kind} {safe} {ns} {sum}");
        }
    }
}
