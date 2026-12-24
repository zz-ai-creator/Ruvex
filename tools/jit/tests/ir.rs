use ruvex_bytecode::{Op::*, Program};
use ruvex_jit::{Entry, Unit, ir::*};
fn graph(words: Vec<u32>) -> Graph {
    let p = Program::verify(3, words, vec![0.]).unwrap();
    Graph::build(&Unit::new(&p, 0, Entry::Function).unwrap()).unwrap()
}
#[test]
fn diamond() {
    let g = graph(vec![
        True.abc(0, 0, 0),
        IfTrue.branch(0, 2).unwrap(),
        False.abc(1, 0, 0),
        Jump.branch(0, 1).unwrap(),
        True.abc(1, 0, 0),
        Return.abc(1, 0, 0),
    ]);
    assert_eq!(g.blocks[3].idom, Some(0));
    assert_eq!(g.blocks[3].params, [1]);
    assert_eq!(g.nodes[5].inputs, [Value::Param(3, 1)]);
    for (id, pc) in [(1, 2), (2, 4)] {
        assert_eq!(g.blocks[id].successors[0].args, [Value::Def(pc)]);
    }
}
#[test]
fn loop_carried_alias() {
    let g = graph(vec![
        Constant.indexed(1, 0),
        Increment.abc(1, 1, 0),
        IfTrue.branch(1, -2).unwrap(),
        Return.abc(1, 0, 0),
    ]);
    assert_eq!(g.backedges, [(1, 1)]);
    assert_eq!(g.nodes[1].inputs, [Value::Param(1, 1)]);
    assert_eq!(g.blocks[1].successors[1].args, [Value::Def(1)]);
}
#[test]
fn exceptional_edge_preserves_old_destination() {
    let g = graph(vec![
        True.abc(0, 0, 0),
        Null.abc(1, 0, 0),
        Guard.branch(2, 2).unwrap(),
        Get.abc(0, 1, 1),
        Return.abc(1, 0, 0),
        Plus.abc(0, 0, 2),
        Return.abc(0, 0, 0),
    ]);
    let edge = &g.blocks[0].successors[0];
    assert_eq!(edge.args, [Value::Def(0), Value::Exception(3)]);
    assert_eq!(g.nodes[3].effect, Effect::Runtime);
}
#[test]
fn osr_has_its_own_root() {
    let p = Program::verify(
        2,
        vec![
            Constant.indexed(1, 0),
            Increment.abc(1, 1, 0),
            IfTrue.branch(1, -2).unwrap(),
            Return.abc(1, 0, 0),
        ],
        vec![0.],
    )
    .unwrap();
    let g = Graph::build(&Unit::new(&p, 0, Entry::Backedge { branch: 2 }).unwrap()).unwrap();
    assert_eq!(g.entry, 1);
    assert_eq!(g.blocks[0].idom, None);
    assert_eq!(g.blocks[1].idom, Some(1));
    assert_eq!(g.blocks[1].params, [1]);
}
#[test]
fn verifier_checks_effects_types_and_recovery() {
    let p = Program::verify(
        2,
        vec![
            Constant.indexed(0, 0),
            Copy.abc(1, 0, 0),
            Plus.abc(0, 0, 1),
            Return.abc(0, 0, 0),
        ],
        vec![3.],
    )
    .unwrap();
    let u = Unit::new(&p, 0, Entry::Function).unwrap();
    let g = Graph::build(&u).unwrap();
    assert_eq!(
        Verified::new(u.clone(), g.clone())
            .unwrap()
            .operations()
            .count(),
        3
    );
    for i in 0..4 {
        let mut bad = g.clone();
        match i {
            0 => bad.nodes[3].effect = Effect::Pure,
            1 => bad.nodes[2].pc = 100,
            2 => bad.nodes[1].inputs.clear(),
            _ => bad.blocks[0].idom = None,
        }
        assert!(Verified::new(u.clone(), bad).is_err());
    }
}

#[test]
fn mixed_phi_is_not_a_number() {
    let p = Program::verify(
        3,
        vec![
            True.abc(0, 0, 0),
            IfTrue.branch(0, 2).unwrap(),
            Constant.indexed(1, 0),
            Jump.branch(0, 1).unwrap(),
            False.abc(1, 0, 0),
            Increment.abc(2, 1, 0),
            Return.abc(2, 0, 0),
        ],
        vec![-0.],
    )
    .unwrap();
    for phase in 103..=114 {
        let unit = Unit::new(&p, 0, Entry::Function).unwrap();
        let graph = Graph::build(&unit).unwrap();
        let mut verified = Verified::new(unit, graph).unwrap();
        verified.extend_scalars(phase).unwrap();
        assert!(!verified.operations().any(|n| n.pc == 5));
    }
}

#[test]
fn only_function_root_proves_carried_value() {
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
        vec![0., 9.],
    )
    .unwrap();
    for entry in [Entry::Function, Entry::Backedge { branch: 4 }] {
        let u = Unit::new(&p, 0, entry).unwrap();
        let graph = Graph::build(&u).unwrap();
        let mut v = Verified::new(u, graph).unwrap();
        let loops = v.natural_loops().unwrap();
        assert_eq!(loops.len(), 1);
        assert_eq!((loops[0].header, loops[0].latch), (2, 4));
        v.extend_scalars(110).unwrap();
        assert_eq!(v.operations().any(|n| n.pc == 2), entry == Entry::Function);
    }
}

#[test]
fn nested_and_multiple_latches() {
    let p = Program::verify(
        2,
        vec![
            True.abc(0, 0, 0),
            False.abc(1, 0, 0),
            IfTrue.branch(1, -1).unwrap(),
            IfFalse.branch(0, -3).unwrap(),
            IfTrue.branch(1, -4).unwrap(),
            Return.abc(0, 0, 0),
        ],
        vec![],
    )
    .unwrap();
    let u = Unit::new(&p, 0, Entry::Function).unwrap();
    let g = Graph::build(&u).unwrap();
    let v = Verified::new(u, g).unwrap();
    let loops = v.natural_loops().unwrap();
    assert_eq!(loops.iter().filter(|l| l.header == 1).count(), 2);
    assert!(loops.iter().any(|l| l.header == 2 && l.members == [2]));
}

#[test]
fn changed_type_on_backedge_invalidates_numeric_use() {
    let p = Program::verify(
        3,
        vec![
            Constant.indexed(0, 0),
            Increment.abc(1, 0, 0),
            True.abc(0, 0, 0),
            IfTrue.branch(0, -3).unwrap(),
            Return.abc(1, 0, 0),
        ],
        vec![0.],
    )
    .unwrap();
    let u = Unit::new(&p, 0, Entry::Function).unwrap();
    let g = Graph::build(&u).unwrap();
    let mut v = Verified::new(u, g).unwrap();
    v.extend_scalars(114).unwrap();
    assert!(!v.operations().any(|n| n.pc == 1));
}
