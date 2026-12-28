//! A bounded register-level allocation workload, isolated from shipping.
mod layout;
mod native;
use ruvex_bytecode::{Op::*, Program};
use ruvex_value::Value;
use ruvex_vm::{Progress, Task};
use std::{env, num::NonZeroU32, time::Instant};

const TOTAL: usize = 6500;
const REPEAT: usize = 64;

fn build(width: usize) -> Program {
    let text: Vec<u16> = (0..width)
        .map(|i| (i as u16).wrapping_mul(31).wrapping_add(65))
        .collect();
    Program::verify_literals(
        8,
        vec![
            Constant.indexed(0, 0),
            Constant.indexed(1, 1),
            Constant.indexed(2, 2),
            Text.indexed(3, 0),
            Text.indexed(4, 1),
            Plus.abc(5, 4, 3),
            Plus.abc(6, 3, 4),
            Plus.abc(0, 0, 1),
            Less.abc(7, 0, 2),
            IfFalse.branch(7, 1).unwrap(),
            Jump.branch(0, -5).unwrap(),
            Plus.abc(5, 5, 6),
            Return.abc(5, 0, 0),
        ],
        vec![0.0, 1.0, (TOTAL * REPEAT) as f64],
        vec![text, vec![0xdc01]],
    )
    .unwrap()
}

#[test]
fn both_literal_widths_have_a_verified_loop() {
    for width in [1, 128] {
        let program = build(width);
        let mut t = Task::start(&program, 4096).unwrap();
        let mut fuel = 6 + (REPEAT * 5) as u64;
        assert_eq!(t.resume(&mut fuel), Progress::Paused);
        assert_eq!(t.position(), 6);
        assert_eq!(t.heap_stats().allocations, 65);
        assert_eq!(fuel, 0);
    }
}

fn main() {
    let mut args = env::args().skip(1);
    let first = args.next().unwrap();
    if first == "layout" || first == "layout-validation" {
        assert!(args.next().is_none());
        return layout::run(first == "layout-validation");
    }
    if matches!(
        first.as_str(),
        "native"
            | "native-validation"
            | "fields"
            | "fields-validation"
            | "scopes"
            | "scopes-validation"
    ) {
        let scope = first
            .starts_with("scopes")
            .then(|| args.next().expect("scope kind"));
        let reverse = match args.next().as_deref() {
            None => false,
            Some("--reverse") => true,
            _ => panic!("expected {first} [--reverse]"),
        };
        assert!(args.next().is_none());
        return native::run(
            reverse,
            first.ends_with("-validation"),
            first.starts_with("fields"),
            scope.as_deref(),
        );
    }
    let width: usize = first.parse().unwrap();
    let policy = args.next().unwrap();
    let reuse = policy == "reuse";
    let interval: u32 = if reuse { 0 } else { policy.parse().unwrap() };
    assert!(matches!(width, 1 | 128));
    let p = build(width);
    let expected = [
        p.text(1).unwrap(),
        p.text(0).unwrap(),
        p.text(0).unwrap(),
        p.text(1).unwrap(),
    ]
    .concat();
    let mut task = Task::start(&p, 4096).unwrap();
    task.set_text_reuse(reuse);
    task.set_collection_interval(NonZeroU32::new(interval));
    let mut warm_start = 6;
    assert_eq!(task.resume(&mut warm_start), Progress::Paused);
    assert_eq!(warm_start, 0);
    let mut observations = Vec::with_capacity(TOTAL);
    for i in 0..TOTAL {
        let last = i == TOTAL - 1;
        let mut fuel = (REPEAT * 5 + usize::from(last)) as u64;
        let start = Instant::now();
        let actual = task.resume(&mut fuel);
        let cost = start.elapsed().as_nanos();
        if last {
            assert_eq!(actual, Progress::Done(Value::String(&expected)));
        } else {
            assert_eq!(actual, Progress::Paused);
            assert_eq!(task.position(), 6);
        }
        assert_eq!(fuel, 0);
        let stats = task.heap_stats();
        assert_eq!(
            stats.allocations,
            (1 + (i + 1) * REPEAT + usize::from(last)) as u64
        );
        observations.push((cost, stats.collections, stats.live_bytes));
    }
    let stats = task.heap_stats();
    let final_stats = task.collect().unwrap();
    assert_eq!(final_stats.live_entries, 1);
    assert_eq!(final_stats.reclaimed + 1, stats.allocations);
    println!(
        "{} {} {} {}",
        stats.allocations,
        stats.peak_bytes,
        stats.collections,
        task.reused_text_buffers()
    );
    for (ns, cycles, bytes) in observations {
        println!("{ns} {cycles} {bytes}")
    }
}
