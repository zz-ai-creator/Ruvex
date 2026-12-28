//! Read-only sessions. For operations without a reusable lookup, measure
//! last-tag profiling separately. Neither arm caches the result.
use ruvex_kernel::{
    array,
    bigint::BigInt,
    collection::{self, Primitives},
    identity::with_domain,
    value::{Mixed, Scalar},
};
use ruvex_text::View;
use std::{hint::black_box, io, num::NonZeroU64, time::Instant};

fn int(v: Option<Scalar<'_>>) -> u64 {
    match v {
        None => 0,
        Some(Scalar::Number(n)) => n as u64,
        _ => panic!(),
    }
}

fn sample<C, const ON: bool>(
    trace: &[(usize, bool)],
    bytes: usize,
    mut make: impl FnMut() -> C,
    mut step: impl FnMut(&mut C, usize, bool) -> (u64, bool),
) {
    let mut check = None;
    for count in [true, false] {
        let mut cache = make();
        let mut h = 0u64;
        let mut hits = 0usize;
        let begin = Instant::now();
        for &(index, clear) in black_box(trace) {
            let (v, hit) = step(&mut cache, index, clear);
            h = h.wrapping_mul(31).wrapping_add(v);
            hits += usize::from(hit);
        }
        let ns = begin.elapsed().as_nanos();
        if count {
            check = Some((hits, h));
        } else {
            assert_eq!(check, Some((hits, h)));
            let site = if ON { size_of::<C>() } else { 0 };
            println!("{ns} {hits} {bytes} {site} {h}");
        }
    }
}

fn profile<const ON: bool>(
    trace: &[(usize, bool)],
    bytes: usize,
    mut op: impl FnMut(usize) -> (u64, bool),
) {
    sample::<_, ON>(
        trace,
        bytes,
        || None,
        |tag: &mut Option<bool>, k, clear| {
            let (v, t) = op(k);
            let hit = ON && !clear && *tag == Some(t);
            *tag = Some(t);
            (v, hit)
        },
    )
}
fn run<const ON: bool>(kind: usize, trace: &[(usize, bool)]) {
    with_domain(NonZeroU64::MIN, |d| match kind {
        0..=2 => {
            let mut a = array::Array::<Mixed>::new(
                d,
                array::Limits {
                    dense: 128,
                    sparse: 128,
                    escapes: 0,
                },
            )
            .unwrap();
            let index = |k: usize| {
                if kind == 2 {
                    100000 + k as u32 * 31
                } else {
                    k as u32
                }
            };
            for k in 0..if kind == 1 { 127 } else { 128 } {
                a.set(index(k), Scalar::Number((k + 1) as f64)).unwrap();
            }
            if kind == 1 {
                for k in (1..127).step_by(2) {
                    assert!(a.delete(k).unwrap())
                }
            }
            assert_eq!(a.sparse_len(), if kind == 2 { 128 } else { 0 });
            sample::<_, ON>(
                trace,
                a.retained_bytes(),
                || a.reader(),
                |reader, k, clear| {
                    if ON {
                        if clear {
                            reader.clear();
                        }
                        let (v, hit) = reader.read(index(k)).unwrap();
                        (int(v), hit)
                    } else {
                        (int(a.get(index(k)).unwrap()), false)
                    }
                },
            );
        }
        3 => {
            let mut m = collection::Map::<Mixed>::new(
                d,
                collection::Limits {
                    entries: 128,
                    escapes: 0,
                },
            )
            .unwrap();
            for k in 0..128 {
                m.set(
                    &Primitives,
                    Scalar::Number(k as f64),
                    Scalar::Number((k + 1) as f64),
                )
                .unwrap();
            }
            sample::<_, ON>(
                trace,
                m.retained_bytes(),
                || m.reader(),
                |reader, k, clear| {
                    let key = Scalar::Number(k as f64);
                    if ON {
                        if clear {
                            reader.clear();
                        }
                        let (v, hit) = reader.read(&Primitives, key).unwrap();
                        (int(v), hit)
                    } else {
                        (int(m.get(&Primitives, key).unwrap()), false)
                    }
                },
            );
        }
        4 => {
            let text = black_box([View::Latin1(&[65; 128]), View::Utf16(&[0xd800; 128])]);
            profile::<ON>(trace, 384, |k| {
                let v = text[k & 1];
                (u64::from(v.get(k).unwrap()), v.is_latin1())
            });
        }
        5 => {
            let values: [_; 128] = black_box(std::array::from_fn(|i| {
                if i % 2 == 0 {
                    Scalar::Number(i as f64)
                } else {
                    Scalar::Bool(true)
                }
            }));
            profile::<ON>(trace, size_of_val(&values), |k| {
                let v = values[k];
                (
                    ruvex_kernel::primitive::truth(v).unwrap() as u64,
                    matches!(v, Scalar::Number(_)),
                )
            });
        }
        6 => {
            let numbers: [_; 128] = black_box(std::array::from_fn(|i| {
                BigInt::from_i64(if i % 2 == 0 { i as i64 } else { -(i as i64) })
            }));
            let limit = black_box(BigInt::from_i64(31));
            profile::<ON>(trace, size_of_val(&numbers) + size_of::<BigInt>(), |k| {
                let n = &numbers[k];
                (u64::from(n > &limit), n.is_negative())
            });
        }
        _ => unreachable!(),
    })
}
fn main() {
    let args: Vec<_> = std::env::args().collect();
    for line in io::stdin().lines() {
        let [kind, run_len, reset, steps]: [usize; 4] = line
            .unwrap()
            .split_whitespace()
            .map(|s| s.parse().unwrap())
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        assert!(steps <= 1 << 22);
        let mut seed = args[2].parse::<u32>().unwrap();
        let mut k = 0;
        let trace: Vec<_> = (0..steps)
            .map(|i| {
                if run_len != 0 && i % run_len == 0 {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    k = (seed >> 16) as usize & 127;
                }
                (k, reset != 0 && i % reset == 0)
            })
            .collect();
        match args[1].as_str() {
            "1" => run::<true>(kind, &trace),
            "0" => run::<false>(kind, &trace),
            _ => panic!(),
        }
    }
}
