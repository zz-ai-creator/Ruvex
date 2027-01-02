//! Diagnostic only. Build against the same heap as the general adapter.
use ruvex_heap::{Heap, PropertyValue};
use std::{hint::black_box, time::Instant};

fn main() {
    for n in [32u32, 96, 256] {
        for mode in ["append", "holes", "overwrite", "reverse"] {
            let mut elapsed = 0;
            let mut charged = 0;
            for _ in 0..512 {
                let mut heap = Heap::new(1 << 20);
                let a = heap.array().unwrap();
                if mode != "append" {
                    assert!(heap.store_array_slot(a, n, PropertyValue::Null).unwrap());
                }
                if mode == "overwrite" {
                    for i in 0..n {
                        assert!(heap.store_array_slot(a, i, PropertyValue::Null).unwrap());
                    }
                }
                let before = heap.used();
                let start = Instant::now();
                for i in 0..n {
                    let k = if mode == "reverse" { n - i - 1 } else { i };
                    assert!(
                        heap.store_array_slot(a, k, PropertyValue::Number(f64::from(i)))
                            .unwrap()
                    );
                }
                elapsed += start.elapsed().as_nanos();
                charged = heap.used() - before;
                assert_eq!(
                    heap.length(a).unwrap().unwrap().value,
                    n + u32::from(mode != "append")
                );
                black_box(heap);
            }
            println!(
                "{n} {mode} {charged} {}",
                elapsed as f64 / (512. * f64::from(n))
            );
        }
    }
}
