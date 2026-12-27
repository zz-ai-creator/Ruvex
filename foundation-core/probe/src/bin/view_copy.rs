//! Checked copies between every compatible typed view pair.
use ruvex_kernel::typed::{Endian, Kind, View, ViewMut};
use std::{hint::black_box, time::Instant};
fn main() {
    use Kind::*;
    let mut seed = std::env::args().nth(1).unwrap().parse::<u64>().unwrap();
    let native = std::env::args().nth(2).is_some_and(|arg| {
        assert_eq!(arg, "--native");
        true
    });
    let copies = std::env::args().nth(3).is_some_and(|arg| {
        assert_eq!(arg, "--same");
        true
    });
    let offset = usize::from(!native);
    let kinds = [
        Int8,
        Uint8,
        Uint8Clamped,
        Int16,
        Uint16,
        Int32,
        Uint32,
        Float16,
        Float32,
        Float64,
        BigInt64,
        BigUint64,
    ];
    for n in [3usize, 257, 4096] {
        let mut input = vec![0u8; 8 * n + 1];
        for byte in &mut input {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            *byte = (seed >> 56) as u8;
        }
        if native {
            input.copy_within(1.., 0);
        }
        for from in kinds {
            let src = View::new(&input[offset..], from, Endian::Little, 0, n).unwrap();
            for to in kinds {
                if from.is_bigint() != to.is_bigint() || (copies && from != to) {
                    continue;
                }
                for endian in [Endian::Little, Endian::Big] {
                    if native && endian != Endian::Little {
                        continue;
                    }
                    let mut expected = vec![0xa5; n * to.width() + 2 * offset];
                    let mut output = expected.clone();
                    if from == to {
                        for (s, d) in input[offset..].chunks_exact(from.width()).zip(
                            expected[offset..offset + n * to.width()].chunks_exact_mut(to.width()),
                        ) {
                            d.copy_from_slice(s);
                            if endian == Endian::Big {
                                d.reverse();
                            }
                        }
                    } else {
                        let mut dst =
                            ViewMut::new(&mut expected[offset..], to, endian, 0, n).unwrap();
                        for i in 0..n {
                            dst.set(i, src.get(i).unwrap()).unwrap();
                        }
                    }
                    let mut dst = ViewMut::new(&mut output[offset..], to, endian, 0, n).unwrap();
                    dst.copy_from(0, src).unwrap();
                    let rounds = (16384 / n).max(4) * if copies { 256 } else { 1 };
                    let start = Instant::now();
                    for _ in 0..rounds {
                        black_box(&mut dst).copy_from(0, black_box(src)).unwrap();
                    }
                    let elapsed = start.elapsed().as_nanos();
                    assert_eq!(output, expected, "{from:?} {to:?} {endian:?} {n}");
                    let checksum = |output: &[u8]| {
                        output
                            .iter()
                            .fold(0u64, |x, &b| x.wrapping_mul(31).wrapping_add(u64::from(b)))
                    };
                    let digest = checksum(&output);
                    if native {
                        // Only cross-kind float conversions may change NaN
                        // encoding. Preserve signed zeros and same-kind bits.
                        if from != to {
                            let infinity: u64 = match to {
                                Float16 => 0x7c00,
                                Float32 => 0x7f80_0000,
                                Float64 => 0x7ff0_0000_0000_0000,
                                _ => 0,
                            };
                            if infinity != 0 {
                                let w = to.width();
                                let mask = (1u64 << (w * 8 - 1)) - 1;
                                for lane in output.chunks_exact_mut(w) {
                                    let mut bytes = [0; 8];
                                    bytes[..w].copy_from_slice(lane);
                                    if u64::from_le_bytes(bytes) & mask > infinity {
                                        lane.copy_from_slice(&(infinity + 1).to_le_bytes()[..w]);
                                    }
                                }
                            }
                        }
                        let normalized = checksum(&output);
                        println!(
                            "{from:?} {to:?} {endian:?} {n} {rounds} {elapsed} {digest} {normalized}"
                        );
                        continue;
                    }
                    println!("{from:?} {to:?} {endian:?} {n} {rounds} {elapsed} {digest}");
                }
            }
        }
    }
}
