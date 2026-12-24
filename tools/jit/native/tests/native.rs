use ruvex_bytecode::{Op::*, Program};

use ruvex_vm::{Progress, Task};

#[test]
fn native_differential_at_every_cut() {
    for op in [
        Plus, Minus, Times, Quotient, Less, Greater, AtMost, AtLeast, StrictEq, StrictNe,
    ] {
        for (x, y) in [(2., 3.), (-0., 1.), (f64::INFINITY, 0.), (f64::NAN, 4.)] {
            let p = Program::verify(
                3,
                vec![
                    Constant.indexed(2, 0),
                    Constant.indexed(1, 1),
                    op.abc(0, 2, 1),
                    Return.abc(0, 0, 0),
                ],
                vec![x, y],
            )
            .unwrap();
            for cut in 0..=3 {
                let mut t = Task::start(&p, 4096).unwrap();
                ruvex_native::install::<1>(&mut t);
                let mut oracle = Task::start(&p, 4096).unwrap();
                assert_eq!(t.resume(&mut { cut }), oracle.resume(&mut { cut }));
                assert_eq!(t.position(), oracle.position());
                t.collect().unwrap();
                let mut budget = 4 - cut;
                let result = t.resume(&mut budget);
                let expected = oracle.resume(&mut (4 - cut));
                if let (
                    Progress::Done(ruvex_engine::Value::Number(a)),
                    Progress::Done(ruvex_engine::Value::Number(b)),
                ) = (result, expected)
                {
                    assert!(a.to_bits() == b.to_bits() || a.is_nan() && b.is_nan());
                } else {
                    assert_eq!(result, expected);
                }
                assert_eq!(budget, 0);
                assert_eq!(t.accelerator_stats().retired, 3);
            }
        }
    }
}
#[test]
fn frozen_cache_reuses_osr_and_preserves_exception() {
    for phase in 96..=102 {
        let p = Program::verify(
            2,
            vec![
                True.abc(0, 0, 0),
                Constant.indexed(1, 0),
                IfTrue.branch(0, -2).unwrap(),
                Return.abc(1, 0, 0),
            ],
            vec![7.],
        )
        .unwrap();
        let mut t = Task::start(&p, 4096).unwrap();
        ruvex_native::experiment::<1>(&mut t, phase);
        assert_eq!(t.resume(&mut 8), Progress::Paused);
        let before = t.accelerator_stats();
        assert!(before.osr > 0);
        t.freeze_accelerator();
        assert_eq!(t.resume(&mut 8), Progress::Paused);
        let after = t.accelerator_stats();
        assert!(after.osr > before.osr);
        assert_eq!(
            (after.bytes, after.compile_ns),
            (before.bytes, before.compile_ns)
        );
        let p = Program::verify(
            1,
            vec![Constant.indexed(0, 0), Throw.abc(0, 0, 0)],
            vec![11.],
        )
        .unwrap();
        let mut t = Task::start(&p, 4096).unwrap();
        ruvex_native::experiment::<1>(&mut t, phase);
        assert_eq!(
            t.resume(&mut 2),
            Progress::Raised(ruvex_engine::Value::Number(11.))
        );
        assert_eq!(t.accelerator_stats().retired, 1);
    }
}

#[test]
fn distinct_programs_and_bounded_bursts() {
    for value in [1., -17.] {
        let mut words = vec![Constant.indexed(0, 0)];
        words.extend([Increment.abc(0, 0, 0); 70]);
        words.push(Return.abc(0, 0, 0));
        let p = Program::verify(1, words, vec![value]).unwrap();
        let mut t = Task::start(&p, 4096).unwrap();
        ruvex_native::install::<1>(&mut t);
        assert_eq!(t.resume(&mut 35), Progress::Paused);
        assert_eq!(t.position(), 35);
        assert_eq!(t.accelerator_stats().entries, 2);
        assert_eq!(
            t.resume(&mut 37),
            Progress::Done(ruvex_engine::Value::Number(value + 70.))
        );
        assert_eq!(t.accelerator_stats().retired, 71);
    }
}

#[test]
fn unknown_parameter_never_becomes_a_numeric_fact_from_observations() {
    use ruvex_bytecode::Function;
    use ruvex_jit::{
        Entry, Unit,
        ir::{Graph, Verified},
    };
    let root = Function {
        slots: 3,
        ..Function::default()
    };
    let child = Function {
        start: 2,
        slots: 3,
        parameters: 1,
        length: 1,
        ..root
    };
    let p = Program::verify_unit(
        3,
        vec![
            Empty.abc(0, 0, 0),
            Return.abc(0, 0, 0),
            Constant.indexed(0, 0),
            Plus.abc(0, 2, 0),
            Return.abc(0, 0, 0),
        ],
        vec![3.],
        vec![],
        vec![],
        vec![root, child],
    )
    .unwrap();
    let unit = Unit::new(&p, 1, Entry::Function).unwrap();
    let graph = Graph::build(&unit).unwrap();
    let plan = Verified::new(unit, graph).unwrap();
    assert_eq!(plan.operations().map(|n| n.pc).collect::<Vec<_>>(), [2]);
}

#[test]
fn frozen_cold_entry_and_oversized_function_stay_interpreted() {
    for n in [1, 2049] {
        let mut words = vec![Constant.indexed(0, 0); n];
        words.push(Return.abc(0, 0, 0));
        let p = Program::verify(1, words, vec![13.]).unwrap();
        let mut t = Task::start(&p, 4096).unwrap();
        ruvex_native::install::<1>(&mut t);
        if n == 1 {
            t.freeze_accelerator();
        }
        let mut budget = n as u64 + 1;
        assert_eq!(
            t.resume(&mut budget),
            Progress::Done(ruvex_engine::Value::Number(13.))
        );
        assert_eq!(budget, 0);
        assert_eq!(t.accelerator_stats().bytes, 0);
        assert_eq!(t.accelerator_stats().retired, 0);
    }
}

#[test]
fn experimental_reuse_and_aliases() {
    for phase in 96..=108 {
        let mut words = vec![Constant.indexed(0, 0)];
        words.extend([Negate.abc(0, 0, 0); 65]);
        words.push(Return.abc(0, 0, 0));
        let p = Program::verify(1, words, vec![0.]).unwrap();
        let mut t = Task::start(&p, 4096).unwrap();
        ruvex_native::experiment::<1>(&mut t, phase);
        for cut in [1, 31, 32, 33, 65] {
            assert_eq!(t.resume(&mut { cut }), Progress::Paused);
            assert_eq!(t.position(), cut as usize);
            t.collect().unwrap();
            let Progress::Done(ruvex_engine::Value::Number(v)) = t.resume(&mut (67 - cut)) else {
                panic!()
            };
            assert_eq!(v.to_bits(), (-0.0f64).to_bits());
            t.freeze_accelerator();
            t.restart().unwrap();
        }
        assert_eq!(t.accelerator_stats().retired, 330);
    }
}

fn compare_cuts(p: &Program, phase: u8, steps: u64) {
    for cut in 0..=steps {
        let mut t = Task::start(p, 4096).unwrap();
        let mut oracle = Task::start(p, 4096).unwrap();
        ruvex_native::experiment::<1>(&mut t, phase);
        for limit in [cut, steps + 1 - cut] {
            let (mut f, mut g) = (limit, limit);
            assert_eq!(
                t.resume(&mut f),
                oracle.resume(&mut g),
                "phase {phase}, cut {cut}"
            );
            assert_eq!((t.position(), f), (oracle.position(), g));
            if f == 0 && limit == cut {
                t.collect().unwrap();
                oracle.collect().unwrap();
            }
        }
        assert!(t.accelerator_stats().retired > 0);
        assert_eq!(t.accelerator_stats().deopts, 0);
    }
}
#[test]
fn forward_edges_and_joins() {
    for phase in 103..=108 {
        for cond in [True, False] {
            let p = Program::verify(
                3,
                vec![
                    cond.abc(2, 0, 0),
                    IfFalse.branch(2, 2).unwrap(),
                    Constant.indexed(1, 0),
                    Jump.branch(0, 1).unwrap(),
                    Constant.indexed(1, 1),
                    Increment.abc(0, 1, 0),
                    Return.abc(0, 0, 0),
                ],
                vec![3., -4.],
            )
            .unwrap();
            compare_cuts(&p, phase, 5);
            if phase == 108 {
                let mut t = Task::start(&p, 4096).unwrap();
                ruvex_native::experiment::<1>(&mut t, phase);
                let _ = t.resume(&mut 10);
                assert_eq!(t.accelerator_stats().entries, 1);
                assert_eq!(
                    t.accelerator_stats().retired,
                    if cond == True { 5 } else { 4 }
                );
            }
        }
    }
}

#[test]
fn branch_across_output_window() {
    for phase in 105..=108 {
        let mut words = vec![True.abc(1, 0, 0), Constant.indexed(0, 0)];
        words.extend([Increment.abc(0, 0, 0); 29]);
        words.push(IfTrue.branch(1, 1).unwrap());
        words.push(Negate.abc(0, 0, 0));
        words.push(Return.abc(0, 0, 0));
        let p = Program::verify(2, words, vec![1.]).unwrap();
        compare_cuts(&p, phase, 32);
    }
}

#[test]
fn bounded_native_backedge() {
    let p = Program::verify(
        3,
        vec![
            Constant.indexed(0, 0),
            Constant.indexed(1, 1),
            Increment.abc(0, 0, 0),
            Less.abc(2, 0, 1),
            IfTrue.branch(2, -3).unwrap(),
            Return.abc(0, 0, 0),
        ],
        vec![0., 12.],
    )
    .unwrap();
    for phase in 109..=114 {
        compare_cuts(&p, phase, 38);
        let mut t = Task::start(&p, 4096).unwrap();
        ruvex_native::experiment::<1>(&mut t, phase);
        assert_eq!(
            t.resume(&mut 39),
            Progress::Done(ruvex_engine::Value::Number(12.))
        );
        if phase >= 111 {
            assert_eq!(t.accelerator_stats().retired, 38);
            assert_eq!(t.accelerator_stats().osr, 0);
            assert_eq!(t.accelerator_stats().entries, 2);
        }
    }
}

#[test]
fn osr_reenters_after_paid_branch() {
    let p = Program::verify(
        2,
        vec![
            True.abc(0, 0, 0),
            Constant.indexed(1, 0),
            IfTrue.branch(0, -2).unwrap(),
            Return.abc(1, 0, 0),
        ],
        vec![9.],
    )
    .unwrap();
    let mut t = Task::start(&p, 4096).unwrap();
    ruvex_native::experiment::<1>(&mut t, 114);
    assert_eq!(t.resume(&mut 3), Progress::Paused);
    assert_eq!(t.position(), 1);
    t.collect().unwrap();
    assert_eq!(t.resume(&mut 2), Progress::Paused);
    assert_eq!(t.position(), 1);
    assert_eq!(t.accelerator_stats().osr, 1);
    t.freeze_accelerator();
    assert_eq!(t.resume(&mut 1), Progress::Paused);
    assert_eq!(t.accelerator_stats().osr, 2);
}

#[test]
fn paused_at_full_window_reenters_through_osr() {
    // A self-contained loop body has no unproven live-in condition.
    let mut words = vec![True.abc(0, 0, 0)];
    words.extend([Constant.indexed(1, 0); 30]);
    words.push(IfTrue.branch(0, -32).unwrap());
    words.push(Return.abc(1, 0, 0));
    let p = Program::verify(2, words, vec![4.]).unwrap();
    for split in [false, true] {
        let mut t = Task::start(&p, 4096).unwrap();
        ruvex_native::experiment::<1>(&mut t, 114);
        if split {
            assert_eq!(t.resume(&mut 32), Progress::Paused);
            assert_eq!(t.position(), 0);
            t.collect().unwrap();
        }
        let mut fuel = if split { 1 } else { 33 };
        assert_eq!(t.resume(&mut fuel), Progress::Paused);
        assert_eq!(t.position(), 1);
        assert_eq!(t.accelerator_stats().retired, 33);
        assert_eq!(t.accelerator_stats().osr, u64::from(split));
    }
}
