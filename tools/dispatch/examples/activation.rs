//! Diagnostic cuts around one closure and two calls in an unbranched Script.
//! Each interval includes one resume. Whole-Script timings use a separate run.
use ruvex_bytecode::{Op, Program};
use ruvex_engine::{Progress, Task, Value, compile_script};
use std::time::Instant;

const FRAME: usize = 1 << 20;
fn finish(t: &mut Task<'_>) {
    assert_eq!(t.resume(&mut 1000), Progress::Done(Value::Number(42.)));
}

fn segment(t: &mut Task<'_>, fuel: usize, end: usize) -> u128 {
    let mut left = fuel as u64;
    let start = Instant::now();
    let result = t.resume(&mut left);
    let ns = start.elapsed().as_nanos();
    assert_eq!(result, Progress::Paused);
    assert_eq!(left, 0);
    assert_eq!((t.position(), t.call_depth()), (end, 0));
    ns
}

fn measure(p: &Program) -> Option<[u128; 7]> {
    assert_eq!(p.functions().len(), 2);
    let body = p.functions()[1].start as usize;
    let entry: Vec<_> = (0..body).map(|i| p.at(i).unwrap().op).collect();
    if !entry
        .iter()
        .any(|op| matches!(op, Op::NamedClosure | Op::Closure))
    {
        assert!(!entry.contains(&Op::Call));
        finish(&mut Task::start(p, FRAME).unwrap());
        return None;
    }
    let create = entry
        .iter()
        .position(|op| matches!(op, Op::Closure | Op::NamedClosure))
        .unwrap();
    let calls: Vec<_> = (0..body).filter(|i| entry[*i] == Op::Call).collect();
    let &[a, b] = calls.as_slice() else {
        panic!("expected two direct calls")
    };
    let len = (body..p.words().len())
        .position(|i| p.at(i).unwrap().op == Op::Return)
        .unwrap()
        + 1;
    assert!(create < a && a < b);
    let start = Instant::now();
    let mut task = Task::start(p, FRAME).unwrap();
    let setup = start.elapsed().as_nanos();
    let before = segment(&mut task, create, create);
    let creation = segment(&mut task, 1, create + 1);
    let inputs = segment(&mut task, a - create - 1, a);
    let first = segment(&mut task, len + 1, a + 1);
    let next = segment(&mut task, b - a - 1, b);
    let second = segment(&mut task, len + 1, b + 1);
    finish(&mut task);
    Some([setup, before, creation, inputs, first, next, second])
}

fn main() {
    let mut args = std::env::args().skip(1);
    let primer = compile_script(&args.next().expect("priming Script")).unwrap();
    let program = compile_script(&args.next().expect("call Script")).unwrap();
    assert!(args.next().is_none());
    finish(&mut Task::start(&primer, FRAME).unwrap());
    let cold = measure(&program);
    let warm = measure(&program);
    match (cold, warm) {
        (Some(cold), Some(warm)) => println!("[{cold:?},{warm:?}]"),
        (None, None) => println!("null"),
        _ => unreachable!(),
    }
}

#[test]
fn cuts_return_to_the_verified_caller() {
    for source in [
        "function f(x){return x} f(41);f(42)",
        "const f=x=>x+1; f(40);f(41)",
        "function f(x){return x+1} f(40);f(41)",
    ] {
        let measured = measure(&compile_script(source).unwrap());
        assert_eq!(measured.is_some(), source.starts_with("const"));
    }
    for source in [
        "function f(x){return x} let g=f;g(41);g(42)",
        "const f=x=>x+1; let g=f;g(40);g(41)",
        "function f(x){return x+1} let g=f;g(40);g(41)",
    ] {
        assert!(measure(&compile_script(source).unwrap()).is_some());
    }
}
