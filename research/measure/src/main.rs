//! In-process paired measurements. Build before starting a run.
#![forbid(unsafe_code)]
use std::{
    hint::black_box,
    time::{Duration, Instant},
};
use study_dispatch::Tape;
use study_layout::trace;
use study_planning::{Schedule, calls};
use study_storage::{Bits, Records, Scalar, text, tracing::Graph, values};

fn compare(group: &str, entries: &[(&str, usize)], run: impl Fn(usize) -> u64, start: Instant) {
    let reference = black_box(run(0));
    for idx in 0..entries.len() {
        assert_eq!(black_box(run(idx)), reference, "warmup {group}");
    }
    for pair in 0..8 {
        for offset in 0..2 {
            for visit in 0..entries.len() {
                let pos = if offset == 0 {
                    visit
                } else {
                    entries.len() - 1 - visit
                };
                let idx = (pos + pair) % entries.len();
                assert!(start.elapsed() < Duration::from_secs(255));
                let t = Instant::now();
                let actual = black_box(run(black_box(idx)));
                let nanos = t.elapsed().as_nanos();
                assert_eq!(actual, reference, "{group}");
                let (variant, bytes) = entries[idx];
                println!(
                    "{group},{variant},{},{nanos},{bytes},{actual}",
                    pair * 2 + offset
                );
            }
        }
    }
}
fn main() {
    let start = Instant::now();
    println!("group,variant,round,ns,storage_units,checksum");
    for (w, chain, group) in [
        (32, true, "dependent"),
        (96, false, "independent"),
        (300, false, "wide"),
    ] {
        let seq = trace(4096, w, chain, 0x6ce1);
        let tapes = Tape::encode(&seq);
        let entries = tapes.each_ref().map(|(n, t)| (*n, t.size()));
        compare(group, &entries, |i| tapes[i].1.run(w, 128), start);
    }
    let raw = Schedule::expression(8192, 0xec2b);
    let packed = raw.recycle();
    compare(
        "names",
        &[("virtual", raw.width), ("last_use", packed.width)],
        |i| [&raw, &packed][i].run(128),
        start,
    );
    for (n, group) in [(4, "call_small"), (64, "call_large")] {
        compare(
            group,
            &[("allocate", 0), ("scratch", 0), ("window", 0)],
            |i| calls(n, 100000, i as u8),
            start,
        );
    }
    for (n, count, group) in [(256, 4096, "local_values"), (131072, 8, "heap_values")] {
        compare(
            group,
            &[
                ("enum", size_of::<Scalar>()),
                ("encoded", size_of::<Bits>()),
            ],
            |i| values(n, count, i == 1),
            start,
        );
    }
    let records = Records::new(2048);
    compare(
        "records",
        &[("tree", 0), ("fixed", 0)],
        |i| records.lookup(262144, i == 0),
        start,
    );
    compare(
        "code_units",
        &[("wide", 2), ("latin", 1), ("segments", 1)],
        |i| text(131, 2048, i as u8),
        start,
    );
    let graph = Graph::ring(32768);
    compare(
        "trace",
        &[("full", 0), ("slice", 128)],
        |i| graph.mark([usize::MAX, 128][i], 24),
        start,
    );
}
