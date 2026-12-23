use ruvex_bytecode::{Function, Op::*, Program};
use ruvex_jit::*;
use ruvex_value::Value;
use ruvex_vm::{Progress, Task};

// Test backend lowers arbitrary functions to per-PC input checks. It has
// no JS semantics, benchmark knowledge or fixed register assignments.
struct Backend;
struct InputPlan {
    start: usize,
    reads: Vec<Vec<u8>>,
}
impl Compiler for Backend {
    type Code = InputPlan;
    fn compile(&mut self, unit: &Unit<'_>) -> Option<InputPlan> {
        let mut reads = Vec::new();
        for pc in unit.range() {
            let (inputs, _) = unit.instruction(pc)?.register_effects()?;
            reads.push(inputs.collect());
        }
        Some(InputPlan {
            start: unit.range().start,
            reads,
        })
    }
}
impl Executable for InputPlan {
    fn decide(&self, frame: &FrameState<'_>) -> Action {
        let inputs = &self.reads[frame.pc - self.start];
        if inputs.iter().all(|&slot| frame.operand(slot).is_some()) {
            Action::Execute(None)
        } else {
            Action::Deopt
        }
    }
}
fn code(p: &Program, id: u16, entry: Entry) -> Compiled<'_, InputPlan> {
    Compiled::new(Unit::new(p, id, entry).unwrap(), &mut Backend).unwrap()
}
fn execute(_: &FrameState<'_>) -> Action {
    Action::Execute(None)
}

#[test]
fn a_function_needs_no_loop_and_cannot_cross_into_a_sibling() {
    let f = Function {
        slots: 2,
        ..Function::default()
    };
    let p = Program::verify_unit(
        2,
        vec![
            True.abc(0, 0, 0),
            Return.abc(0, 0, 0),
            False.abc(1, 0, 0),
            Return.abc(1, 0, 0),
        ],
        vec![],
        vec![],
        vec![],
        vec![f, Function { start: 2, ..f }],
    )
    .unwrap();
    let u = Unit::new(&p, 1, Entry::Function).unwrap();
    assert_eq!(u.range(), 2..4);
    assert_eq!(u.pc(), 2);
    assert!(u.instruction(1).is_none());
    assert!(u.live_in(3).unwrap().contains(1));
    assert!(Unit::new(&p, 2, Entry::Function).is_none());
}

#[test]
fn backedges_select_a_header_without_matching_a_body() {
    for slot in [0, 3, 7] {
        for width in [1, 4, 19] {
            let mut words = vec![True.abc(slot, 0, 0); width];
            words.push(IfTrue.branch(slot, -(width as i32) - 1).unwrap());
            words.push(Return.abc(slot, 0, 0));
            let p = Program::verify(8, words, vec![]).unwrap();
            let u = Unit::new(&p, 0, Entry::Backedge { branch: width }).unwrap();
            assert_eq!(u.pc(), 0);
            assert!(Unit::new(&p, 0, Entry::Backedge { branch: 0 }).is_none());
            assert!(Unit::new(&p, 0, Entry::Backedge { branch: usize::MAX }).is_none());
            let mut task = Task::start(&p, 4096).unwrap();
            let mut session = Session::new(&mut task);
            let osr = code(&p, 0, u.entry());
            let mut fuel = 2 * (width as u64 + 1);
            assert!(osr.run(&mut session, &mut fuel, || false).is_none());
            let first = code(&p, 0, Entry::Function)
                .run(&mut session, &mut fuel, || false)
                .unwrap();
            assert_eq!(first.reason(), Reason::Backedge);
            assert_eq!(first.pc(), 0);
            assert!(
                code(&p, 0, Entry::Function)
                    .run(&mut session, &mut fuel, || false)
                    .is_none()
            );
            let second = osr.run(&mut session, &mut fuel, || false).unwrap();
            assert_eq!(second.retired(), width as u64 + 1);
            assert_eq!(fuel, 0);
        }
    }
}

#[test]
fn forward_edges_are_not_osr_entries() {
    let p = Program::verify(
        1,
        vec![
            Jump.branch(0, 1).unwrap(),
            False.abc(0, 0, 0),
            True.abc(0, 0, 0),
            Return.abc(0, 0, 0),
        ],
        vec![],
    )
    .unwrap();
    assert!(Unit::new(&p, 0, Entry::Backedge { branch: 0 }).is_none());
    let mut t = Task::start(&p, 4096).unwrap();
    let mut s = Session::new(&mut t);
    let mut fuel = 1;
    let exit = s.run(&mut fuel, || false, |_| Action::Execute(Some(1)));
    assert_eq!((exit.pc(), exit.reason(), fuel), (0, Reason::Deopt, 1));
    assert_eq!(s.run(&mut fuel, || false, execute).pc(), 2);
}

fn addition(x: f64) -> Program {
    Program::verify(
        2,
        vec![
            Constant.indexed(0, 0),
            Copy.abc(1, 0, 0),
            Plus.abc(0, 0, 1),
            Return.abc(0, 0, 0),
        ],
        vec![x],
    )
    .unwrap()
}

#[test]
fn distinct_programs_at_identical_pc_decline_without_polling() {
    let a = addition(21.);
    let b = addition(21.);
    let mut task = Task::start(&b, 4096).unwrap();
    let mut s = Session::new(&mut task);
    let mut fuel = 4;
    assert!(
        code(&a, 0, Entry::Function)
            .run(&mut s, &mut fuel, || panic!())
            .is_none()
    );
    assert_eq!(fuel, 4);
    assert_eq!(task.position(), 0);
}

#[test]
fn actual_frame_materializes_before_helper_without_interpreter_prefix() {
    let p = addition(21.);
    let mut t = Task::start(&p, 4096).unwrap();
    let mut s = Session::new(&mut t);
    let mut fuel = 4;
    let e = s.run(
        &mut fuel,
        || false,
        |f| {
            if f.instruction.op == Plus {
                assert_eq!(f.operand(0), Some(Operand::Number(21.)));
                assert_eq!(f.operand(1), f.operand(0));
                assert_eq!(f.operand(2), None);
                return Action::Helper;
            }
            execute(f)
        },
    );
    assert_eq!(
        (e.pc(), e.retired(), e.reason(), fuel),
        (2, 2, Reason::Helper, 2)
    );
    assert_eq!(s.helper(&mut fuel), Step::Advanced);
    assert_eq!(s.run(&mut fuel, || false, execute).reason(), Reason::Helper);
    assert_eq!(s.helper(&mut fuel), Step::Finished);
    assert!(s.candidate().is_none());
    assert_eq!(t.resume(&mut fuel), Progress::Done(Value::Number(42.)));
    assert_eq!(fuel, 0);
}

#[test]
fn branch_misprediction_never_charges_the_wrong_edge() {
    for op in [IfTrue, IfFalse] {
        for flag in [True, False] {
            let p = Program::verify(
                1,
                vec![
                    flag.abc(0, 0, 0),
                    op.branch(0, 1).unwrap(),
                    False.abc(0, 0, 0),
                    Return.abc(0, 0, 0),
                ],
                vec![],
            )
            .unwrap();
            let mut oracle = Task::start(&p, 4096).unwrap();
            assert_eq!(oracle.resume(&mut 2), Progress::Paused);
            let mut t = Task::start(&p, 4096).unwrap();
            let mut fuel = 2;
            let mut s = Session::new(&mut t);
            let exit = s.run(
                &mut fuel,
                || false,
                |f| {
                    if f.pc == 0 {
                        execute(f)
                    } else {
                        Action::Execute(Some(5 - oracle.position()))
                    }
                },
            );
            assert_eq!((exit.pc(), exit.reason(), fuel), (1, Reason::Deopt, 1));
            let e = s.run(&mut fuel, || false, execute);
            assert_eq!((e.pc(), fuel), (oracle.position(), 0));
            assert_eq!(t.resume(&mut 2), oracle.resume(&mut 2));
        }
    }
}

#[test]
fn every_fuel_cut_and_poll_restores_the_prefix() {
    for x in [-0., 21., -7.25, f64::INFINITY, f64::NAN] {
        let p = addition(x);
        for cut in 0..=3 {
            for interrupt in [true, false] {
                let mut t = Task::start(&p, 4096).unwrap();
                let mut oracle = Task::start(&p, 4096).unwrap();
                assert_eq!(oracle.resume(&mut (cut as u64)), Progress::Paused);
                let mut fuel = if interrupt { 4 } else { cut as u64 };
                let mut polls = 0;
                let e = code(&p, 0, Entry::Function)
                    .run(&mut Session::new(&mut t), &mut fuel, || {
                        polls += 1;
                        interrupt && polls > cut
                    })
                    .unwrap();
                assert_eq!(
                    e.reason(),
                    if interrupt {
                        Reason::Safepoint
                    } else {
                        Reason::FuelExhausted
                    }
                );
                assert_eq!((e.pc(), e.retired()), (oracle.position(), cut as u64));
                assert_eq!(fuel, if interrupt { 4 - cut as u64 } else { 0 });
                t.collect().unwrap();
                let mut rest = 4 - cut as u64;
                let Progress::Done(Value::Number(actual)) = t.resume(&mut rest) else {
                    panic!()
                };
                let Progress::Done(Value::Number(expected)) = oracle.resume(&mut (4 - cut as u64))
                else {
                    panic!()
                };
                if expected.is_nan() {
                    assert!(actual.is_nan());
                } else {
                    assert_eq!(actual.to_bits(), expected.to_bits());
                }
                assert_eq!(rest, 0);
            }
        }
    }
}

#[test]
fn heap_root_survives_collection_and_allocation_is_not_replayed() {
    let p = Program::verify(
        2,
        vec![
            NewObject.abc(0, 0, 0),
            Copy.abc(1, 0, 0),
            Return.abc(1, 0, 0),
        ],
        vec![],
    )
    .unwrap();
    let mut t = Task::start(&p, 4096).unwrap();
    let mut s = Session::new(&mut t);
    let mut fuel = 3;
    assert_eq!(s.run(&mut fuel, || false, execute).reason(), Reason::Helper);
    assert_eq!(s.helper(&mut fuel), Step::Advanced);
    let e = s.run(
        &mut fuel,
        || false,
        |f| {
            if f.instruction.op == Return {
                assert_eq!(f.operand(0), None);
                assert_eq!(f.operand(1), Some(Operand::Root(1)));
                return Action::Deopt;
            }
            execute(f)
        },
    );
    assert_eq!((e.reason(), e.pc(), fuel), (Reason::Deopt, 2, 1));
    assert_eq!(s.collect().unwrap().live_entries, 1);
    assert_eq!(t.resume(&mut fuel), Progress::Object);
    assert_eq!(t.heap_stats().allocations, 1);
}

#[test]
fn thrown_value_uses_original_handler_and_fuel() {
    let p = Program::verify(
        2,
        vec![
            True.abc(0, 0, 0),
            Guard.branch(1, 2).unwrap(),
            Throw.abc(0, 0, 0),
            Return.abc(0, 0, 0),
            Return.abc(1, 0, 0),
        ],
        vec![],
    )
    .unwrap();
    let mut t = Task::start(&p, 4096).unwrap();
    let mut s = Session::new(&mut t);
    let mut fuel = 5;
    assert_eq!(s.run(&mut fuel, || false, execute).pc(), 1);
    assert_eq!(s.helper(&mut fuel), Step::Advanced);
    let e = s.run(
        &mut fuel,
        || false,
        |f| {
            assert_eq!(f.handler, Some((4, 1)));
            execute(f)
        },
    );
    assert_eq!((e.pc(), e.reason()), (2, Reason::Helper));
    assert_eq!(s.helper(&mut fuel), Step::Advanced);
    let paused = s.run(&mut fuel, || false, |_| panic!());
    assert_eq!((paused.pc(), paused.reason(), fuel), (2, Reason::Deopt, 2));
    assert_eq!(s.helper(&mut fuel), Step::Advanced);
    assert_eq!(t.position(), 4);
    assert_eq!(t.resume(&mut fuel), Progress::Done(Value::Boolean(true)));
    assert_eq!(fuel, 0);
}

#[test]
fn interpreter_backedge_enters_nonzero_header_at_exact_budget() {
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
        vec![0., 3.],
    )
    .unwrap();
    let osr = code(&p, 0, Entry::Backedge { branch: 4 });
    for cut in 0..=11 {
        let mut t = Task::start(&p, 4096).unwrap();
        let mut oracle = Task::start(&p, 4096).unwrap();
        let mut s = Session::new(&mut t);
        let mut fuel = cut;
        for _ in 0..cut.min(5) {
            assert_eq!(s.helper(&mut fuel), Step::Advanced);
        }
        if cut >= 5 {
            let e = osr.run(&mut s, &mut fuel, || false).unwrap();
            if e.reason() == Reason::Backedge {
                osr.run(&mut s, &mut fuel, || false).unwrap();
            }
        }
        assert_eq!(oracle.resume(&mut { cut }), Progress::Paused);
        assert_eq!((t.position(), fuel), (oracle.position(), 0));
        let mut rest = 12 - cut;
        assert_eq!(t.resume(&mut rest), Progress::Done(Value::Number(3.)));
        assert_eq!(rest, 0);
    }
}

#[test]
fn nested_activation_rejects_parent_code_and_returns_once() {
    let f = Function {
        slots: 2,
        ..Function::default()
    };
    let p = Program::verify_unit(
        2,
        vec![
            Closure.indexed(0, 1),
            Empty.abc(1, 0, 0),
            Call.abc(0, 0, 0),
            Copy.abc(1, 0, 0),
            Return.abc(1, 0, 0),
            True.abc(0, 0, 0),
            Return.abc(0, 0, 0),
        ],
        vec![],
        vec![],
        vec![],
        vec![f, Function { start: 5, ..f }],
    )
    .unwrap();
    let mut t = Task::start(&p, 65536).unwrap();
    let mut s = Session::new(&mut t);
    let mut fuel = 7;
    for _ in 0..3 {
        assert_eq!(s.helper(&mut fuel), Step::Advanced);
    }
    assert!(
        code(&p, 0, Entry::Function)
            .run(&mut s, &mut fuel, || panic!())
            .is_none()
    );
    let e = code(&p, 1, Entry::Function)
        .run(&mut s, &mut fuel, || false)
        .unwrap();
    assert_eq!((e.pc(), e.reason(), fuel), (6, Reason::Helper, 3));
    assert_eq!(s.helper(&mut fuel), Step::Advanced);
    assert_eq!(t.resume(&mut fuel), Progress::Done(Value::Boolean(true)));
    assert_eq!(fuel, 0);
}

#[test]
fn entry_provenance_survives_new_sessions_and_fused_interpreter_branches() {
    let p = Program::verify(
        1,
        vec![
            True.abc(0, 0, 0),
            IfTrue.branch(0, -2).unwrap(),
            Return.abc(0, 0, 0),
        ],
        vec![],
    )
    .unwrap();
    for interpreter in [true, false] {
        let mut t = Task::start(&p, 4096).unwrap();
        if interpreter {
            assert_eq!(t.resume(&mut 2), Progress::Paused);
        } else {
            assert_eq!(
                Session::new(&mut t).run(&mut 2, || false, execute).reason(),
                Reason::Backedge
            );
        }
        let mut s = Session::new(&mut t);
        assert_eq!(s.helper(&mut 0), Step::FuelExhausted);
        assert!(
            code(&p, 0, Entry::Function)
                .run(&mut s, &mut 2, || panic!())
                .is_none()
        );
        assert_eq!(
            code(&p, 0, Entry::Backedge { branch: 1 })
                .run(&mut s, &mut 2, || false)
                .unwrap()
                .retired(),
            2
        );
    }
}

#[test]
fn compiled_callee_throw_resumes_in_parent_without_replay() {
    let f = Function {
        slots: 3,
        ..Function::default()
    };
    let p = Program::verify_unit(
        3,
        vec![
            Closure.indexed(0, 1),
            Empty.abc(1, 0, 0),
            Guard.branch(2, 2).unwrap(),
            Call.abc(0, 0, 0),
            Return.abc(0, 0, 0),
            Return.abc(2, 0, 0),
            Constant.indexed(0, 0),
            Throw.abc(0, 0, 0),
        ],
        vec![11.],
        vec![],
        vec![],
        vec![f, Function { start: 6, ..f }],
    )
    .unwrap();
    let mut oracle = Task::start(&p, 65536).unwrap();
    let mut expected = 32;
    assert_eq!(
        oracle.resume(&mut expected),
        Progress::Done(Value::Number(11.))
    );
    let mut task = Task::start(&p, 65536).unwrap();
    let mut s = Session::new(&mut task);
    let mut fuel = 32;
    for _ in 0..4 {
        assert_eq!(s.helper(&mut fuel), Step::Advanced);
    }
    let child = code(&p, 1, Entry::Function);
    let e = child.run(&mut s, &mut fuel, || false).unwrap();
    assert_eq!((e.reason(), e.pc(), e.retired()), (Reason::Helper, 7, 1));
    assert_eq!(s.helper(&mut fuel), Step::Advanced);
    assert!(child.run(&mut s, &mut fuel, || panic!()).is_none());
    assert_eq!(task.resume(&mut fuel), Progress::Done(Value::Number(11.)));
    assert_eq!(fuel, expected);
}

#[test]
fn variable_register_windows_preserve_live_operands_and_final_bits() {
    let mut seed = 0x8765_4321u32;
    for _ in 0..64 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let [a, b, c, d] = seed.to_le_bytes();
        let x = f64::from(seed) / 19.;
        let p = Program::verify(
            256,
            vec![
                Constant.indexed(a, 0),
                Copy.abc(b, a, 0),
                Plus.abc(c, a, b),
                Copy.abc(d, c, 0),
                Return.abc(d, 0, 0),
            ],
            vec![x],
        )
        .unwrap();
        let mut t = Task::start(&p, 65536).unwrap();
        let mut fuel = 5;
        let e = code(&p, 0, Entry::Function)
            .run(&mut Session::new(&mut t), &mut fuel, || false)
            .unwrap();
        assert_eq!((e.pc(), e.reason(), fuel), (4, Reason::Helper, 1));
        let Progress::Done(Value::Number(n)) = t.resume(&mut fuel) else {
            panic!()
        };
        assert_eq!(n.to_bits(), (x + x).to_bits());
    }
}
