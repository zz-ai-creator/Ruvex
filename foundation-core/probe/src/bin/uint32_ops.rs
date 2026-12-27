//! Truncation, binary bit operations and checked numeric view writes.
use ruvex_kernel::{
    primitive::{Binary, to_uint32},
    typed::{Endian, Kind, Value, ViewMut},
};
use std::{hint::black_box, time::Instant};

fn oracle(n: f64) -> u32 {
    if n.is_finite() {
        (n.trunc() % 4294967296.0) as i64 as u32
    } else {
        0
    }
}
fn main() {
    let mut seed = std::env::args().nth(1).unwrap().parse::<u64>().unwrap();
    for family in [
        "i32", "fraction", "unsigned", "edge", "wide", "random", "mixed",
    ] {
        let input: Vec<_> = (0..4096)
            .map(|_| {
                seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let word = (seed >> 32) as u32;
                let n = f64::from(word as i32);
                let large = f64::from_bits(
                    (seed & 0x800f_ffff_ffff_ffff) | ((1086 + ((seed >> 52) % 21)) << 52),
                );
                match family {
                    "i32" => n,
                    "fraction" => n / 8.0,
                    "unsigned" => f64::from(word),
                    "edge" => [
                        0.0,
                        -0.0,
                        1.99,
                        -1.99,
                        f64::NAN,
                        f64::INFINITY,
                        f64::NEG_INFINITY,
                        4294967295.0,
                        -4294967297.0,
                        9223372036854775808.0,
                        -9223372036854775808.0,
                        f64::MAX,
                    ][word as usize % 12],
                    "wide" => large,
                    "random" => f64::from_bits(seed),
                    _ => match word % 32 {
                        0 => large,
                        1 => f64::from_bits(seed),
                        _ => n / 4.0,
                    },
                }
            })
            .collect();
        let expected: Vec<_> = input.iter().copied().map(oracle).collect();
        for (&n, &word) in input.iter().zip(&expected) {
            assert_eq!(to_uint32(n), word);
        }
        let mut output = vec![0u32; input.len()];
        let mut bytes = vec![0u8; input.len() * 4];
        for phase in ["convert", "xor", "store"] {
            let start = Instant::now();
            match phase {
                "convert" => {
                    for _ in 0..32 {
                        for (dst, &n) in output.iter_mut().zip(black_box(input.as_slice())) {
                            *dst = to_uint32(n);
                        }
                        black_box(&output);
                    }
                }
                "xor" => {
                    for _ in 0..32 {
                        for (dst, pair) in output
                            .iter_mut()
                            .zip(black_box(input.as_slice()).windows(2))
                        {
                            *dst = Binary::Xor.apply(pair[0], pair[1]) as i32 as u32;
                        }
                        black_box(&output);
                    }
                }
                _ => {
                    let mut view = ViewMut::new(
                        &mut bytes,
                        black_box(Kind::Uint32),
                        Endian::Little,
                        0,
                        input.len(),
                    )
                    .unwrap();
                    for _ in 0..32 {
                        for (i, &n) in black_box(input.as_slice()).iter().enumerate() {
                            view.set(i, Value::Number(n)).unwrap();
                        }
                        black_box(&view);
                    }
                }
            }
            let ns = start.elapsed().as_nanos();
            let mut digest = 0u64;
            for i in 0..input.len() - usize::from(phase == "xor") {
                let want = if phase == "xor" {
                    expected[i] ^ expected[i + 1]
                } else {
                    expected[i]
                };
                let got = if phase == "store" {
                    u32::from_le_bytes(bytes[4 * i..4 * i + 4].try_into().unwrap())
                } else {
                    output[i]
                };
                assert_eq!(got, want);
                digest = digest.wrapping_mul(31).wrapping_add(u64::from(got));
            }
            println!("{family} {phase} {ns} {digest}");
        }
    }
}
