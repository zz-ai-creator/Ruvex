//! Split fresh-task creation from the first uninterrupted resume. Compile
//! one trusted Script once and create two independent tasks in the process.
use ruvex_engine::{Progress, Task, Value, compile_script};
use std::{io, time::Instant};

const LIMIT: u64 = 8_000_000;
const FRAME: usize = 1 << 20;

#[derive(Debug, PartialEq, Eq)]
struct Counters {
    units: u64,
    bytes: usize,
    allocations: u64,
}

fn probe(expected: f64, source: &str) -> ([[u128; 2]; 2], Counters) {
    assert!(expected.is_finite());
    let program = compile_script(source).expect("diagnostic Script must compile");
    let run = || {
        let mut fuel = LIMIT;
        let start = Instant::now();
        let mut task = Task::start(&program, FRAME).expect("create task");
        let entered = Instant::now();
        let result = task.resume(&mut fuel);
        let end = Instant::now();
        match result {
            Progress::Done(Value::Number(n)) if n.to_bits() == expected.to_bits() => {}
            other => panic!("unexpected completion {other:?}"),
        }
        let stats = task.heap_stats();
        let times = [
            entered.duration_since(start).as_nanos(),
            end.duration_since(entered).as_nanos(),
        ];
        (
            times,
            Counters {
                units: LIMIT - fuel,
                bytes: stats.peak_bytes,
                allocations: stats.allocations,
            },
        )
    };
    let (first, counts) = run();
    let (second, again) = run();
    assert_eq!(counts, again);
    ([first, second], counts)
}

fn main() {
    let mut line = String::new();
    io::stdin().read_line(&mut line).unwrap();
    let (expected, source) = line
        .trim_end_matches(['\n', '\r'])
        .split_once('\t')
        .unwrap();
    let ([a, b], c) = probe(expected.parse().unwrap(), source);
    println!(
        "{} {} {} {} {} {} {}",
        a[0], a[1], b[0], b[1], c.units, c.bytes, c.allocations
    );
}

#[test]
fn repeat_is_a_fresh_task() {
    let (_, c) = probe(42., "var n=41; n+=1; n");
    assert!(c.units > 0);
}

#[test]
#[should_panic(expected = "unexpected completion")]
fn checks_the_result() {
    probe(42., "-1");
}
