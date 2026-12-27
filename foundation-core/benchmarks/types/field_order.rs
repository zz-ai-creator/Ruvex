//! Time the first and repeated in-place ordering of identical logical rows.
use ruvex_kernel::{
    identity::{Domain, with_domain},
    object::{
        Key,
        dictionary::{Dictionary, Limits},
    },
    value::{Layout, Mixed, Packed, Scalar, Wide},
};
use std::{hint::black_box, num::NonZeroU64, time::Instant};

fn run<'d, L: Layout<'d>>(d: &mut Domain<'d>, layout: &str, mut seed: u32) {
    let visits = std::env::var("FIELD_VISITS")
        .ok()
        .map(|n| n.parse::<usize>().unwrap());
    let linear = std::env::var_os("FIELD_LINEAR_SCAN").is_some();
    #[cfg(feature = "table-atoms")]
    let mut atoms = d.table(4096).unwrap();
    #[cfg(not(feature = "table-atoms"))]
    let mut atoms = d.heap(4096).unwrap();
    let keys: Vec<_> = (0..4096)
        .map(|i: u32| Key::atom(atoms.insert(i).unwrap()))
        .collect();
    for width in [4usize, 13, 64, 512, 4096] {
        let count = 16384 / width;
        let mut order: Vec<_> = (0..width).collect();
        for i in (1..width).rev() {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            order.swap(i, seed as usize % (i + 1));
        }
        let value = |i: usize| Scalar::Number(i as f64 + 0.5);
        for mode in ["ordered", "permuted", "striped", "interior"] {
            let mut store = Dictionary::<L>::new(
                d,
                Limits {
                    objects: count as u32,
                    properties: (count * width) as u32,
                    escapes: 0,
                },
            )
            .unwrap();
            let rows: Vec<_> = (0..count).map(|_| store.create().unwrap()).collect();
            if mode == "striped" || mode == "interior" {
                let mut physical = order.clone();
                if mode == "interior" {
                    physical[1..].rotate_right(1);
                }
                for &i in &physical {
                    for &r in &rows {
                        store.set(r, keys[i], value(i)).unwrap();
                    }
                }
                if mode == "interior" {
                    // Endpoints in adjacent stripes conceal the distant middle.
                    for &r in &rows {
                        for &i in &order[width - 1..] {
                            assert!(store.delete(r, keys[i]).unwrap());
                            store.set(r, keys[i], value(i)).unwrap();
                        }
                    }
                }
            } else {
                for &r in &rows {
                    if mode == "permuted" {
                        for (i, &k) in keys[..width].iter().enumerate() {
                            store.set(r, k, value(i)).unwrap();
                        }
                    }
                    for &i in &order {
                        if mode == "permuted" {
                            assert!(store.delete(r, keys[i]).unwrap());
                        }
                        store.set(r, keys[i], value(i)).unwrap();
                    }
                }
            }
            let retained = store.retained_bytes();
            // Charge ordering exactly once per freshly constructed store.
            if let Some(n) = visits {
                assert!(n > 0);
                let mut digest = 0u64;
                let mut consume = |key: Key<'d>, v: Scalar<'d>| {
                    #[cfg(feature = "table-atoms")]
                    let atom = *key.table_value(&atoms).unwrap();
                    #[cfg(not(feature = "table-atoms"))]
                    let atom = *key.atom_value(&atoms).unwrap();
                    let Scalar::Number(x) = v else {
                        panic!("expected number")
                    };
                    digest = digest
                        .wrapping_mul(16777619)
                        .wrapping_add(x.to_bits() ^ u64::from(atom));
                    Ok(())
                };
                let start = Instant::now();
                if linear {
                    let plan = black_box(&mut store).linearize();
                    for _ in 0..n {
                        for &r in black_box(&rows) {
                            plan.try_for_each(r, &mut consume).unwrap();
                        }
                    }
                } else {
                    for _ in 0..n {
                        for &r in black_box(&rows) {
                            for field in store.fields(r).unwrap().entries() {
                                let (k, v) = field.unwrap();
                                consume(k, v).unwrap();
                            }
                        }
                    }
                }
                black_box(digest);
                let elapsed = start.elapsed().as_nanos();
                assert_eq!(store.retained_bytes(), retained);
                println!("{layout} {width} {mode} {retained} {n} {elapsed} {digest}");
                continue;
            }
            let mut times = [0; 2];
            for time in &mut times {
                let start = Instant::now();
                let plan = black_box(&mut store).linearize();
                *time = start.elapsed().as_nanos();
                for &r in &rows {
                    let mut expected = order.iter();
                    plan.try_for_each(r, |k, v| {
                        let i = *expected.next().unwrap();
                        assert_eq!((k, v), (keys[i], value(i)));
                        Ok(())
                    })
                    .unwrap();
                    assert!(expected.next().is_none());
                }
            }
            assert_eq!(store.retained_bytes(), retained);
            for &r in &rows {
                for &i in order.iter().rev() {
                    assert_eq!(store.get(r, keys[i]).unwrap(), Some(value(i)));
                    assert!(store.delete(r, keys[i]).unwrap());
                }
                assert_eq!(store.fields(r).unwrap().entries().len(), 0);
            }
            println!(
                "{layout} {width} {mode} {retained} {} {}",
                times[0], times[1]
            );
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
