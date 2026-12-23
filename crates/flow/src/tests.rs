use super::*;
use alloc::vec;
use ruvex_bytecode::Program;

#[test]
fn explicit_conditional_and_its_dead_test_collapse() {
    let end = Op::Return.abc(0, 0, 0);
    let mut code = vec![
        Op::True.abc(1, 0, 0),
        Op::IfFalse.branch(1, 1).unwrap(),
        Op::Null.abc(0, 0, 0),
        end,
    ];
    Pass::default().simplify(&mut code, 0, &[]).unwrap();
    assert_eq!(code, [Op::Null.abc(0, 0, 0), end]);
    Program::verify(2, code, vec![]).unwrap();
}

#[test]
fn truthy_branches_keep_the_selected_edge_after_compaction() {
    for (test, want) in [(Op::True, Op::Null), (Op::False, Op::Empty)] {
        let mut words = vec![
            test.abc(0, 0, 0),
            Op::IfTrue.branch(0, 2).unwrap(),
            Op::Empty.abc(1, 0, 0),
            Op::Jump.branch(0, 1).unwrap(),
            Op::Null.abc(1, 0, 0),
            Op::Return.abc(1, 0, 0),
        ];
        Pass::default().simplify(&mut words, 0, &[]).unwrap();
        assert!(words.contains(&want.abc(1, 0, 0)));
        Program::verify(2, words, vec![]).unwrap();
    }
}
#[test]
fn numeric_facts_use_strict_number_equality_and_truth() {
    for (left, right, want) in [
        (0., -0., true),
        (f64::NAN, f64::NAN, false),
        (0., 1., false),
        (2., 2., true),
    ] {
        let mut words = vec![
            Op::Constant.indexed(0, 0),
            Op::Constant.indexed(1, 1),
            Op::StrictEq.abc(0, 0, 1),
            Op::IfFalse.branch(0, 1).unwrap(),
            Op::Return.abc(0, 0, 0),
            Op::Return.abc(0, 0, 0),
        ];
        Pass::default()
            .simplify(&mut words, 0, &[left, right])
            .unwrap();
        assert_eq!(
            words[0],
            if want { Op::True } else { Op::False }.abc(0, 0, 0)
        );
        assert_eq!(words.len(), if want { 3 } else { 4 });
        Program::verify(2, words, vec![left, right]).unwrap();
    }
}

#[test]
fn known_primitive_equality_can_eliminate_a_nullish_guard() {
    for (first, second, equal) in [
        (Op::Null, Op::Empty, true),
        (Op::Empty, Op::Null, true),
        (Op::Empty, Op::False, false),
        (Op::Null, Op::Constant, false),
        (Op::Constant, Op::False, true),
        (Op::True, Op::Constant, false),
    ] {
        for op in [Op::Equal, Op::NotEqual] {
            let end = Op::Return.abc(1, 0, 0);
            let mut words = vec![
                first.abc(0, 0, 0),
                second.abc(1, 0, 0),
                op.abc(1, 0, 1),
                Op::IfFalse.branch(1, 1).unwrap(),
                end,
                end,
            ];
            assert!(candidate(&words));
            Pass::default().simplify(&mut words, 0, &[-0.0]).unwrap();
            let answer = if equal == (op == Op::Equal) {
                Op::True
            } else {
                Op::False
            };
            assert_eq!(words[0], answer.abc(1, 0, 0));
            assert!(!words.iter().any(|x| *x as u8 == Op::IfFalse as u8));
            Program::verify(2, words, vec![-0.0]).unwrap();
        }
    }
}

#[test]
fn branch_to_dead_code_relocates_without_leaking_facts() {
    let mut p = vec![
        Op::Receiver.abc(0, 0, 0),
        Op::IfFalse.branch(0, 2).unwrap(),
        Op::True.abc(0, 0, 0),
        Op::Jump.branch(0, 1).unwrap(),
        Op::False.abc(0, 0, 0),
        Op::Empty.abc(1, 0, 0),
        Op::IfFalse.branch(0, 1).unwrap(),
        Op::Return.abc(0, 0, 0),
        Op::Return.abc(0, 0, 0),
    ];
    Pass::default().simplify(&mut p, 0, &[]).unwrap();
    assert_eq!(p.len(), 8);
    assert_eq!(p[5], Op::IfFalse.branch(0, 1).unwrap());
    let program = Program::verify(2, p, vec![]).unwrap();
    assert!(program.live_in(5).unwrap().contains(0));
}

#[test]
fn backwards_targets_keep_values_and_later_bodies_use_relative_offsets() {
    let mut p = vec![
        Op::Null.abc(0, 0, 0),
        Op::Return.abc(0, 0, 0),
        Op::Constant.indexed(0, 0),
        Op::Empty.abc(1, 0, 0),
        Op::Increment.abc(0, 0, 0),
        Op::IfFalse.branch(0, 1).unwrap(),
        Op::Jump.branch(0, -4).unwrap(),
        Op::Return.abc(0, 0, 0),
    ];
    let mut pass = Pass::default();
    pass.simplify(&mut p, 2, &[2.]).unwrap();
    assert_eq!(p[0], Op::Null.abc(0, 0, 0));
    let code = Program::verify(2, p[2..].to_vec(), vec![2.]).unwrap();
    assert!(code.at(code.words().len() - 2).unwrap().displacement() < 0);
}

#[test]
fn guarded_and_effectful_reads_survive() {
    let mut pass = Pass::default();
    let mut protected = vec![
        Op::Guard.branch(0, 1).unwrap(),
        Op::Get.abc(0, 1, 1),
        Op::Return.abc(0, 0, 0),
    ];
    let unchanged = protected.clone();
    pass.simplify(&mut protected, 0, &[]).unwrap();
    assert_eq!(protected, unchanged);
    let mut code = vec![
        Op::Null.abc(1, 0, 0),
        Op::Get.abc(0, 1, 1),
        Op::True.abc(0, 0, 0),
        Op::Return.abc(0, 0, 0),
    ];
    pass.simplify(&mut code, 0, &[]).unwrap();
    assert_eq!(code.len(), 4);
    Program::verify(2, code, vec![]).unwrap();
}

#[test]
fn malformed_windows_and_branches_cannot_wrap() {
    for op in [
        Op::Call.abc(1, 254, 1),
        Op::CallList.abc(1, 255, 0),
        Op::Jump.branch(0, -2).unwrap(),
        Op::IfFalse.branch(0, 1).unwrap(),
        u32::MAX,
    ] {
        let mut input = vec![op, Op::Return.abc(0, 0, 0)];
        assert_eq!(
            Pass::default().simplify(&mut input, 0, &[]),
            Err(Error::Malformed)
        );
    }
}

#[test]
fn analysis_is_admitted_on_evidence() {
    let input = Op::IfFalse.branch(1, 1).unwrap();
    assert!(!candidate(&[Op::Receiver.abc(1, 0, 0), input]));
    assert!(candidate(&[Op::Null.abc(1, 0, 0), input]));
    assert!(candidate(&[
        Op::True.abc(4, 0, 0),
        Op::Copy.abc(1, 4, 0),
        input
    ]));
    assert!(candidate(&[
        Op::Empty.abc(2, 0, 0),
        Op::Constant.indexed(2, 0)
    ]));
    assert!(candidate(&[
        Op::Constant.indexed(0, 0),
        Op::Null.abc(2, 0, 0),
        Op::StrictEq.abc(1, 0, 2)
    ]));
}

#[test]
fn a_live_call_window_cannot_be_pruned() {
    let mut pass = Pass::default();
    for op in [Op::Call, Op::Construct] {
        let mut words = vec![
            Op::Empty.abc(0, 0, 0),
            Op::Empty.abc(1, 0, 0),
            Op::True.abc(2, 0, 0),
            Op::False.abc(3, 0, 0),
            op.abc(0, 0, 2),
            Op::Return.abc(0, 0, 0),
        ];
        pass.simplify(&mut words, 0, &[]).unwrap();
        assert_eq!(words.len(), 6);
        Program::verify(4, words, vec![]).unwrap();
    }
}

#[test]
fn handler_sees_the_value_before_a_throwing_destination_is_written() {
    let mut code = vec![
        Op::Constant.indexed(0, 0),
        Op::Null.abc(1, 0, 0),
        Op::Guard.branch(2, 4).unwrap(),
        Op::True.abc(3, 0, 0),
        Op::Empty.abc(3, 0, 0),
        Op::Get.abc(0, 1, 1),
        Op::Jump.branch(0, 1).unwrap(),
        Op::Return.abc(0, 0, 0),
        Op::Return.abc(1, 0, 0),
    ];
    Program::verify(4, code.clone(), vec![42.]).unwrap();
    Pass::default().simplify(&mut code, 0, &[42.]).unwrap();
    let p = Program::verify(4, code, vec![42.]).unwrap();
    assert_eq!(p.words().len(), 8);
    assert_eq!(p.at(0).unwrap().op, Op::Constant);
    assert_eq!(p.at(4).unwrap().op, Op::Get);
    assert_eq!(p.handler(4), Some((6, 2)));
    assert!(p.live_in(4).unwrap().contains(0));
    assert!(!p.live_in(4).unwrap().contains(2));
}

#[test]
fn explicit_local_transfer_only_for_the_matching_landing_slot() {
    let mut pass = Pass::default();
    for reg in [0, 1] {
        let mut code = vec![
            Op::Guard.branch(0, 2).unwrap(),
            Op::True.abc(reg, 0, 0),
            Op::Throw.abc(reg, 0, 0),
            Op::Return.abc(0, 0, 0),
        ];
        pass.simplify(&mut code, 0, &[]).unwrap();
        let p = Program::verify(2, code, vec![]).unwrap();
        if reg == 0 {
            assert_eq!(p.words(), [Op::True.abc(0, 0, 0), Op::Return.abc(0, 0, 0)]);
        } else {
            assert_eq!(p.handler(2), Some((3, 0)));
            assert_eq!(p.at(2).unwrap().op, Op::Throw);
        }
    }
}

#[test]
fn guard_endpoints_cannot_cross_or_share_a_landing() {
    for offset in [0, -1, 2, 3, 4] {
        let mut code = vec![
            Op::Guard.branch(0, 3).unwrap(),
            Op::Guard.branch(0, offset).unwrap(),
            Op::Empty.abc(0, 0, 0),
            Op::True.abc(0, 0, 0),
            Op::Return.abc(0, 0, 0),
            Op::Return.abc(0, 0, 0),
        ];
        assert_eq!(
            Pass::default().simplify(&mut code, 0, &[]),
            Err(Error::Malformed)
        );
    }
}

#[test]
fn a_jump_cycle_keeps_a_paid_backward_edge() {
    let mut code = vec![
        Op::Jump.branch(0, 1).unwrap(),
        Op::Null.abc(0, 0, 0),
        Op::Jump.branch(0, -3).unwrap(),
        Op::Return.abc(0, 0, 0),
    ];
    Pass::default().simplify(&mut code, 0, &[]).unwrap();
    let p = Program::verify(1, code, vec![]).unwrap();
    assert_eq!(p.at(0).unwrap().op, Op::Jump);
    assert_eq!(p.at(0).unwrap().displacement(), -1);
}

#[test]
fn small_and_spilled_graphs_reuse_only_cleared_storage() {
    let mut pass = Pass::default();
    for count in [2, 8, 9, 24, 128, 3, 25, 1] {
        let mut code = vec![Op::True.abc(0, 0, 0)];
        for _ in 0..count {
            code.push(Op::IfFalse.branch(0, 1).unwrap());
            code.push(Op::Not.abc(0, 0, 0));
        }
        code.push(Op::Return.abc(0, 0, 0));
        let mut fresh = code.clone();
        pass.simplify(&mut code, 0, &[]).unwrap();
        Pass::default().simplify(&mut fresh, 0, &[]).unwrap();
        assert_eq!(code, fresh);
        Program::verify(1, code, vec![]).unwrap();
    }
    assert!(!pass.targets.is_empty());
    assert!(!pass.scratch.is_empty());
}

#[test]
fn catch_fallthrough_requires_one_entry_and_a_proven_payload() {
    let mut literal = [
        0,
        Op::Empty.abc(3, 0, 0),
        Op::True.abc(3, 0, 0),
        Op::Throw.abc(3, 0, 0),
    ];
    assert_eq!(direct_catch(&mut literal, 3), Some(1));
    assert_eq!(literal[0], Op::True.abc(3, 0, 0));
    let mut local = [0, Op::Empty.abc(3, 0, 0), Op::Throw.abc(2, 0, 0)];
    assert_eq!(direct_catch(&mut local, 3), Some(1));
    assert_eq!(local[0], Op::Copy.abc(3, 2, 0));
    for w in [
        0,
        Op::Get.abc(3, 1, 2),
        Op::Copy.abc(3, 3, 0),
        Op::Return.abc(3, 0, 0),
        Op::Jump.abc(0, 0, 0),
        Op::Guard.branch(1, 1).unwrap(),
        Op::Empty.abc(1, 0, 0),
    ] {
        let mut block = [0, Op::Empty.abc(3, 0, 0), w, Op::Throw.abc(3, 0, 0)];
        let unchanged = block;
        assert_eq!(direct_catch(&mut block, 3), None);
        assert_eq!(block, unchanged);
    }
}

#[test]
fn conditional_back_edge_crossing_a_return_requests_simplification() {
    for op in [Op::IfTrue, Op::IfFalse] {
        let mut code = vec![
            Op::Return.abc(0, 0, 0),
            Op::Increment.abc(1, 1, 0),
            Op::Less.abc(2, 1, 0),
            op.branch(2, -4).unwrap(),
            Op::Return.abc(1, 0, 0),
        ];
        assert!(candidate(&code));
        Pass::default().simplify(&mut code, 0, &[]).unwrap();
        assert_eq!(code, [Op::Return.abc(0, 0, 0), Op::Return.abc(1, 0, 0)]);
    }
}
