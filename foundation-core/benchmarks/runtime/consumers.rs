//! Same inputs for the original API and a caller-provided snapshot.
#![forbid(unsafe_code)]
use ruvex_kernel::{
    array::{Array, Limits as ArrayLimits},
    collection::{Limits, Map, Primitives},
    identity::with_domain,
    typed::{Buffer, Endian, Kind, Region},
    value::{Column, Packed, Scalar},
};
use ruvex_sequence::{PagedVec, Sequence};
use ruvex_table::{Bitmap, Cache};
use ruvex_text::{Flat, Limits as TextLimits};
use std::{hint::black_box, num::NonZeroU64, time::Instant};

fn measure(label: &str, n: usize, mut f: impl FnMut() -> (usize, usize)) -> usize {
    // Allow independent processes to isolate the allocator state of a group.
    let group = match label {
        "bitmap" => "scan",
        "pages" => "vec",
        "hot_cache" => "hot",
        "walk_cache" => "walk",
        _ => label,
    };
    if std::env::args().nth(1).is_some_and(|only| only != group) {
        return 0;
    }
    let expected = black_box(f());
    let reps = 262144 / n;
    let start = Instant::now();
    for _ in 0..reps {
        assert_eq!(black_box(f()), expected);
    }
    println!(
        "{label} {n} {} {} {} {}",
        expected.0,
        expected.1,
        reps,
        start.elapsed().as_nanos()
    );
    expected.0
}
fn number(value: Scalar<'_>) -> usize {
    let Scalar::Number(x) = value else {
        panic!("number expected")
    };
    x as usize
}
fn main() {
    for n in [16, 256, 4096] {
        let data: Vec<u16> = (0..n).map(|i| (i * 151 + 367) as u16).collect();
        measure("flat", n, || {
            let value = Flat::from_utf16(
                black_box(&data),
                TextLimits {
                    max_len: n,
                    payload_bytes: n * 2,
                },
            )
            .unwrap();
            (black_box(&value).len(), value.retained_bytes())
        });
        let mut buffer = Buffer::new(n * 2, n * 2).unwrap();
        let src = Region::new(Kind::Uint8, Endian::Little, 0, n);
        let dst = Region::new(Kind::Uint16, Endian::Little, 0, n);
        #[cfg(snapshot)]
        let mut scratch = ruvex_kernel::typed::Snapshot::new(n);
        measure("overlap", n, || {
            buffer.as_bytes_mut()[..n].fill(23);
            #[cfg(snapshot)]
            buffer.copy_with_snapshot(dst, src, &mut scratch).unwrap();
            #[cfg(not(snapshot))]
            buffer.copy(dst, src, n).unwrap();
            let bytes = buffer.retained_bytes();
            #[cfg(snapshot)]
            let bytes = bytes + scratch.retained_bytes();
            (
                black_box(buffer.as_bytes())
                    .iter()
                    .map(|&b| b as usize)
                    .sum(),
                bytes,
            )
        });
        with_domain(NonZeroU64::MIN, |d| {
            let mut col = Column::<Packed>::new(d, 0, 0, 0).unwrap();
            let mut map = Map::<Packed>::new(
                d,
                Limits {
                    entries: n as u32,
                    escapes: 0,
                },
            )
            .unwrap();
            let mut arr = Array::<Packed>::new(
                d,
                ArrayLimits {
                    dense: n as u32,
                    sparse: n as u32,
                    escapes: 0,
                },
            )
            .unwrap();
            for i in 0..n {
                let v = Scalar::Number(i as f64);
                col.grow(i + 1).unwrap();
                col.set(i, v).unwrap();
                map.set(&Primitives, v, v).unwrap();
                if i % 7 == 0 {
                    arr.set(i as u32, v).unwrap();
                }
            }
            measure("map", n, || {
                let mut m = Map::<Packed>::new(
                    d,
                    Limits {
                        entries: n as u32,
                        escapes: 0,
                    },
                )
                .unwrap();
                for i in 0..n {
                    let x = col.get(i).unwrap();
                    m.set(&Primitives, x, x).unwrap();
                }
                (black_box(&m).len(), m.retained_bytes())
            });
            measure("sparse", n, || {
                let mut a = Array::<Packed>::new(
                    d,
                    ArrayLimits {
                        dense: n as u32,
                        sparse: n as u32,
                        escapes: 0,
                    },
                )
                .unwrap();
                for i in 0..n {
                    a.set(2 * i as u32 + 1, col.get(i).unwrap()).unwrap();
                }
                (black_box(&a).populated(), a.retained_bytes())
            });
            let plain = measure("scan", n, || {
                let s = (0..n)
                    .filter_map(|i| arr.get(i as u32).unwrap())
                    .map(number)
                    .sum();
                (s, 0)
            });
            let mut live = Bitmap::new(n).unwrap();
            let marked = measure("bitmap", n, || {
                live.clear();
                for i in (0..n).step_by(7) {
                    live.set(i, true).unwrap();
                }
                (
                    live.ones()
                        .map(|i| number(arr.get(i as u32).unwrap().unwrap()))
                        .sum(),
                    n.div_ceil(64) * 8,
                )
            });
            assert_eq!(plain, marked);
            let raw = measure("vec", n, || {
                let mut v = Vec::new();
                for i in 0..n {
                    v.push(col.get(i).unwrap())
                }
                (
                    black_box(&v).iter().copied().map(number).sum(),
                    v.capacity() * size_of::<Scalar>(),
                )
            });
            let pages = measure("pages", n, || {
                let mut log = PagedVec::<_, 64>::new(n);
                for i in 0..n {
                    log.try_push(col.get(i).unwrap()).unwrap();
                }
                (
                    black_box(&log)
                        .chunks()
                        .flatten()
                        .copied()
                        .map(number)
                        .sum(),
                    n * size_of::<Scalar>(),
                )
            });
            assert_eq!(raw, pages);
            let lookup = |i: usize| {
                number(
                    map.get(&Primitives, Scalar::Number(i as f64))
                        .unwrap()
                        .unwrap(),
                )
            };
            let mut cache = Cache::new(64).unwrap();
            let mut epoch = 0u64;
            for span in [n, n.min(8)] {
                let keys: Vec<_> = (0..n).map(|i| (i * 131) & (span - 1)).collect();
                let short = span < n;
                let raw = measure(if short { "hot" } else { "walk" }, n, || {
                    (black_box(&keys).iter().copied().map(lookup).sum(), 0)
                });
                let hits = measure(if short { "hot_cache" } else { "walk_cache" }, n, || {
                    epoch += 1;
                    (
                        black_box(&keys)
                            .iter()
                            .map(|&i| {
                                if let Some(&v) = cache.get(i as u64, &i, epoch) {
                                    v
                                } else {
                                    let v = lookup(i);
                                    cache.insert(i as u64, i, epoch, v);
                                    v
                                }
                            })
                            .sum(),
                        0,
                    )
                });
                assert_eq!(raw, hits);
            }
        });
    }
}
