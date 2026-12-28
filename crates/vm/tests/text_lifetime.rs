//! Verified loops exercise collection through the ordinary VM.
use ruvex_bytecode::{Op::*, Program};
use ruvex_value::Value;
use ruvex_vm::{Progress, Task};

fn repeated(count: u32) -> Program {
    // Keep the first computed string live in r5 across all subsequent allocations.
    Program::verify_literals(
        7,
        vec![
            Constant.indexed(0, 0),
            Constant.indexed(1, 1),
            Constant.indexed(2, 2),
            Text.indexed(3, 0),
            Text.indexed(4, 1),
            Plus.abc(5, 4, 3),
            Plus.abc(6, 3, 4),
            Plus.abc(0, 0, 1),
            Less.abc(6, 0, 2),
            IfFalse.branch(6, 1).unwrap(),
            Jump.branch(0, -5).unwrap(),
            Return.abc(5, 0, 0),
        ],
        vec![0.0, 1.0, f64::from(count)],
        vec![vec![65], vec![66]],
    )
    .unwrap()
}

#[test]
fn bounded_live_set_in_long_loop() {
    let program = repeated(50000);
    let mut t = Task::with_limits(&program, 1024, 512).unwrap();
    t.set_text_reuse(false);
    let mut budget = 5_000_000;
    let actual = t.resume(&mut budget);
    println!("status {actual:?}, spent {}", 5_000_000 - budget);
    assert_eq!(actual, Progress::Done(Value::String(&[66, 65])));
    assert_eq!(5_000_000 - budget, 250006);
    let stats = t.heap_stats();
    println!("heap {stats:?}");
    assert!(stats.peak_bytes <= 512);
    assert_eq!(stats.allocations, 50001);
    assert!(stats.collections > 0);
    let after = t.collect().unwrap();
    assert_eq!(after.live_entries, 1);
    assert_eq!(after.reclaimed, 50000);
    assert_eq!(
        t.resume(&mut budget),
        Progress::Done(Value::String(&[66, 65]))
    );
    assert_eq!(5_000_000 - budget, 250006);
}

#[test]
fn every_pause_matches_an_uncollected_run() {
    let p = repeated(64);
    let total = 5 * 64 + 6;
    let mut reference = Task::start(&p, 1024).unwrap();
    reference.set_text_reuse(false);
    let mut budget = total;
    let output = reference.resume(&mut budget);
    assert_eq!(output, Progress::Done(Value::String(&[66, 65])));
    assert_eq!(budget, 0);
    let mut t = Task::with_limits(&p, 1024, 512).unwrap();
    for step in 0..total {
        let saved = t.position();
        t.collect().unwrap();
        let mut zero = 0;
        assert_eq!(t.resume(&mut zero), Progress::Paused);
        assert_eq!(saved, t.position());
        let mut one = 1;
        let actual = t.resume(&mut one);
        if step + 1 == total {
            assert_eq!(actual, output)
        } else {
            assert_eq!(actual, Progress::Paused)
        }
        assert_eq!(one, 0);
    }
    assert_eq!(reference.heap_stats().collections, 0);
    assert_eq!(t.heap_stats().collections, total);
}

#[test]
fn collect_both_branch_arms_and_aliased_writes() {
    for seed in 0..64u64 {
        let mut state = seed + 1;
        let mut reg = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            2 + (state % 10) as u8
        };
        let mut code = vec![Text.indexed(0, 0), Text.indexed(1, 1)];
        for i in 2..12 {
            code.push(Plus.abc(i, 0, 1))
        }
        for i in 0..32 {
            let a = reg();
            let b = reg();
            code.push(Copy.abc(a, b, 0));
            code.push(if (i + seed) % 2 == 0 {
                True.abc(12, 0, 0)
            } else {
                False.abc(12, 0, 0)
            });
            code.push(IfFalse.branch(12, 2).unwrap());
            code.push(Plus.abc(a, a, 0));
            code.push(Jump.branch(0, 1).unwrap());
            code.push(Plus.abc(a, 1, b));
        }
        code.push(Return.abc(reg(), 0, 0));
        let p = Program::verify_literals(13, code, vec![], vec![vec![0xd800], vec![66]]).unwrap();
        let mut reference = Task::start(&p, 2048).unwrap();
        reference.set_text_reuse(false);
        let mut budget = 2000;
        let expected = reference.resume(&mut budget);
        assert!(matches!(expected, Progress::Done(Value::String(_))));
        let mut t = Task::start(&p, 2048).unwrap();
        for i in 0..2000 - budget {
            t.collect().unwrap();
            let mut one = 1;
            if i + 1 == 2000 - budget {
                assert_eq!(t.resume(&mut one), expected, "seed {seed}");
            } else {
                assert_eq!(t.resume(&mut one), Progress::Paused, "seed {seed}");
            }
        }
        assert_eq!(t.collect().unwrap().live_entries, 1);
    }
}

#[test]
fn failing_allocation_does_not_repeat_after_resume() {
    let p = Program::verify_literals(
        3,
        vec![
            Text.indexed(0, 0),
            Text.indexed(1, 1),
            Plus.abc(2, 0, 1),
            Plus.abc(2, 2, 0),
            Return.abc(2, 0, 0),
        ],
        vec![],
        vec![vec![65], vec![66]],
    )
    .unwrap();
    let mut task = Task::with_limits(&p, 512, ruvex_heap::text_charge(2).unwrap()).unwrap();
    let mut left = 10;
    let expected = Progress::Failed(ruvex_heap::StorageError::Limit);
    assert_eq!(task.resume(&mut left), expected);
    assert_eq!(left, 6);
    assert_eq!(task.heap_stats().collections, 1);
    assert_eq!(task.collect().unwrap().live_bytes, 0);
    assert_eq!(task.resume(&mut left), expected);
    assert_eq!(left, 6);
}

#[test]
fn alias_keeps_old_buffer_alive() {
    // r3 still names the value overwritten in r2. Reusing that buffer
    // for the next addition would corrupt the return value.
    let p = Program::verify_literals(
        4,
        vec![
            Text.indexed(0, 0),
            Text.indexed(1, 1),
            Plus.abc(2, 0, 1),
            Copy.abc(3, 2, 0),
            Null.abc(2, 0, 0),
            Plus.abc(2, 1, 0),
            Return.abc(3, 0, 0),
        ],
        vec![],
        vec![vec![65], vec![66]],
    )
    .unwrap();
    let mut t = Task::start(&p, 1024).unwrap();
    t.set_text_reuse(true);
    let mut fuel = 7;
    assert_eq!(
        t.resume(&mut fuel),
        Progress::Done(Value::String(&[65, 66]))
    );
    assert_eq!(t.reused_text_buffers(), 0);
}

#[test]
fn bounded_reuse_allocation_and_explicit_collection() {
    let p = repeated(50000);
    let mut t = Task::with_limits(&p, 1024, 512).unwrap();
    t.set_text_reuse(true);
    let mut budget = 250006;
    assert_eq!(
        t.resume(&mut budget),
        Progress::Done(Value::String(&[66, 65]))
    );
    assert_eq!(budget, 0);
    assert_eq!(
        t.reused_text_buffers(),
        if cfg!(feature = "disable-text-buffer-reuse") {
            0
        } else {
            49999
        }
    );
    let stats = t.heap_stats();
    assert_eq!(stats.peak_bytes, 2 * ruvex_heap::text_charge(2).unwrap());
    assert_eq!(stats.collections, 0);
    assert_eq!(t.collect().unwrap().live_entries, 1);
    let mut t = Task::with_limits(&p, 1024, 512).unwrap();
    t.set_text_reuse(true);
    let mut before = 9;
    assert_eq!(t.resume(&mut before), Progress::Paused);
    t.collect().unwrap(); // Invalidate a pending reuse candidate.
    let mut after = 250006 - 9;
    assert_eq!(
        t.resume(&mut after),
        Progress::Done(Value::String(&[66, 65]))
    );
    assert_eq!(
        t.reused_text_buffers(),
        if cfg!(feature = "disable-text-buffer-reuse") {
            0
        } else {
            49998
        }
    );
}

#[test]
fn scheduled_tracing_is_semantically_invisible() {
    let program = repeated(127);
    let mut t = Task::start(&program, 1024).unwrap();
    t.set_text_reuse(false);
    t.set_collection_interval(core::num::NonZeroU32::new(16));
    let mut budget = 127 * 5 + 6;
    assert_eq!(
        t.resume(&mut budget),
        Progress::Done(Value::String(&[66, 65]))
    );
    assert_eq!(budget, 0);
    assert_eq!(t.heap_stats().collections, 7);
    assert_eq!(t.collect().unwrap().live_entries, 1);
}

#[test]
fn typeof_preserves_utf16_budget_and_roots() {
    for (input, expected) in [(Empty, "undefined"), (Null, "object"), (True, "boolean")] {
        let program = Program::verify_literals(
            1,
            vec![input.abc(0, 0, 0), TypeOf.abc(0, 0, 0), Return.abc(0, 0, 0)],
            vec![],
            vec![],
        )
        .unwrap();
        let units: Vec<_> = expected.encode_utf16().collect();
        let bytes = ruvex_heap::text_charge(units.len()).unwrap();
        let mut task = Task::with_limits(&program, 1024, bytes).unwrap();
        assert_eq!(task.resume(&mut 2), Progress::Paused);
        assert_eq!(task.collect().unwrap().live_bytes, bytes);
        assert_eq!(task.resume(&mut 1), Progress::Done(Value::String(&units)));
        assert_eq!(task.collect().unwrap().live_entries, 1);
        let mut small = Task::with_limits(&program, 1024, bytes - 1).unwrap();
        assert_eq!(
            small.resume(&mut 10),
            Progress::Failed(ruvex_heap::StorageError::Limit)
        );
        assert_eq!(small.collect().unwrap().live_bytes, 0);
    }
}
