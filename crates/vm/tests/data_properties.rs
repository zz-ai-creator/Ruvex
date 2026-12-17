use ruvex_bytecode::{Fault, Op::*, Program};
use ruvex_heap::StorageError;
use ruvex_value::Value;
use ruvex_vm::{Exception, Feature, Progress, Task};

fn program(words: Vec<u32>) -> Program {
    Program::verify_literals(5, words, vec![42.], vec![vec![120], vec![65], vec![66]]).unwrap()
}
#[test]
fn receiver_key_and_value_remain_live() {
    let p = program(vec![
        NewObject.abc(0, 0, 0),
        Text.indexed(1, 0),
        Text.indexed(2, 1),
        Text.indexed(3, 2),
        Plus.abc(2, 2, 3),
        Define.abc(0, 1, 2),
        Empty.abc(2, 0, 0),
        NewObject.abc(4, 0, 0),
        SetPrototype.abc(4, 0, 0),
        Empty.abc(0, 0, 0),
        Get.abc(4, 4, 1),
        Return.abc(4, 0, 0),
    ]);
    let mask = p.live_in(5).unwrap();
    assert!((0..3).all(|i| mask.contains(i)));
    assert!(!p.live_in(6).unwrap().contains(2));
    let mut t = Task::start(&p, 2048).unwrap();
    for i in 1..p.words().len() {
        assert_eq!(t.resume(&mut 1), Progress::Paused);
        assert_eq!(t.position(), i);
        let stats = t.collect().unwrap();
        if i == 9 {
            assert_eq!(stats.live_entries, 3)
        }
    }
    assert_eq!(t.resume(&mut 1), Progress::Done(Value::String(&[65, 66])));
    assert_eq!(t.collect().unwrap().live_entries, 1);
}

#[test]
fn object_terminals_and_unsupported_coercion() {
    let p = program(vec![NewObject.abc(0, 0, 0), Return.abc(0, 0, 0)]);
    let mut t = Task::start(&p, 2048).unwrap();
    assert_eq!(t.resume(&mut 2), Progress::Object);
    assert_eq!(t.collect().unwrap().live_entries, 1);
    assert_eq!(t.resume(&mut 0), Progress::Object);
    let p = program(vec![
        NewObject.abc(0, 0, 0),
        Plus.abc(1, 0, 0),
        Return.abc(1, 0, 0),
    ]);
    let mut t = Task::start(&p, 2048).unwrap();
    assert_eq!(
        t.resume(&mut 2),
        Progress::Unsupported(Feature::ObjectCoercion)
    );
    assert_eq!(t.collect().unwrap().live_entries, 0);
}

#[test]
fn malformed_and_unusual_receivers_fail_closed() {
    for op in [Define, Set, StrictSet] {
        for i in 0..3 {
            let words = (0..3)
                .filter(|r| *r != i)
                .map(|r| Null.abc(r, 0, 0))
                .chain([op.abc(0, 1, 2), Return.abc(1, 0, 0)])
                .collect();
            assert_eq!(
                Program::verify(3, words, vec![]).unwrap_err().fault,
                Fault::Uninitialized
            );
        }
        let p = program(vec![
            Null.abc(0, 0, 0),
            op.abc(0, 0, 0),
            Return.abc(0, 0, 0),
        ]);
        let mut t = Task::start(&p, 2048).unwrap();
        assert_eq!(t.resume(&mut 3), Progress::Thrown(Exception::TypeError));
    }
    let p = program(vec![NewObject.abc(0, 0, 0), Return.abc(0, 0, 0)]);
    let mut t = Task::with_limits(&p, 4096, 0).unwrap();
    let mut fuel = 3;
    assert_eq!(t.resume(&mut fuel), Progress::Failed(StorageError::Limit));
    assert_eq!(fuel, 2);
    assert_eq!(t.heap_stats().live_entries, 0);
}
