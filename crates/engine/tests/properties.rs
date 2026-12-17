use ruvex_engine::{
    Error, Exception, Feature, Progress, Task, Value, compile_script, evaluate_script,
};

fn run(s: &str) -> Result<Value, Error> {
    evaluate_script(s, 1024, 8192)
}

#[test]
fn property_reads_keep_the_receiver_and_evaluate_the_key_once() {
    for (source, expected) in [
        ("let s='21'; s[s=1]*42", 42.),
        ("let i=0; let s='123'; s[i=i+1]*10+i", 21.),
        ("let s='xyz'; s['len'+'gth']", 3.),
        ("let s='xyz'; s[0].length+s.length", 4.),
        ("let s='x'; s\n.length", 1.),
        ("true ? 'ab'.length : null[0]", 2.),
        ("'1'['0']*42", 42.),
    ] {
        assert_eq!(run(source), Ok(Value::Number(expected)), "{source}");
    }
    for (source, e) in [
        ("null.length", Exception::TypeError),
        ("missing[1n/0n]", Exception::ReferenceError),
        ("null[1n/0n]", Exception::RangeError),
        ("undefined[missing]", Exception::ReferenceError),
        ("'a'[2].length", Exception::TypeError),
    ] {
        assert_eq!(run(source), Err(Error::Thrown(e)), "{source}")
    }
    assert_eq!(
        run("'a'.toString"),
        Err(Error::Unsupported(Feature::ObjectTransfer))
    );
    assert_eq!(run("false ? 'a'.toString : 7"), Ok(Value::Number(7.0)));
    assert_eq!(run("'a'.toString()"), Ok(Value::String(vec![97])));
    assert_eq!(
        run("42..toString"),
        Err(Error::Unsupported(Feature::ObjectTransfer))
    );
    assert_eq!(run("42..toString()"), Ok(Value::String(vec![52, 50])));
    assert_eq!(
        run("42n.toString"),
        Err(Error::Unsupported(Feature::ObjectTransfer))
    );
    assert_eq!(run("42n.toString()"), Ok(Value::String(vec![52, 50])));
}

#[test]
fn indexed_units_are_owned_roots_after_the_receiver_dies() {
    let source = r"let s='A'+'\u{1F642}'; let u=s[1]; s='q'; u+s[0]";
    let p = compile_script(source).unwrap();
    let mut task = Task::start(&p, 8192).unwrap();
    for _ in 1..p.words().len() {
        assert_eq!(task.resume(&mut 1), Progress::Paused);
        task.collect().unwrap();
    }
    let result = Progress::Done(Value::String(&[0xd83d, 0x71]));
    assert_eq!(task.resume(&mut 1), result);
    assert_eq!(task.collect().unwrap().live_entries, 1);
    assert_eq!(task.resume(&mut 0), result);
}

#[test]
fn avoid_allocating_for_lengths_and_absent_units() {
    for s in [
        "'x'.length",
        "'x'[42]",
        "'x'['-0']",
        "'x'[9007199254740992n]",
        "'x'[0.1]",
        "(-42).length",
    ] {
        let p = compile_script(s).unwrap();
        let mut task = Task::with_limits(&p, 4096, 0).unwrap();
        let expected = if s == "'x'.length" {
            Value::Number(1.0)
        } else {
            Value::Undefined
        };
        assert_eq!(task.resume(&mut 100), Progress::Done(expected), "{s}");
        assert_eq!(task.dynamic_text_bytes(), 0);
    }
    let p = compile_script("'x'[0]").unwrap();
    let mut task = Task::with_limits(&p, 4096, 0).unwrap();
    let mut fuel = 100;
    let failed = Progress::Failed(ruvex_heap::StorageError::Limit);
    assert_eq!(task.resume(&mut fuel), failed);
    let left = fuel;
    assert_eq!(task.resume(&mut fuel), failed);
    assert_eq!(fuel, left);
}
