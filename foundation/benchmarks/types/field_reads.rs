//! Compare the same final property order with and without scattered storage.
use ruvex_kernel::{
    identity::{Domain, Heap, Local, with_domain},
    object::{
        Key,
        dictionary::{Dictionary, Limits, LinearScan},
    },
    value::{Layout, Mixed, Packed, Scalar, Wide},
};
use std::{hint::black_box, num::NonZeroU64, time::Instant};

fn fold(s: u64, n: u64) -> u64 {
    s.wrapping_mul(31).wrapping_add(n)
}

enum Source<'s, 'd, L: Layout<'d>> {
    Linked(&'s Dictionary<'d, L>),
    Ordered(LinearScan<'s, 'd, L>),
}

fn scan<'d, L: Layout<'d>, const READ: bool, const RESOLVE: bool>(
    source: &Source<'_, 'd, L>,
    rows: &[Local<'d>],
    atoms: &Heap<'d, u32>,
    pivot: Key<'d>,
) -> u64 {
    let mut sum = 0;
    let token = |k: Key<'d>| {
        if RESOLVE {
            u64::from(*k.atom_value(atoms).unwrap())
        } else {
            u64::from(k == pivot)
        }
    };
    match source {
        Source::Ordered(plan) => {
            for &r in rows {
                let mut part = 0;
                if READ {
                    plan.try_for_each(r, |k, v| {
                        let Scalar::Number(n) = v else { unreachable!() };
                        part = fold(part, token(k) + (n.to_bits() >> 24));
                        Ok(())
                    })
                    .unwrap();
                } else {
                    plan.try_for_each_key(r, |k| {
                        part = fold(part, token(k));
                        Ok(())
                    })
                    .unwrap();
                }
                sum = fold(sum, part);
            }
        }
        Source::Linked(store) => {
            for &r in rows {
                let mut part = 0;
                if READ {
                    for entry in store.fields(r).unwrap().entries() {
                        let (k, v) = entry.unwrap();
                        let Scalar::Number(n) = v else { unreachable!() };
                        part = fold(part, token(k) + (n.to_bits() >> 24));
                    }
                } else {
                    for k in store.keys(r).unwrap() {
                        part = fold(part, token(k));
                    }
                }
                sum = fold(sum, part);
            }
        }
    }
    sum
}

fn run<'d, L: Layout<'d>>(domain: &mut Domain<'d>, layout: &str, seed: u32) {
    let linear = std::env::var_os("FIELD_LINEAR_SCAN").is_some();
    let account = std::env::var_os("FIELD_ORDER_COST").is_some();
    for width in [4usize, 13, 32, 128, 512, 4096] {
        let count = 8192 / width;
        let mut atoms = domain.heap(65536).unwrap();
        let keys: Vec<_> = (0..65536u32)
            .map(|i| Key::atom(atoms.insert(i + 1).unwrap()))
            .collect();
        let mut state = seed;
        let mut order: Vec<_> = (0..width).collect();
        for i in (1..width).rev() {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            order.swap(i, state as usize % (i + 1));
        }
        let value = |i: usize| Scalar::Number(i as f64 + 0.5);
        for stride in [1, 7919] {
            let key = |i: usize| keys[(i * stride) & 65535];
            let mut expected = [0u64; 4];
            for (path, total) in expected.iter_mut().enumerate() {
                let row = order.iter().fold(0, |part, &i| {
                    let name = if path & 1 == 0 {
                        u64::from(i == order[width / 2])
                    } else {
                        ((i * stride) & 65535) as u64 + 1
                    };
                    let number = if path & 2 == 0 {
                        0
                    } else {
                        (i as f64 + 0.5).to_bits() >> 24
                    };
                    fold(part, name + number)
                });
                *total = (0..count).fold(0, |sum, _| fold(sum, row));
            }
            for edited in [seed & 4 == 0, seed & 4 != 0] {
                let mut store = Dictionary::<L>::new(
                    domain,
                    Limits {
                        objects: count as u32,
                        properties: (count * width) as u32,
                        escapes: 0,
                    },
                )
                .unwrap();
                store.reserve_properties(count * width).unwrap();
                let rows: Vec<_> = (0..count).map(|_| store.create().unwrap()).collect();
                for &r in &rows {
                    if edited {
                        for i in 0..width {
                            store.set(r, key(i), value(i)).unwrap();
                        }
                        for &i in &order {
                            assert!(store.delete(r, key(i)).unwrap());
                            store.set(r, key(i), value(i)).unwrap();
                        }
                    } else {
                        for &i in &order {
                            store.set(r, key(i), value(i)).unwrap();
                        }
                    }
                    let entries = store.fields(r).unwrap();
                    assert_eq!(entries.entries().len(), width);
                    for (&i, e) in order.iter().zip(entries.entries()) {
                        assert_eq!(e.unwrap(), (key(i), value(i)));
                    }
                }
                let retained = store.retained_bytes();
                let start = (account && linear).then(Instant::now);
                let store = if linear {
                    Source::Ordered(store.linearize())
                } else {
                    Source::Linked(&store)
                };
                let preparation = start.map_or(0, |t| t.elapsed().as_nanos());
                let pivot = key(order[width / 2]);
                let mut sums = [0u64; 4];
                let mut times = [0u128; 4];
                let scans = [
                    scan::<L, false, false>,
                    scan::<L, false, true>,
                    scan::<L, true, false>,
                    scan::<L, true, true>,
                ];
                for k in 0..4 {
                    let j = (k + (seed as usize & 3)) & 3;
                    let f = scans[j];
                    let control = expected[j];
                    assert_eq!(f(&store, &rows, &atoms, pivot), control);
                    let start = Instant::now();
                    for _ in 0..16 {
                        sums[j] = sums[j].wrapping_add(f(black_box(&store), &rows, &atoms, pivot));
                    }
                    times[j] = start.elapsed().as_nanos();
                    assert_eq!(sums[j], control.wrapping_mul(16));
                }

                if account {
                    for elapsed in &mut times {
                        *elapsed += preparation;
                    }
                }
                println!(
                    "{layout} {width} {stride} {} {} {} {} {} {} {}",
                    u8::from(edited),
                    width * count * 16,
                    retained,
                    times[0],
                    times[1],
                    times[2],
                    times[3]
                );
            }
        }
    }
}
fn main() {
    let seed = std::env::args().nth(1).unwrap().parse::<u32>().unwrap();
    with_domain(NonZeroU64::MIN, |d| {
        run::<Wide>(d, "wide", seed);
        run::<Mixed>(d, "mixed", seed);
        run::<Packed>(d, "packed", seed);
    });
}
