//! Register placement and budget sensitivity. No source compiler involved.
use ruvex_bytecode::{Op::*, Program};
use ruvex_value::Value;
use ruvex_vm::{Progress, Task};
use std::time::Instant;

const PRIMARY: [[u8; 5]; 4] = [
    [0, 1, 2, 3, 4],
    [4, 3, 2, 1, 0],
    [0, 3, 6, 9, 12],
    [15, 0, 14, 1, 13],
];
const RESERVED: [[u8; 5]; 1] = [[19, 2, 7, 16, 11]];

fn program([i, limit, sum, tmp, flag]: [u8; 5], n: u32) -> Program {
    Program::verify(
        20,
        vec![
            Constant.indexed(i, 0),
            Constant.indexed(limit, 1),
            Constant.indexed(sum, 0),
            BitXor.abc(tmp, i, limit),
            Plus.abc(sum, sum, tmp),
            Increment.abc(i, i, 0),
            Less.abc(flag, i, limit),
            IfFalse.branch(flag, 1).unwrap(),
            Jump.branch(0, -6).unwrap(),
            Return.abc(sum, 0, 0),
        ],
        vec![0., n as f64],
    )
    .unwrap()
}

fn check(p: &Program, n: u32, quantum: u64) -> u128 {
    let mut task = Task::start(p, 4096).unwrap();
    let mut remaining = 3 + 6 * u64::from(n);
    let start = Instant::now();
    loop {
        let mut fuel = remaining.min(quantum);
        assert_ne!(fuel, 0);
        remaining -= fuel;
        let progress = task.resume(&mut fuel);
        assert_eq!(fuel, 0);
        if remaining == 0 {
            let elapsed = start.elapsed().as_nanos();
            let expected: u64 = (0..n).map(|i| u64::from(i ^ n)).sum();
            assert_eq!(progress, Progress::Done(Value::Number(expected as f64)));
            return elapsed;
        }
        assert_eq!(progress, Progress::Paused);
    }
}

pub fn run(validation: bool) {
    let layouts: &[_] = if validation { &RESERVED } else { &PRIMARY };
    let n = if validation { 4099 } else { 4096 };
    let programs: Vec<_> = layouts.iter().map(|&r| program(r, n)).collect();
    for round in 0..18 {
        let mut sums = [0u128; 2];
        for p in &programs {
            for j in 0..2 {
                let k = (round + j) % 2;
                sums[k] += check(p, n, [u64::MAX, 1][k]);
            }
        }
        if round >= 2 {
            println!("{} {} {}", layouts.len(), sums[0], sums[1]);
        }
    }
}

#[test]
fn every_budget_matches() {
    for &layout in PRIMARY.iter().chain(&RESERVED) {
        assert_eq!(PRIMARY.contains(&layout), !RESERVED.contains(&layout));
        let p = program(layout, 17);
        for fuel in 1..=106 {
            check(&p, 17, fuel);
        }
    }
}
