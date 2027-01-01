use ruvex_bytecode::{Fault, Function, Op::*, Program};
use ruvex_heap::StorageError;
use ruvex_value::Value;
use ruvex_vm::{Exception, Progress, Task};

fn body(start: u32, slots: u16, parameters: u8, parent: u16, cells: u16) -> Function {
    Function {
        start,
        slots,
        parameters,
        length: parameters,
        parent,
        cells,
        strict: false,
        constructible: false,
        class_constructor: false,
        derived: false,
        parameter_patterns: false,
        generator: false,
        asynchronous: false,
    }
}
#[test]
fn saving_live_registers_and_escaped_bindings_at_every_cut() {
    let words = vec![
        Text.indexed(4, 0),
        Text.indexed(5, 1),
        Plus.abc(4, 4, 5),
        Closure.indexed(0, 1),
        Empty.abc(1, 0, 0),
        Constant.indexed(2, 0),
        Call.abc(0, 0, 1),
        Call.abc(3, 0, 0),
        Plus.abc(4, 4, 3),
        Return.abc(4, 0, 0),
        InitCell.abc(2, 0, 0),
        Closure.indexed(0, 2),
        Return.abc(0, 0, 0),
        LoadCell.abc(1, 1, 0),
        Increment.abc(0, 1, 0),
        Return.abc(0, 0, 0),
    ];
    let p = Program::verify_unit(
        6,
        words,
        vec![41.],
        vec![vec![65], vec![66]],
        vec![],
        vec![
            body(0, 6, 0, 0, 0),
            body(10, 3, 1, 0, 1),
            body(13, 2, 0, 1, 0),
        ],
    )
    .unwrap();
    for cut in 0..16 {
        let mut task = Task::start(&p, 2048).unwrap();
        task.set_collection_interval(core::num::NonZeroU32::new(1));
        let mut left = cut;
        assert_eq!(task.resume(&mut left), Progress::Paused);
        assert_eq!(left, 0);
        for _ in cut..15 {
            let pc = task.position();
            task.collect().unwrap();
            assert_eq!(task.resume(&mut 0), Progress::Paused);
            assert_eq!(pc, task.position());
            assert_eq!(task.resume(&mut 1), Progress::Paused);
        }
        assert_eq!(
            task.resume(&mut 1),
            Progress::Done(Value::String(&[65, 66, 52, 50]))
        );
        assert_eq!(task.call_depth(), 0);
        assert_eq!(task.collect().unwrap().live_entries, 1);
    }
}
#[test]
fn verify_all_arguments_and_partition_bodies() {
    let make = |w| {
        Program::verify_unit(
            6,
            w,
            vec![],
            vec![],
            vec![],
            vec![body(0, 6, 0, 0, 0), body(8, 2, 0, 0, 0)],
        )
    };
    let mut words: Vec<_> = (0..6).map(|i| Empty.abc(i, 0, 0)).collect();
    words.extend([Call.abc(0, 0, 4), Return.abc(0, 0, 0), Return.abc(1, 0, 0)]);
    let p = make(words.clone()).unwrap();
    assert!((0..6).all(|i| p.live_in(6).unwrap().contains(i)));
    for i in 0..6 {
        let mut w = words.clone();
        w[i] = Empty.abc(((i + 1) % 6) as u8, 0, 0);
        assert_eq!(make(w).unwrap_err().fault, Fault::Uninitialized);
    }
    for (i, word, fault) in [
        (6, Call.abc(0, 250, 250), Fault::Register),
        (7, Empty.abc(0, 0, 0), Fault::Fallthrough),
        (7, Jump.branch(0, 0).unwrap(), Fault::Target),
        (8, Jump.branch(0, -2).unwrap(), Fault::Target),
        (8, Return.abc(2, 0, 0), Fault::Register),
        (8, Closure.indexed(1, 1), Fault::Fallthrough),
        (6, Arguments.abc(0, 0, 0), Fault::Reserved),
        (6, MapArgument.abc(0, 0, 0), Fault::Reserved),
        (6, Closure.indexed(0, 0), Fault::Pool),
        (6, LoadCell.abc(0, 0, 0), Fault::Register),
        (6, InitCell.abc(0, 1, 0), Fault::Reserved),
    ] {
        let mut w = words.clone();
        w[i] = word;
        assert_eq!(make(w).unwrap_err().fault, fault);
    }
}
#[test]
fn recursion_is_iterative_and_bounded() {
    let p = Program::verify_unit(
        2,
        vec![
            Closure.indexed(0, 1),
            Empty.abc(1, 0, 0),
            Call.abc(0, 0, 0),
            Return.abc(0, 0, 0),
            Call.abc(0, 0, 0),
            Return.abc(0, 0, 0),
        ],
        vec![],
        vec![],
        vec![],
        vec![body(0, 2, 0, 0, 0), body(4, 2, 0, 0, 0)],
    )
    .unwrap();
    let mut t = Task::start(&p, 1 << 20).unwrap();
    assert_eq!(t.resume(&mut 514), Progress::Paused);
    assert_eq!(t.call_depth(), 512);
    assert_eq!(t.collect().unwrap().live_entries, 1);
    assert_eq!(t.resume(&mut 1024), Progress::Failed(StorageError::Limit));
    assert_eq!(t.collect().unwrap().live_entries, 0);
    let mut tiny = Task::start(&p, 2 * size_of::<ruvex_heap::PropertyValue>()).unwrap();
    assert_eq!(tiny.resume(&mut 5), Progress::Failed(StorageError::Limit));
    let mut catchable = Task::start(&p, 1 << 20).unwrap();
    catchable.set_catchable_call_depth(true);
    assert_eq!(
        catchable.resume(&mut 4096),
        Progress::Thrown(Exception::RangeError)
    );
    let mut small = Task::start(&p, 2 * size_of::<ruvex_heap::PropertyValue>()).unwrap();
    small.set_catchable_call_depth(true);
    assert_eq!(small.resume(&mut 5), Progress::Failed(StorageError::Limit));
    let non = Program::verify(
        2,
        vec![
            Null.abc(0, 0, 0),
            Empty.abc(1, 0, 0),
            Call.abc(1, 0, 0),
            Return.abc(1, 0, 0),
        ],
        vec![],
    )
    .unwrap();
    assert_eq!(
        Task::start(&non, 4096).unwrap().resume(&mut 3),
        Progress::Thrown(Exception::TypeError)
    );
}

#[test]
fn variable_call_reads_the_entire_window_and_rejects_a_sparse_list() {
    let words = vec![
        Closure.indexed(0, 1),
        Empty.abc(1, 0, 0),
        NewArray.abc(2, 0, 0),
        Elide.abc(2, 0, 0),
        CallList.abc(0, 0, 2),
        Return.abc(0, 0, 0),
        Rest.abc(2, 0, 0),
        Return.abc(2, 0, 0),
    ];
    let f = Function {
        length: 0,
        ..body(6, 3, 1, 0, 0)
    };
    let make = |code| {
        Program::verify_unit(
            3,
            code,
            vec![],
            vec![],
            vec![],
            vec![body(0, 3, 0, 0, 0), f],
        )
    };
    let p = make(words.clone()).unwrap();
    assert!((0..3).all(|i| p.live_in(4).unwrap().contains(i)));
    let mut t = Task::start(&p, 4096).unwrap();
    assert_eq!(t.resume(&mut 20), Progress::Failed(StorageError::Kind));
    for (i, bad, fault) in [
        (4, ConstructList.abc(0, 2, 0), Fault::Register),
        (4, CallList.abc(0, 0, 3), Fault::Register),
        (1, Empty.abc(0, 0, 0), Fault::Uninitialized),
        (6, Rest.abc(2, 1, 0), Fault::Reserved),
        (6, Rest.abc(2, 0, 1), Fault::Reserved),
    ] {
        let mut w = words.clone();
        w[i] = bad;
        assert_eq!(make(w).unwrap_err().fault, fault);
    }
}
