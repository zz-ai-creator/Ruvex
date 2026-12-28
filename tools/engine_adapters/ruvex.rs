mod common;
use ruvex_engine::{Progress, Task, Value, compile_script};
fn main() {
    common::serve(execute);
}
fn execute(text: String, expected: f64) {
    let t = std::time::Instant::now();
    let program = compile_script(&text).unwrap();
    let mut task = Task::start(&program, 65536).unwrap();
    let mut started = false;
    common::measure(t, expected, || {
        if started {
            task.restart().unwrap();
        }
        started = true;
        match task.resume(&mut 1_000_000) {
            Progress::Done(Value::Number(x)) => x,
            other => panic!("{other:?}"),
        }
    });
}
