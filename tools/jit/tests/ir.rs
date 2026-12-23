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
