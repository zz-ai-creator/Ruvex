//! Release-mode host request lifecycle probe, excluding collection and guest execution.
use ruvex_heap::{Heap, Settlement};
use ruvex_value::Value;
use std::{
    hint::black_box,
    time::{Duration, Instant},
};

const BATCH: usize = 1024;
const SAMPLES: usize = 32;

fn measure(width: usize) -> (Duration, usize) {
    let mut heap = Heap::new(16 << 20);
    let proto = heap.object().unwrap();
    let mut pending = Vec::with_capacity(width);
    let mut elapsed = Duration::ZERO;
    for pass in 0..=SAMPLES {
        let start = Instant::now();
        for _ in 0..BATCH / width {
            for _ in 0..width {
                pending.push(heap.start_host_request(proto).unwrap());
            }
            // Odd stride permutes each power-of-two cohort exactly once.
            for i in 0..width {
                let ticket = black_box(pending[(i * 73) & (width - 1)]);
                assert!(
                    heap.finish_host_request(ticket, Settlement::Fulfilled(Value::Undefined))
                        .unwrap()
                );
            }
            pending.clear();
        }
        if pass != 0 {
            elapsed += start.elapsed();
        }
        assert!(!heap.has_host_requests());
        heap.collect(&[proto]).unwrap();
    }
    let before = heap.used();
    heap.cancel_host_requests();
    (elapsed, before - heap.used())
}

fn main() {
    println!("round,concurrency,requests,elapsed_ns,retained_table_bytes");
    for round in 0..16 {
        for width in [1, 8, 64, 256] {
            let (elapsed, bytes) = measure(width);
            println!(
                "{round},{width},{},{},{bytes}",
                BATCH * SAMPLES,
                elapsed.as_nanos()
            );
        }
    }
}
