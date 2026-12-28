use ruvex_engine::{Progress, Task, Value, compile_script};
fn main() {
    let mut args = std::env::args().skip(1);
    let source = std::fs::read_to_string(args.next().unwrap()).unwrap();
    let expected: f64 = args.next().unwrap().parse().unwrap();
    let code = compile_script(&source).unwrap();
    let mut task = Task::start(&code, 65536).unwrap();
    assert_eq!(
        task.resume(&mut 1_000_000),
        Progress::Done(Value::Number(expected))
    );
    println!("{:?}", task.scalar_call_counts());
}
