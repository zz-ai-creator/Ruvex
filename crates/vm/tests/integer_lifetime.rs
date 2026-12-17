//! Every physical register can independently retain an integer magnitude.
use ruvex_bytecode::{Op::*, Program};
use ruvex_value::Value;
use ruvex_vm::{Progress, Task};

#[test]
fn every_register_is_a_live_root_then_releases_its_magnitude() {
    let mut words = Vec::new();
    for i in 0..=u8::MAX {
        words.push(BigInt.indexed(i, 0));
        words.push(Plus.abc(i, i, i));
    }
    for i in 1..=u8::MAX {
        words.push(Plus.abc(0, 0, i));
    }
    words.push(Return.abc(0, 0, 0));
    let p = Program::verify_pools(256, words, vec![], vec![], vec![vec![1]]).unwrap();
    let mut t = Task::start(&p, 65536).unwrap();
    assert_eq!(t.resume(&mut 512), Progress::Paused);
    assert_eq!(t.collect().unwrap().live_entries, 256);
    for n in (1..256).rev() {
        assert_eq!(t.resume(&mut 1), Progress::Paused);
        assert_eq!(t.collect().unwrap().live_entries, n);
    }
    let expected = Progress::Done(Value::BigInt {
        negative: false,
        words: &[512],
    });
    assert_eq!(t.resume(&mut 1), expected);
    assert_eq!(t.collect().unwrap().live_entries, 1);
    assert_eq!(t.resume(&mut 0), expected);
}

#[test]
fn shared_magnitude_with_opposite_sign_survives_collection() {
    let p = Program::verify_pools(
        2,
        vec![
            BigInt.indexed(0, 0),
            Plus.abc(0, 0, 0),
            Negate.abc(1, 0, 0),
            Plus.abc(0, 0, 1),
            Return.abc(0, 0, 0),
        ],
        vec![],
        vec![],
        vec![vec![0xffffffff, 0xffffffff]],
    )
    .unwrap();
    let mut t = Task::start(&p, 1024).unwrap();
    assert_eq!(t.resume(&mut 3), Progress::Paused);
    assert_eq!(t.collect().unwrap().live_entries, 1);
    assert_eq!(
        t.resume(&mut 2),
        Progress::Done(Value::BigInt {
            negative: false,
            words: &[]
        })
    );
}
