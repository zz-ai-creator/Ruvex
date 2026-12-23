use ruvex_engine::{Progress, Task, Value, compile_script};

pub fn check(src: &str) {
    let p = compile_script(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
    check_program(src, &p);
}

pub fn check_program(src: &str, p: &ruvex_engine::Program) {
    let mut full = Task::start(p, 1 << 18).unwrap();
    let mut fuel = 20_000;
    assert_eq!(
        full.resume(&mut fuel),
        Progress::Done(Value::Number(42.)),
        "{src}"
    );
    let mut task = Task::start(p, 1 << 18).unwrap();
    task.set_collection_interval(core::num::NonZeroU32::new(1));
    for i in 1..=20_000 - fuel {
        let pc = task.position();
        task.collect().unwrap();
        assert_eq!(task.resume(&mut 0), Progress::Paused);
        assert_eq!(pc, task.position());
        let expected = if i == 20_000 - fuel {
            Progress::Done(Value::Number(42.))
        } else {
            Progress::Paused
        };
        assert_eq!(task.resume(&mut 1), expected, "{src}, step {i} pc {pc}");
    }
}
