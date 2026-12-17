//! External numeric scripts. The plain run uses the public execute path.
//! A separate invocation measures setup, resume and teardown boundaries.
use ruvex_bytecode::Program;
use ruvex_engine::{Progress, Task, Value, compile_script, execute};
use std::{env, fs, hint::black_box, io, time::Instant};

const FUEL: u64 = 100_000_000;
const FRAME: usize = 65536;

fn full(p: &Program, expected: f64) {
    let Value::Number(v) = black_box(execute(p, FUEL, FRAME).unwrap()) else {
        panic!("expected a numeric result")
    };
    assert_eq!(v.to_bits(), expected.to_bits());
}

fn phases(p: &Program, expected: f64) -> [u128; 9] {
    let mut fuel = FUEL;
    let t = Instant::now();
    let mut task = Task::start(p, FRAME).unwrap();
    let start = Instant::now();
    let v = task.resume(&mut fuel);
    let end = Instant::now();
    let Progress::Done(Value::Number(v)) = v else {
        panic!("unexpected completion {v:?}")
    };
    assert_eq!(v.to_bits(), expected.to_bits());
    let stats = task.heap_stats();
    let release = Instant::now();
    drop(task);
    [
        start.duration_since(t).as_nanos(),
        end.duration_since(start).as_nanos(),
        release.elapsed().as_nanos(),
        (FUEL - fuel).into(),
        stats.peak_bytes as u128,
        stats.allocations.into(),
        stats.collections.into(),
        stats.requested_bytes.into(),
        stats.reclaimed_bytes.into(),
    ]
}

fn main() {
    let mut args = env::args().skip(1);
    let src = fs::read_to_string(args.next().expect("input file")).unwrap();
    let expected: f64 = args.next().expect("expected result").parse().unwrap();
    assert!(expected.is_finite());
    let split = match args.next().as_deref() {
        None => false,
        Some("--phases") => true,
        _ => panic!("unknown option"),
    };
    assert!(args.next().is_none());
    let start = Instant::now();
    let p = compile_script(&src).unwrap();
    let compile = start.elapsed().as_nanos();
    let first = Instant::now();
    full(&p, expected);
    println!("{compile} {} {expected}", first.elapsed().as_nanos());
    for batch in 0..8 {
        let mut sums = [0u128; 9];
        let start = Instant::now();
        for _ in 0..20 {
            if split {
                for (sum, n) in sums.iter_mut().zip(phases(&p, expected)) {
                    *sum += n;
                }
            } else {
                full(&p, expected)
            }
        }
        let total = start.elapsed().as_nanos() / 20;
        if batch > 0 {
            if split {
                let [a, b, c, d, e, f, g, h, i] = sums.map(|n| n / 20);
                println!("{a} {b} {c} {d} {e} {f} {g} {h} {i}");
            } else {
                println!("{total}");
            }
        }
    }
    // Keep this process alive for a sample taken by the external controller.
    io::stdin().read_line(&mut String::new()).unwrap();
}

#[test]
fn independent_scopes_have_identical_accounting() {
    let p = compile_script("let a=[40,2];a[0]+a[1]").unwrap();
    let a = phases(&p, 42.);
    let b = phases(&p, 42.);
    assert_eq!(a[3..], b[3..]);
    assert!(a[3] > 0 && a[4] > 0);
}
