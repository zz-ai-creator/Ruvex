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
    for phase in (103..=108)
        .chain(157..=168)
        .chain(175..=178)
        .chain(212..218)
        .chain(222..228)
        .chain(234..237)
    {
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

#[test]
fn pipeline_and_cold_loop() {
    let mut seen = std::collections::BTreeSet::new();
    for phase in ruvex_native::ORDER {
        assert!(seen.insert(phase));
    }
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
    for phase in [133, 134, 115, 120, 127, 128] {
        let mut t = Task::start(&p, 4096).unwrap();
        ruvex_native::experiment::<128>(&mut t, phase);
        assert_eq!(
            t.resume(&mut 39),
            Progress::Done(ruvex_engine::Value::Number(12.))
        );
        // The interpreter can fuse a full first activation into one admission.
        t.restart().unwrap();
        assert_eq!(
            t.resume(&mut 39),
            Progress::Done(ruvex_engine::Value::Number(12.))
        );
        let stats = t.accelerator_stats();
        if phase == 133 {
            assert_eq!(stats.functions, 0)
        } else {
            assert!(stats.compile_units > 0 && stats.retired > 0);
        }
        compare_cuts(&p, phase, 38);
    }
}
#[test]
fn helpers_never_count_as_native() {
    let p = Program::verify(1, vec![Null.abc(0, 0, 0), Return.abc(0, 0, 0)], vec![]).unwrap();
    let mut t = Task::start(&p, 4096).unwrap();
    ruvex_native::experiment::<1>(&mut t, 128);
    assert_eq!(t.resume(&mut 1), Progress::Paused);
    let stats = t.accelerator_stats();
    assert_eq!((stats.helpers, stats.retired, t.position()), (1, 0, 1));
}

fn script_diff(src: &str, phase: u8) -> ruvex_vm::jit::Stats {
    use ruvex_engine::{Task, compile_script_with_large_functions};
    let p = compile_script_with_large_functions(src, 262144).unwrap();
    let mut vm = Task::with_limits(&p, 1 << 20, 32 << 20).unwrap();
    let mut t = Task::with_limits(&p, 1 << 20, 32 << 20).unwrap();
    ruvex_native::experiment::<1>(&mut t, phase);
    for allowance in [1, 3, 8, 32, 40000] {
        let (mut a, mut b) = (allowance, allowance);
        let x = format!("{:?}", t.resume(&mut a));
        let y = format!("{:?}", vm.resume(&mut b));
        assert_eq!((&x, a), (&y, b), "{src} at {phase}");
        if x != "Paused" {
            assert!(x.starts_with("Done"), "{x}");
            return t.accelerator_stats();
        }
    }
    panic!("unfinished")
}
#[test]
fn guest_calls() {
    for phase in (121..=126).chain(169..=174) {
        script_diff("function f(x){return x<=0?1:f(x-1)*x} f(7)", phase);
        script_diff("function h(a,b){return a+b} h(2,4)", phase);
        script_diff(
            "function g(){return 7} let s=0; for(let i=0;i<30;i++){s+=g()} s",
            phase,
        );
        use ruvex_bytecode::Function;
        let f = Function {
            slots: 3,
            ..Function::default()
        };
        let p = Program::verify_unit(
            3,
            vec![
                Closure.indexed(0, 1),
                Empty.abc(1, 0, 0),
                Call.abc(2, 0, 0),
                Increment.abc(2, 2, 0),
                Return.abc(2, 0, 0),
                Constant.indexed(2, 0),
                Return.abc(2, 0, 0),
            ],
            vec![7.],
            vec![],
            vec![],
            vec![f, Function { start: 5, ..f }],
        )
        .unwrap();
        let mut t = Task::start(&p, 1 << 20).unwrap();
        ruvex_native::experiment::<1>(&mut t, phase);
        assert_eq!(
            t.resume(&mut 7),
            Progress::Done(ruvex_engine::Value::Number(8.))
        );
        let stats = t.accelerator_stats();
        if phase >= 124 {
            assert!(stats.native_calls > 0, "{stats:?}");
        }
        if phase >= 171 {
            t.freeze_accelerator();
            t.restart().unwrap();
            assert_eq!(
                t.resume(&mut 7),
                Progress::Done(ruvex_engine::Value::Number(8.))
            );
            assert_eq!(t.accelerator_stats().linked_calls, 1);
        }
        compare_leaf(&p, phase);
    }
}

fn compare_leaf(p: &Program, phase: u8) {
    for cut in 0..7 {
        let mut t = Task::start(p, 1 << 20).unwrap();
        ruvex_native::experiment::<1>(&mut t, phase);
        let mut vm = Task::start(p, 1 << 20).unwrap();
        assert_eq!(t.resume(&mut { cut }), vm.resume(&mut { cut }));
        assert_eq!(
            (t.position(), t.call_depth()),
            (vm.position(), vm.call_depth())
        );
        t.collect().unwrap();
        vm.collect().unwrap();
        assert_eq!(t.resume(&mut (7 - cut)), vm.resume(&mut (7 - cut)));
    }
}

#[test]
fn effects_and_cold_edges() {
    for phase in [129, 130, 131, 132, 116, 117] {
        for src in [
            "let o={x:3}; let n=0; for(let i=0;i<4;i++){n+=o.x+(i%2)} n",
            "let o={get x(){throw 3}}; let n; try {n=o.x} catch(e){n=e} n",
            "let t='a'; t+=String(2); t.length",
            "let x=1;if(x<3){x+=3}else{x+=4}x",
            "function f(a){return a===undefined?0:a} f()+f(3)",
        ] {
            script_diff(src, phase);
        }
    }
}

#[test]
fn folded_diamond_and_overwrites() {
    let p = Program::verify(
        3,
        vec![
            True.abc(0, 0, 0),
            IfFalse.branch(0, 2).unwrap(),
            Constant.indexed(1, 0),
            Jump.branch(0, 1).unwrap(),
            Constant.indexed(1, 1),
            Increment.abc(2, 1, 0),
            Return.abc(2, 0, 0),
        ],
        vec![-0., 10.],
    )
    .unwrap();
    use ruvex_jit::{
        Entry, Unit,
        ir::{Graph, Verified},
    };
    let u = Unit::new(&p, 0, Entry::Function).unwrap();
    let g = Graph::build(&u).unwrap();
    let mut v = Verified::new(u, g).unwrap();
    v.extend_scalars(114).unwrap();
    assert_eq!(v.constants()[5], Some(1.));
    for phase in [116, 117] {
        compare_cuts(&p, phase, 5);
    }
}

#[test]
fn dead_bank_store_preserves_midpoint() {
    let p = Program::verify(
        1,
        vec![
            Constant.indexed(0, 0),
            Constant.indexed(0, 1),
            Return.abc(0, 0, 0),
        ],
        vec![-0., 7.],
    )
    .unwrap();
    compare_cuts(&p, 117, 2);
    script_diff(
        "let c=0; let o={get x(){c++;throw 1}};try{o.x}catch(e){} c",
        132,
    );
}

#[test]
fn packed_exits_and_repeated_values() {
    let p = Program::verify(
        4,
        vec![
            Constant.indexed(0, 0),
            Constant.indexed(1, 1),
            Plus.abc(2, 0, 1),
            Plus.abc(3, 0, 1),
            Plus.abc(0, 2, 3),
            Return.abc(0, 0, 0),
        ],
        vec![7., 4.],
    )
    .unwrap();
    use ruvex_jit::{
        Entry, Unit,
        ir::{Graph, Verified},
    };
    let u = Unit::new(&p, 0, Entry::Function).unwrap();
    let g = Graph::build(&u).unwrap();
    let v = Verified::new(u, g).unwrap();
    assert_eq!(v.available_values()[3], Some(2));
    for phase in [118, 119, 135, 136, 137, 138, 139, 140] {
        compare_cuts(&p, phase, 5);
        script_diff("let v=0;for(let i=0;i<80;i++){v+=i*i+i*i}v", phase);
    }
}

#[test]
fn bounded_recursive_trampoline() {
    use ruvex_bytecode::Function;
    let f = Function {
        slots: 3,
        ..Function::default()
    };
    let p = Program::verify_unit(
        3,
        vec![
            Closure.indexed(0, 1),
            Empty.abc(1, 0, 0),
            Call.abc(2, 0, 0),
            Return.abc(2, 0, 0),
            Constant.indexed(2, 0),
            Call.abc(2, 0, 0),
            Return.abc(2, 0, 0),
        ],
        vec![3.],
        vec![],
        vec![],
        vec![f, Function { start: 4, ..f }],
    )
    .unwrap();
    for phase in [125, 126, 138, 140, 173, 174] {
        let mut t = Task::start(&p, 1 << 20).unwrap();
        let mut vm = Task::start(&p, 1 << 20).unwrap();
        ruvex_native::experiment::<1>(&mut t, phase);
        for n in [32, 1, 80, 5000] {
            let (mut a, mut b) = (n, n);
            assert_eq!(t.resume(&mut a), vm.resume(&mut b));
            assert_eq!(
                (a, t.call_depth(), t.position()),
                (b, vm.call_depth(), vm.position())
            );
            if n == 32 {
                assert!(t.accelerator_stats().recursive_entries > 0);
                t.freeze_accelerator();
                t.collect().unwrap();
                vm.collect().unwrap();
            }
        }
    }
}

#[test]
fn repeated_loop_expression_with_cuts() {
    let p = Program::verify(
        5,
        vec![
            Constant.indexed(0, 0),
            Constant.indexed(1, 1),
            Plus.abc(2, 0, 1),
            Plus.abc(3, 0, 1),
            Plus.abc(4, 2, 3),
            Increment.abc(0, 0, 0),
            Less.abc(2, 0, 1),
            IfTrue.branch(2, -6).unwrap(),
            Return.abc(4, 0, 0),
        ],
        vec![0., 7.],
    )
    .unwrap();
    for phase in [118, 138, 140, 148, 149, 150] {
        compare_cuts(&p, phase, 44);
    }
}

#[test]
fn generalized_layouts_and_numeric_equality() {
    for (x, y, d) in [(0, 1, 2), (2, 0, 1), (1, 2, 0)] {
        for (a, b) in [(-0., 0.), (f64::NAN, 4.), (f64::INFINITY, 1.), (3., 3.)] {
            for op in [Equal, NotEqual] {
                let p = Program::verify(
                    3,
                    vec![
                        Constant.indexed(x, 0),
                        Constant.indexed(y, 1),
                        ToNumeric.abc(x, x, 0),
                        op.abc(d, x, y),
                        Return.abc(d, 0, 0),
                    ],
                    vec![a, b],
                )
                .unwrap();
                compare_cuts(&p, 140, 4);
                let mut t = Task::start(&p, 4096).unwrap();
                ruvex_native::experiment::<1>(&mut t, 140);
                let _ = t.resume(&mut 5);
                assert_eq!(t.accelerator_stats().retired, 4);
            }
        }
    }
}

#[test]
fn cold_transfer_is_counted_once() {
    use ruvex_bytecode::Function;
    let f = Function {
        slots: 3,
        ..Function::default()
    };
    let p = Program::verify_unit(
        3,
        vec![
            Closure.indexed(0, 1),
            Empty.abc(1, 0, 0),
            Call.abc(2, 0, 0),
            Return.abc(2, 0, 0),
            Constant.indexed(2, 0),
            Call.abc(2, 0, 0),
            Return.abc(2, 0, 0),
        ],
        vec![3.],
        vec![],
        vec![],
        vec![f, Function { start: 4, ..f }],
    )
    .unwrap();
    let mut t = Task::start(&p, 1 << 20).unwrap();
    ruvex_native::experiment::<2>(&mut t, 125);
    assert_eq!(t.resume(&mut 4), Progress::Paused);
    assert_eq!(t.accelerator_stats().probes, 1);
    assert_eq!(t.accelerator_stats().functions, 0);
}

#[test]
fn frozen_rejections_and_resume() {
    let p = Program::verify(
        3,
        vec![
            Constant.indexed(0, 0),
            Constant.indexed(1, 1),
            Plus.abc(2, 0, 1),
            Return.abc(2, 0, 0),
        ],
        vec![2., 5.],
    )
    .unwrap();
    for phase in (145..=150).chain(200..206) {
        compare_cuts(&p, phase, 4);
        let mut t = Task::start(&p, 4096).unwrap();
        ruvex_native::experiment::<128>(&mut t, phase);
        t.freeze_accelerator();
        let mut vm = Task::start(&p, 4096).unwrap();
        for _ in 0..4 {
            let (mut f, mut g) = (1, 1);
            assert_eq!(t.resume(&mut f), vm.resume(&mut g));
            assert_eq!((f, t.position()), (g, vm.position()));
        }
        let s = t.accelerator_stats();
        assert_eq!((s.retired, s.compile_units, s.compile_ns), (0, 0, 0));
        if (148..=150).contains(&phase) {
            assert_eq!(s.refused[0], 3);
        }
        script_diff("function f(n){return n<2?n:f(n-1)+1} f(7)", phase);
    }
}

#[test]
fn frozen_contract_prefixes_and_kills() {
    let p = Program::verify(
        4,
        vec![
            Constant.indexed(0, 0),
            Constant.indexed(1, 1),
            Plus.abc(0, 0, 1),
            Times.abc(0, 0, 1),
            Less.abc(3, 1, 0),
            Return.abc(0, 0, 0),
        ],
        vec![1., 3.],
    )
    .unwrap();
    for phase in (151..=156).chain(206..212) {
        let mut t = Task::start(&p, 4096).unwrap();
        ruvex_native::experiment::<1>(&mut t, phase);
        assert_eq!(
            t.resume(&mut 6),
            Progress::Done(ruvex_engine::Value::Number(12.))
        );
        t.freeze_accelerator();
        let ns = t.accelerator_stats().compile_ns;
        for cut in 0..=6 {
            t.restart().unwrap();
            let mut vm = Task::start(&p, 4096).unwrap();
            for limit in [cut, 6 - cut] {
                if limit == 0 {
                    continue;
                }
                let (mut x, mut y) = (limit, limit);
                assert_eq!(t.resume(&mut x), vm.resume(&mut y));
                assert_eq!((x, t.position()), (y, vm.position()));
                if t.position() < 6 {
                    t.collect().unwrap();
                    vm.collect().unwrap();
                }
            }
        }
        assert_eq!(t.accelerator_stats().compile_ns, ns);
        if (152..=156).contains(&phase) {
            assert!(t.accelerator_stats().contracted > 0);
        }
        script_diff("function f(a){let x=a; x=3; x=x+1;return x} f('x')", phase);
    }
}

#[test]
fn wide_region_fuel_and_terminal_edges() {
    for op in [IfTrue, IfFalse] {
        for cond in [True, False] {
            let p = Program::verify(
                2,
                vec![
                    Constant.indexed(0, 0),
                    cond.abc(1, 0, 0),
                    op.branch(1, 1).unwrap(),
                    Negate.abc(0, 0, 0),
                    Return.abc(0, 0, 0),
                ],
                vec![4.],
            )
            .unwrap();
            let mut t = Task::start(&p, 4096).unwrap();
            ruvex_native::experiment::<1>(&mut t, 162);
            let _ = t.resume(&mut 10);
            t.freeze_accelerator();
            t.restart().unwrap();
            let mut vm = Task::start(&p, 4096).unwrap();
            for n in [3, 2] {
                let (mut x, mut y) = (n, n);
                assert_eq!(t.resume(&mut x), vm.resume(&mut y));
                assert_eq!((x, t.position()), (y, vm.position()));
            }
            assert_eq!(t.accelerator_stats().contracted, 3);
        }
    }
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
        vec![0., 60.],
    )
    .unwrap();
    for phase in (157..=168)
        .chain(175..=178)
        .chain(212..218)
        .chain(222..228)
        .chain(234..237)
    {
        let mut t = Task::start(&p, 4096).unwrap();
        ruvex_native::experiment::<1>(&mut t, phase);
        assert_eq!(
            t.resume(&mut 183),
            Progress::Done(ruvex_engine::Value::Number(60.))
        );
        if [161, 162].contains(&phase) {
            assert_eq!(t.accelerator_stats().long_lengths[2][31], 1);
        }
        t.freeze_accelerator();
        for cut in [
            1, 2, 3, 4, 5, 31, 32, 33, 63, 64, 95, 96, 127, 128, 129, 180, 181, 182,
        ] {
            t.restart().unwrap();
            let mut vm = Task::start(&p, 4096).unwrap();
            for n in [cut, 183 - cut] {
                let (mut x, mut y) = (n, n);
                assert_eq!(t.resume(&mut x), vm.resume(&mut y));
                assert_eq!((x, t.position()), (y, vm.position()));
                if n == cut {
                    t.collect().unwrap();
                    vm.collect().unwrap();
                }
            }
        }
    }
}

#[test]
fn verified_normal_edge_keeps_the_vm_producer() {
    use ruvex_jit::{Entry, Unit, ir::Verified};
    let p = Program::verify(
        3,
        vec![
            Null.abc(0, 0, 0),
            Not.abc(1, 0, 0),
            IfFalse.branch(1, 1).unwrap(),
            Constant.indexed(2, 0),
            Return.abc(0, 0, 0),
        ],
        vec![1.],
    )
    .unwrap();
    let mut proof = Verified::from_unit(Unit::new(&p, 0, Entry::Function).unwrap()).unwrap();
    proof.prove_scalars(164, true).unwrap();
    assert!(!proof.operations().any(|n| n.pc == 1));
    assert!(proof.operations().any(|n| n.pc == 2));
    for phase in (163..=168).chain(237..=239) {
        for src in [
            "function f(x){let n=0;while(n<10){n++;if(!x)break;}return n}f(0)+f(1)",
            "function f(o){let n=+o;while(n<5)n++;return n}f('2')",
            "function f(x){try{return +x}catch(e){return 7}}f(3n)",
            "let x=1; for(let i=0;i<20;++i){x*=2;if(i>3)x-=1}x",
        ] {
            script_diff(src, phase);
        }
    }
}

#[test]
fn call_recovery_and_live_arguments() {
    for phase in (169..=174).chain(228..=233) {
        for src in [
            "function f(x){if(x===0)throw 17;return f(x-1)}try{f(7)}catch(e){e+1}",
            "function f(x,y){return y}const g=f;g(2,8)",
            "function f(x){return x} f()",
            "function a(){return 3} function b(){return 4}function h(x){let f=x?a:b;return f()} h(1)+h(0)",
        ] {
            script_diff(src, phase);
        }
    }
}

#[test]
fn two_entry_cycle_and_frozen_miss() {
    for cond in [True, False] {
        let p = Program::verify(
            3,
            vec![
                Constant.indexed(0, 0),
                Constant.indexed(1, 1),
                cond.abc(2, 0, 0),
                IfTrue.branch(2, 1).unwrap(),
                Increment.abc(0, 0, 0),
                Increment.abc(0, 0, 0),
                Less.abc(2, 0, 1),
                IfTrue.branch(2, -4).unwrap(),
                Return.abc(0, 0, 0),
            ],
            vec![0., 6.],
        )
        .unwrap();
        for phase in [164, 165, 167, 168] {
            compare_cuts(&p, phase, 21);
            let mut t = Task::start(&p, 4096).unwrap();
            let mut vm = Task::start(&p, 4096).unwrap();
            ruvex_native::experiment::<128>(&mut t, phase);
            t.freeze_accelerator();
            for _ in 0..22 {
                assert_eq!(t.resume(&mut 1), vm.resume(&mut 1));
                assert_eq!(t.position(), vm.position());
            }
            let stats = t.accelerator_stats();
            assert_eq!((stats.retired, stats.compile_units), (0, 0));
            if phase == 168 {
                assert!(stats.paths[0] > 0);
            }
            if phase == 167 {
                assert!(stats.refused[5] > 0);
            }
        }
    }
}

#[test]
fn live_leaf_result_and_unwind_after_freeze() {
    use ruvex_bytecode::Function;
    let f = Function {
        slots: 5,
        ..Function::default()
    };
    for argc in [0, 1, 2] {
        let p = Program::verify_unit(
            5,
            vec![
                Closure.indexed(0, 1),
                Empty.abc(1, 0, 0),
                Constant.indexed(2, 0),
                Constant.indexed(3, 1),
                Call.abc(4, 0, argc),
                Return.abc(4, 0, 0),
                Constant.indexed(3, 1),
                Return.abc(2, 0, 0),
            ],
            vec![5., 7.],
            vec![],
            vec![],
            vec![
                f,
                Function {
                    start: 6,
                    parameters: 1,
                    ..f
                },
            ],
        )
        .unwrap();
        let mut t = Task::start(&p, 1 << 20).unwrap();
        ruvex_native::experiment::<1>(&mut t, 174);
        let _ = t.resume(&mut 30);
        t.freeze_accelerator();
        t.restart().unwrap();
        let mut vm = Task::start(&p, 1 << 20).unwrap();
        assert_eq!(t.resume(&mut 30), vm.resume(&mut 30));
        assert_eq!(t.accelerator_stats().linked_calls, 1);
    }
    let p = ruvex_engine::compile_script_with_large_functions(
        "function f(x){if(x===0)throw {n:42};return 1+f(x-1)}try{f(8)}catch(e){e.n}",
        262144,
    )
    .unwrap();
    let mut t = Task::start(&p, 1 << 20).unwrap();
    ruvex_native::experiment::<1>(&mut t, 174);
    let _ = t.resume(&mut 1000);
    t.freeze_accelerator();
    t.restart().unwrap();
    let mut vm = Task::start(&p, 1 << 20).unwrap();
    for _ in 0..1000 {
        let x = t.resume(&mut 1);
        let paused = matches!(x, Progress::Paused);
        assert_eq!(x, vm.resume(&mut 1));
        assert_eq!(
            (t.position(), t.call_depth()),
            (vm.position(), vm.call_depth())
        );
        if !paused {
            return;
        }
        t.collect().unwrap();
        vm.collect().unwrap();
    }
    panic!("unwind stalled")
}

#[test]
fn frozen_index_preserves_code_and_budget() {
    let p = Program::verify(
        3,
        vec![
            Constant.indexed(0, 0),
            Constant.indexed(1, 1),
            Times.abc(2, 0, 1),
            Return.abc(2, 0, 0),
        ],
        vec![3., 4.],
    )
    .unwrap();
    for phase in (175..=178).chain(234..237) {
        let mut t = Task::start(&p, 4096).unwrap();
        ruvex_native::experiment::<1>(&mut t, phase);
        assert_eq!(
            t.resume(&mut 4),
            Progress::Done(ruvex_engine::Value::Number(12.))
        );
        let before = t.accelerator_stats();
        t.freeze_accelerator();
        t.freeze_accelerator();
        t.restart().unwrap();
        assert_eq!(
            t.resume(&mut 4),
            Progress::Done(ruvex_engine::Value::Number(12.))
        );
        let after = t.accelerator_stats();
        assert!(after.retired > before.retired && after.metadata > 0);
        assert_eq!(
            (after.bytes, after.compile_ns),
            (before.bytes, before.compile_ns)
        );
    }
}
