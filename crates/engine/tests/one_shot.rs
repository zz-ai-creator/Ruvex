use ruvex_engine::{Error, Progress, Task, Value, compile_script, execute};

#[test]
fn pure_windows_match_resumable_execution() {
    for src in [
        "6*7", "-0", "0/0", "1/0", "-1>>>3", "3<5", "null", "true", "2+4*5",
    ] {
        let p = compile_script(src).unwrap();
        let mut fuel = 100;
        let mut task = Task::start(&p, 4096).unwrap();
        let Progress::Done(expected) = task.resume(&mut fuel) else {
            panic!("{src}")
        };
        let cost = 100 - fuel;
        let bytes = usize::from(p.entry().slots) * size_of::<ruvex_heap::PropertyValue>();
        assert!(matches!(
            execute(&p, cost, bytes - 1),
            Err(Error::Storage(_))
        ));
        assert!(execute(&p, cost, bytes).is_ok());
        let v = ruvex_vm::try_execute_scalar(&p, cost, bytes)
            .unwrap_or_else(|| panic!("{src} {:?}", p.words()));
        match (v, expected) {
            (Value::Number(a), Value::Number(b)) => assert_eq!(a.to_bits(), b.to_bits()),
            _ => assert_eq!(v, expected),
        }
        assert_eq!(execute(&p, cost - 1, 4096), Err(Error::Exhausted));
        assert!(matches!(execute(&p, cost, 0), Err(Error::Storage(_))));
    }
}

#[test]
fn effects_and_conversion_use_the_full_task() {
    for src in ["throw 1", "'a'+'b'", "({x:42}).x", "Date.now()", "1n+2"] {
        let p = compile_script(src).unwrap();
        assert!(ruvex_vm::try_execute_scalar(&p, 1000, 4096).is_none());
    }
    let p = compile_script("Date.now()").unwrap();
    assert_eq!(
        ruvex_engine::execute_with_clock(&p, 1000, 4096, Some(|| 42)),
        Ok(Value::Number(42.))
    );
    assert_eq!(
        execute(&compile_script("throw 1").unwrap(), 1000, 4096),
        Err(Error::Uncaught)
    );
}
