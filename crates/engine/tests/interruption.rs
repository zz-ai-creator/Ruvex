use core::num::NonZeroU64;
use core::ops::ControlFlow::{Break, Continue};
use ruvex_engine::{Progress, Task, Value, compile_script};

#[test]
fn interrupt_preserves_side_effects_and_exact_fuel() {
    let program =
        compile_script("let n=0; try { for (let i=0; i<25; i++) n+=i; } finally { n++; } n")
            .unwrap();
    let mut reference = Task::start(&program, 4096).unwrap();
    let mut left = 10000;
    let expected = reference.resume(&mut left);
    assert_eq!(expected, Progress::Done(Value::Number(301.0)));
    for step in [1, 3, 17, 64] {
        let mut task = Task::start(&program, 4096).unwrap();
        let mut budget = 10000;
        let interval = NonZeroU64::new(step).unwrap();
        let mut polls = 0;
        assert_eq!(
            task.resume_interruptible(&mut budget, interval, || {
                polls += 1;
                polls == 3
            }),
            Break(())
        );
        assert_eq!(budget, 10000 - step * 2);
        assert_eq!(
            task.resume_interruptible(&mut budget, interval, || false),
            Continue(expected)
        );
        assert_eq!(budget, left);
        assert_eq!(
            task.resume_interruptible(&mut budget, interval, || panic!()),
            Continue(expected)
        );
        assert_eq!(budget, left);
    }
}

#[test]
fn interruption_is_distinct_from_exhaustion_and_throw() {
    let program = compile_script("throw 'stop'").unwrap();
    let mut task = Task::start(&program, 4096).unwrap();
    let interval = NonZeroU64::MIN;
    assert_eq!(
        task.resume_interruptible(&mut 0, interval, || panic!()),
        Continue(Progress::Paused)
    );
    let mut budget = u64::MAX;
    assert_eq!(
        task.resume_interruptible(&mut budget, interval, || true),
        Break(())
    );
    assert_eq!(budget, u64::MAX);
    assert_eq!(
        task.resume_interruptible(&mut 1, interval, || false),
        Continue(Progress::Paused)
    );
    assert_eq!(
        task.resume_interruptible(&mut budget, interval, || false),
        Continue(Progress::Raised(Value::String(&[115, 116, 111, 112])))
    );
}

#[test]
fn unbounded_loop_can_be_stopped_repeatedly() {
    let program = compile_script("while(true) {}").unwrap();
    let mut task = Task::start(&program, 4096).unwrap();
    let mut budget = 100;
    for remaining in [75, 50, 25] {
        let mut first = true;
        assert_eq!(
            task.resume_interruptible(&mut budget, NonZeroU64::new(25).unwrap(), || {
                !core::mem::take(&mut first)
            }),
            Break(())
        );
        assert_eq!(budget, remaining);
    }
    assert_eq!(task.resume(&mut budget), Progress::Paused);
    assert_eq!(budget, 0);
}

#[test]
fn completed_result_paths_survive_collection_without_observable_reads() {
    let program = compile_script(
        "let x=Object.create({z:1});x.a=[{v:'A'+String.fromCharCode(0,55296)}];Object.defineProperty(x,'g',{get(){x.a=null}});x",
    ).unwrap();
    let mut task = Task::start(&program, 65536).unwrap();
    assert!(task.inspect_result(&[], |_| ()).is_err());
    assert_eq!(task.resume(&mut 10000), Progress::Object);
    task.collect().unwrap();
    assert!(task.inspect_result(&[&[103]], |_| ()).is_err());
    assert_eq!(task.inspect_result(&[&[122]], |_| ()).unwrap(), None);
    assert_eq!(
        task.inspect_result(&[&[97], &[48], &[118]], |value| {
            value == Progress::Done(Value::String(&[65, 0, 55296]))
        })
        .unwrap(),
        Some(true)
    );
    assert_eq!(task.resume(&mut 0), Progress::Object);
}

#[test]
fn snapshot_children_outlive_parents_and_keep_their_payloads() {
    let program = compile_script("({a:{v:'x'+String(42)},b:[42n]})").unwrap();
    let mut task = Task::start(&program, 65536).unwrap();
    assert_eq!(task.resume(&mut 10000), Progress::Object);
    let root = task.into_snapshot().unwrap();
    let a = root.select(&[&[97]]).unwrap().unwrap();
    let b = root.select(&[&[98], &[48]]).unwrap().unwrap();
    drop(root);
    let s = a.select(&[&[118]]).unwrap().unwrap();
    drop(a);
    assert_eq!(s.value(), Progress::Done(Value::String(&[120, 52, 50])));
    assert_eq!(
        b.value(),
        Progress::Done(Value::BigInt {
            negative: false,
            words: &[42]
        })
    );
    assert!(b.select(&[&[48]]).is_err());
}
