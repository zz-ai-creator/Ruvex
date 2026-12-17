//! Separate profiling and uninterrupted execution of the same Script.
use ruvex_engine::{Progress, Task, Value, compile_script};
use std::{collections::BTreeMap, io, time::Instant};

const LIMIT: u64 = 8_000_000;
const FRAME: usize = 1 << 20;

fn probe(line: &str, profile: bool) -> String {
    let (expected, source) = line.split_once('\t').unwrap();
    let expected: f64 = expected.parse().unwrap();
    assert!(expected.is_finite());
    let start = Instant::now();
    let program = compile_script(source).unwrap();
    let compile = start.elapsed().as_nanos();
    if profile {
        let mut counts = [0u64; 256];
        let mut task = Task::start(&program, FRAME).unwrap();
        for _ in 0..LIMIT {
            let op = program.at(task.position()).unwrap().op;
            counts[op as usize] += 1;
            let mut one = 1;
            match task.resume(&mut one) {
                Progress::Paused => assert_eq!(one, 0),
                Progress::Done(Value::Number(x)) if x.to_bits() == expected.to_bits() => {
                    assert_eq!(one, 0);
                    let mut report = BTreeMap::new();
                    for pc in 0..program.words().len() {
                        let op = program.at(pc).unwrap().op;
                        let count = counts[op as usize];
                        if count > 0 {
                            report.insert(format!("{op:?}"), count);
                        }
                    }
                    return report
                        .iter()
                        .map(|(op, count)| format!("{op}={count}"))
                        .collect::<Vec<_>>()
                        .join(" ");
                }
                other => panic!("{other:?} in {source}"),
            }
        }
        panic!("profile exceeded budget")
    }
    let run = || {
        let mut fuel = LIMIT;
        let t = Instant::now();
        let mut task = Task::start(&program, FRAME).unwrap();
        let result = task.resume(&mut fuel);
        let ns = t.elapsed().as_nanos();
        match result {
            Progress::Done(Value::Number(n)) if n.to_bits() == expected.to_bits() => {}
            other => panic!("{other:?} in {source}"),
        }
        let stats = task.heap_stats();
        (ns, LIMIT - fuel, stats.peak_bytes, stats.allocations)
    };
    let (first, used, peak, allocations) = run();
    let mut report = format!(
        "{} {} {used} {peak} {allocations} {compile} {first}",
        program.words().len(),
        program.slots()
    );
    for i in 0..11 {
        let (ns, cost, _, _) = run();
        assert_eq!(used, cost);
        if i >= 2 {
            report.push_str(&format!(" {ns}"));
        }
    }
    report
}

fn main() {
    let profile = match std::env::args().nth(1).as_deref() {
        Some("--profile") => true,
        Some("--time") => false,
        _ => panic!("expected --profile or --time"),
    };
    for line in io::stdin().lines() {
        println!("{}", probe(&line.unwrap(), profile));
    }
}

#[test]
fn one_step_and_uninterrupted_totals_agree() {
    let line = "42\t'use strict';function add(x,y){return x+y} add(6,36)";
    let totals: u64 = probe(line, true)
        .split_whitespace()
        .map(|s| s.split_once('=').unwrap().1.parse::<u64>().unwrap())
        .sum();
    let times = probe(line, false);
    let fields = times.split_whitespace().collect::<Vec<_>>();
    assert_eq!(fields.len(), 16);
    assert_eq!(totals, fields[2].parse().unwrap());
}
