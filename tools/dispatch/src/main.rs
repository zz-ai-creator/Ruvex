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
        let mut counts = [None; 256];
        let mut task = Task::start(&program, FRAME).unwrap();
        for _ in 0..LIMIT {
            let op = task.current_opcode().expect("expected a task instruction");
            counts[op as usize].get_or_insert((op, 0u64)).1 += 1;
            let mut one = 1;
            match task.resume(&mut one) {
                Progress::Paused => assert_eq!(one, 0),
                Progress::Done(Value::Number(x)) if x.to_bits() == expected.to_bits() => {
                    assert_eq!(one, 0);
                    let mut report = BTreeMap::new();
                    for (op, count) in counts.into_iter().flatten() {
                        report.insert(format!("{op:?}"), count);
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

/// Snapshot accounting outside the timing loop. A final explicit collection
/// separates unreachable temporary allocations from the retained graph.
fn heap_probe(line: &str) -> String {
    let (expected, source) = line.split_once('\t').unwrap();
    let expected: f64 = expected.parse().unwrap();
    assert!(expected.is_finite());
    let program = compile_script(source).unwrap();
    let mut task = Task::start(&program, FRAME).unwrap();
    let mut fuel = LIMIT;
    match task.resume(&mut fuel) {
        Progress::Done(Value::Number(n)) if n.to_bits() == expected.to_bits() => {}
        other => panic!("unexpected execution result {other:?}"),
    }
    let end = task.heap_stats();
    #[cfg(feature = "snapshot-profile")]
    let extra = format!(" snapshot_growths={}", end.snapshot_growths);
    #[cfg(not(feature = "snapshot-profile"))]
    let extra = "";
    let retained = task.collect().unwrap();
    format!(
        "fuel={} allocations={} peak_bytes={} collections={} reclaimed={} live_entries={} live_bytes={} retained_entries={} retained_bytes={} traced={}{extra}",
        LIMIT - fuel,
        end.allocations,
        end.peak_bytes,
        end.collections,
        end.reclaimed,
        end.live_entries,
        end.live_bytes,
        retained.live_entries,
        retained.live_bytes,
        retained.mark_visits - end.mark_visits,
    )
}

#[test]
fn heap_report_separates_final_collection() {
    let report = heap_probe("42\t[21,21].reduce((a,b)=>a+b,0)");
    let fields: BTreeMap<_, _> = report
        .split_whitespace()
        .map(|pair| {
            let (name, value) = pair.split_once('=').unwrap();
            (name, value.parse::<u64>().unwrap())
        })
        .collect();
    assert_eq!(
        fields["allocations"],
        fields["live_entries"] + fields["reclaimed"]
    );
    assert!(fields["peak_bytes"] >= fields["live_bytes"]);
    assert!(fields["live_bytes"] > fields["retained_bytes"]);
    assert!(fields["live_entries"] > fields["retained_entries"]);
    assert_eq!(fields["collections"], 0);
}

/// Separate fresh task setup, first execution and a second invocation.
/// Compilation, destruction, output and validation are outside each timer.
fn phases(line: &str) -> String {
    let (expected, source) = line.split_once('\t').unwrap();
    let expected = expected.parse::<f64>().unwrap();
    assert!(expected.is_finite());
    let program = compile_script(source).unwrap();
    let mut samples = Vec::with_capacity(12);
    for _ in 0..12 {
        let mut first = LIMIT;
        let mut second = LIMIT;
        let start = Instant::now();
        let mut task = Task::start(&program, FRAME).unwrap();
        let ready = Instant::now();
        let result = task.resume(&mut first);
        let end = Instant::now();
        assert!(
            matches!(result, Progress::Done(Value::Number(x)) if x.to_bits()==expected.to_bits())
        );
        let initial = task.heap_stats();
        let reset = Instant::now();
        task.restart().unwrap();
        let resumed = Instant::now();
        let result = task.resume(&mut second);
        let done = Instant::now();
        assert!(
            matches!(result, Progress::Done(Value::Number(x)) if x.to_bits()==expected.to_bits())
        );
        let final_stats = task.heap_stats();
        samples.push([
            (ready - start).as_nanos(),
            (end - ready).as_nanos(),
            (resumed - reset).as_nanos(),
            (done - resumed).as_nanos(),
            u128::from(LIMIT - first),
            u128::from(LIMIT - second),
            initial.peak_bytes as u128,
            final_stats.peak_bytes as u128,
        ]);
    }
    format!("{samples:?}")
}

#[test]
fn phase_samples_cover_fresh_and_restarted_tasks() {
    let output = phases("42\t(function(){let o={a:42};return o.a})()");
    assert_eq!(output.matches('[').count(), 13);
}

#[test]
#[should_panic]
fn phase_samples_check_second_result() {
    phases("1\tglobalThis.n=(globalThis.n||0)+1");
}

fn main() {
    let profile = match std::env::args().nth(1).as_deref() {
        Some("--phases") => {
            for line in io::stdin().lines() {
                println!("{}", phases(&line.unwrap()));
            }
            return;
        }
        Some("--profile") => true,
        Some("--time") => false,
        Some("--heap") => {
            for line in io::stdin().lines() {
                println!("{}", heap_probe(&line.unwrap()));
            }
            return;
        }
        _ => panic!("expected --profile, --phases, --heap or --time"),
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

#[test]
fn profile_includes_opcodes_unique_to_installed_units() {
    for line in [
        "42\t(function(x){return eval('x*7')})(6)",
        "42\tFunction('x','return x*7')(6)",
    ] {
        let profile = probe(line, true);
        assert!(
            profile.split_whitespace().any(|s| s == "Times=1"),
            "{profile}"
        );
        let total: u64 = profile
            .split_whitespace()
            .map(|s| s.split_once('=').unwrap().1.parse::<u64>().unwrap())
            .sum();
        assert_eq!(
            total,
            probe(line, false)
                .split_whitespace()
                .nth(2)
                .unwrap()
                .parse::<u64>()
                .unwrap()
        );
    }
}
