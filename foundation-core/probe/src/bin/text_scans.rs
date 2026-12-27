//! End-to-end repeated indexing including descriptor allocation and release.
use ruvex_text::{
    View,
    pooled::{Budget, ReadBatch, with_pool},
};
use std::{hint::black_box, time::Instant};
fn mix(hash: u64, v: Option<u16>) -> u64 {
    hash.wrapping_mul(31)
        .wrapping_add(v.map_or(65536, u64::from))
}
fn main() {
    let seed = std::env::args().nth(1).unwrap().parse::<u32>().unwrap();
    let selected = match std::env::args().nth(2).as_deref() {
        None => None,
        Some("direct") => Some(0),
        Some("batch") => Some(1),
        Some("scan") => Some(2),
        _ => panic!("expected direct, scan or batch"),
    };
    const N: usize = 128;
    for mode in 0..3 {
        for width in [8, 17, 64, 1024, 8192] {
            let budget = Budget {
                max_len: width,
                latin1_bytes: N * width,
                utf16_bytes: N * width * 2,
                live_per_width: N,
                idle_per_width: N,
            };
            with_pool(budget, |mut pool| {
                let owners: Vec<_> = (0..N)
                    .map(|i| {
                        let x = seed.wrapping_add(i as u32);
                        let len = width - i % 3;
                        if mode == 0 || (mode == 2 && i % 2 == 0) {
                            pool.copy_preserving_width(View::Latin1(&vec![x as u8; len]))
                                .unwrap()
                        } else {
                            pool.copy_preserving_width(View::Utf16(&vec![x as u16; len]))
                                .unwrap()
                        }
                    })
                    .collect();
                for scans in [1usize, 4, 16, 64, 256] {
                    let mut results = [(0, 0); 3];
                    let mut bytes = 0;
                    let positions: Vec<_> = (0..scans)
                        .map(|i| {
                            seed.wrapping_add((i as u32).wrapping_mul(2654435761)) as usize % width
                        })
                        .collect();
                    for arm in [seed as usize & 1, 1 - (seed as usize & 1), 2] {
                        if selected.is_some_and(|which| which != arm) {
                            continue;
                        }
                        let mut hash = 0;
                        let start = Instant::now();
                        for _ in 0..(4096 / scans) {
                            let rows = black_box(&owners);
                            if arm == 0 {
                                for &i in black_box(&positions) {
                                    for o in rows {
                                        hash = mix(hash, o.get(i));
                                    }
                                }
                            } else if arm == 2 {
                                for &i in black_box(&positions) {
                                    hash = ruvex_text::pooled::fold_at(rows, i, hash, mix);
                                }
                            } else {
                                let batch =
                                    ReadBatch::new(rows, N * size_of::<View<'_>>()).unwrap();
                                bytes = batch.retained_bytes();
                                for &i in black_box(&positions) {
                                    hash = batch.fold_at(i, hash, mix);
                                }
                            }
                        }
                        results[arm] = (start.elapsed().as_nanos(), black_box(hash));
                    }
                    if let Some(which) = selected {
                        let (ns, digest) = results[which];
                        println!("{mode} {width} {scans} {ns} {digest}");
                        continue;
                    }
                    let [(a, x), (b, y), (_, z)] = results;
                    assert_eq!(x, z);
                    assert_eq!(x, y);
                    println!("{mode} {width} {scans} {a} {b} {bytes} {x}");
                }
                for o in owners {
                    pool.recycle(o);
                }
            })
            .unwrap();
        }
    }
}
