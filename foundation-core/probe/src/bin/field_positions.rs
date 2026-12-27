//! Compare checked insertion-position reads against a forward iterator.
//! Each sample includes a fresh field view and verifies the selected pair.
use ruvex_kernel::{
    identity::with_domain,
    object::{
        Key,
        dictionary::{Dictionary, Limits},
    },
    value::{Scalar, Wide},
};
use std::{hint::black_box, num::NonZeroU64, time::Instant};

fn main() {
    println!("round,width,position,reads,method,ns");
    with_domain(NonZeroU64::MIN, |d| {
        let mut names = d.heap(4096).unwrap();
        let keys: Vec<_> = (0..4096)
            .map(|i| Key::atom(names.insert(i).unwrap()))
            .collect();
        for width in [4, 5, 13, 64, 257, 4096] {
            let mut store = Dictionary::<Wide>::new(
                d,
                Limits {
                    objects: 1,
                    properties: 4096,
                    escapes: 0,
                },
            )
            .unwrap();
            let obj = store.create().unwrap();
            for &k in &keys[..width] {
                store.set(obj, k, Scalar::Null).unwrap();
            }
            for i in 0..width {
                let k = keys[(i * 31) % width];
                assert!(store.delete(obj, k).unwrap());
                store.set(obj, k, Scalar::Number(i as f64)).unwrap();
            }
            let mut positions = vec![0, width / 4, width / 2, width - 2, width - 1];
            positions.dedup();
            for pos in positions {
                let expected = (keys[(pos * 31) % width], Scalar::Number(pos as f64));
                let reads = (1048576 / width).max(16384);
                for round in 0..20 {
                    for direct in [round % 2 == 0, round % 2 != 0] {
                        let start = Instant::now();
                        if direct {
                            for _ in 0..reads {
                                let view = black_box(&store).fields(obj).unwrap();
                                assert_eq!(
                                    view.entry_at(black_box(pos)).unwrap().unwrap(),
                                    expected
                                );
                            }
                        } else {
                            for _ in 0..reads {
                                let view = black_box(&store).fields(obj).unwrap();
                                assert_eq!(
                                    view.entries().nth(black_box(pos)).unwrap().unwrap(),
                                    expected
                                );
                            }
                        }
                        let elapsed = start.elapsed().as_nanos();
                        let method = if direct { "nearest" } else { "forward" };
                        println!("{round},{width},{pos},{reads},{method},{elapsed}");
                    }
                }
            }
        }
    });
}
