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
    ruvex_native::install::<1>(&mut t);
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
    ruvex_native::install::<1>(&mut t);
    assert_eq!(
        t.resume(&mut 2),
        Progress::Raised(ruvex_engine::Value::Number(11.))
    );
    assert_eq!(t.accelerator_stats().retired, 1);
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
