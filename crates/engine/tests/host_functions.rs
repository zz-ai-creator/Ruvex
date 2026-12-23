use core::sync::atomic::{AtomicUsize, Ordering};
use ruvex_engine::{
    DataModule, Exception, ExportValue, HostArgument, HostArguments, HostReturn, Progress, Task,
    Value, compile_script,
};

#[test]
fn host_exports_are_task_local_and_never_coerce_arguments() {
    let calls = AtomicUsize::new(0);
    let echo = |args: HostArguments<'_, '_>| {
        assert_eq!(args.len(), 3);
        assert_eq!(args.get(0)?, HostArgument::Opaque);
        assert_eq!(args.get(1)?, HostArgument::Text(&[65, 0, 55296]));
        assert_eq!(args.get(2)?, HostArgument::Number(42.0));
        assert_eq!(args.get(3)?, HostArgument::Undefined);
        calls.fetch_add(1, Ordering::Relaxed);
        Ok(HostReturn::Argument(0))
    };
    let fail = |_: HostArguments<'_, '_>| {
        calls.fetch_add(10, Ordering::Relaxed);
        Err(Exception::RangeError)
    };
    let record = |args: HostArguments<'_, '_>| {
        if args.get(0)? == HostArgument::Boolean(true) {
            calls.fetch_add(100, Ordering::Relaxed);
        }
        Ok(HostReturn::Undefined)
    };
    let table = [DataModule {
        specifier: "example",
        exports: &[
            (
                "echo",
                ExportValue::Function {
                    arity: 3,
                    call: &echo,
                },
            ),
            (
                "fail",
                ExportValue::Function {
                    arity: 0,
                    call: &fail,
                },
            ),
            (
                "record",
                ExportValue::Function {
                    arity: 1,
                    call: &record,
                },
            ),
        ],
    }];
    let script = compile_script(
        r#"
        import('example').then(({echo, fail, record}) => {
            const item = {valueOf(){ throw 1; }};
            const result = echo(item, 'A\0\ud800', 42);
            let denied = false;
            try { new echo(); } catch(e) { denied = e instanceof TypeError; }
            try { fail(); } catch(e) {
                record(e instanceof RangeError && result === item && denied &&
                       echo.name === 'echo' && echo.length === 3);
            }
        });
        42
    "#,
    )
    .unwrap();
    for fuel in [1, 10000] {
        calls.store(0, Ordering::Relaxed);
        let mut task = Task::start(&script, 65536).unwrap();
        task.configure_imports(Some(&table)).unwrap();
        for _ in 0..4096 {
            match task.resume(&mut { fuel }) {
                Progress::Paused => {
                    task.collect().unwrap();
                }
                Progress::Done(Value::Number(42.0)) => break,
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(task.resume(&mut 0), Progress::Done(Value::Number(42.0)));
        assert_eq!(calls.load(Ordering::Relaxed), 111);
        assert!(task.configure_imports(None).is_err());
    }
    let mut other = Task::start(&script, 65536).unwrap();
    other.configure_imports(Some(&[])).unwrap();
    assert_eq!(
        other.resume(&mut 10000),
        Progress::Done(Value::Number(42.0))
    );
    assert_eq!(calls.load(Ordering::Relaxed), 111);
}

#[test]
fn module_indices_preserve_function_identity_and_bound_arguments() {
    let observed = AtomicUsize::new(0);
    let a = |args: HostArguments<'_, '_>| {
        if args.is_empty() {
            Ok(HostReturn::Number(40.0))
        } else {
            Err(Exception::TypeError)
        }
    };
    let b = |args: HostArguments<'_, '_>| Ok(HostReturn::Argument(args.len().saturating_sub(1)));
    let accept = |args: HostArguments<'_, '_>| {
        if args.get(0)? == HostArgument::Number(42.0)
            && args.get(1)? == HostArgument::Boolean(true)
            && args.get(2)? == HostArgument::Undefined
        {
            observed.fetch_add(1, Ordering::Relaxed);
        }
        Ok(HostReturn::Null)
    };
    let modules = [
        DataModule {
            specifier: "first",
            exports: &[
                ("value", ExportValue::Function { arity: 0, call: &a }),
                (
                    "accept",
                    ExportValue::Function {
                        arity: 3,
                        call: &accept,
                    },
                ),
            ],
        },
        DataModule {
            specifier: "second",
            exports: &[("value", ExportValue::Function { arity: 1, call: &b })],
        },
    ];
    let program = compile_script(
        r#"
        Promise.all([import('first'), import('second'), import('first')]).then(([a,b,c])=>{
            const bound = b.value.bind(null, 2);
            a.accept(a.value() + bound(), a.value === c.value && a.value !== b.value, b.value());
        });
        42
    "#,
    )
    .unwrap();
    let mut task = Task::start(&program, 65536).unwrap();
    task.configure_imports(Some(&modules)).unwrap();
    assert_eq!(task.resume(&mut 50000), Progress::Done(Value::Number(42.0)));
    assert_eq!(observed.load(Ordering::Relaxed), 1);
}

#[test]
fn asynchronous_exports_settle_once_on_the_owning_task() {
    use ruvex_engine::{HostRequest, HostValue};
    use std::sync::Mutex;
    let requests = Mutex::new(Vec::new());
    let results = Mutex::new(Vec::new());
    let start = |ticket: HostRequest, args: HostArguments<'_, '_>| {
        assert_eq!(args.len(), 1);
        requests.lock().unwrap().push(ticket);
        Ok(())
    };
    let record = |args: HostArguments<'_, '_>| {
        let HostArgument::Number(n) = args.get(0)? else {
            panic!("expected number")
        };
        results.lock().unwrap().push(n);
        Ok(HostReturn::Undefined)
    };
    let modules = [DataModule {
        specifier: "service",
        exports: &[
            (
                "start",
                ExportValue::AsyncFunction {
                    arity: 1,
                    call: &start,
                },
            ),
            (
                "record",
                ExportValue::Function {
                    arity: 1,
                    call: &record,
                },
            ),
        ],
    }];
    let program = compile_script(
        r#"
        import('service').then(({start,record}) => {
            const first = start(1);
            if (!(first instanceof Promise) || start.length !== 1) throw 1;
            first.then(record);
            start(2).catch(record);
        });
        42
    "#,
    )
    .unwrap();
    let mut tasks = [
        Task::start(&program, 65536).unwrap(),
        Task::start(&program, 65536).unwrap(),
    ];
    for task in &mut tasks {
        task.configure_imports(Some(&modules)).unwrap();
        for _ in 0..4096 {
            assert_eq!(task.resume(&mut 1), Progress::Paused);
            task.collect().unwrap();
            if task.waiting_for_host() {
                break;
            }
        }
        assert!(task.waiting_for_host());
        let mut fuel = 999;
        assert_eq!(
            task.resume_interruptible(&mut fuel, core::num::NonZeroU64::MIN, || panic!(
                "polled while parked"
            )),
            core::ops::ControlFlow::Continue(Progress::Paused)
        );
        assert_eq!(fuel, 999);
    }
    let tickets = requests.lock().unwrap().clone();
    assert_eq!(tickets.len(), 4);
    let task = &mut tasks[0];
    assert!(
        !task
            .complete_host_call(tickets[2], Ok(HostValue::Null))
            .unwrap()
    );
    assert!(task.waiting_for_host());
    assert!(
        task.complete_host_call(tickets[1], Err(HostValue::Number(2.)))
            .unwrap()
    );
    assert!(
        !task
            .complete_host_call(tickets[1], Ok(HostValue::Null))
            .unwrap()
    );
    assert!(results.lock().unwrap().is_empty());
    task.collect().unwrap();
    assert_eq!(task.resume(&mut 10000), Progress::Paused);
    assert!(task.waiting_for_host());
    assert_eq!(*results.lock().unwrap(), [2.]);
    assert!(
        task.complete_host_call(tickets[0], Ok(HostValue::Number(1.)))
            .unwrap()
    );
    task.collect().unwrap();
    assert_eq!(task.resume(&mut 10000), Progress::Done(Value::Number(42.)));
    assert_eq!(*results.lock().unwrap(), [2., 1.]);
    assert!(
        !task
            .complete_host_call(tickets[0], Ok(HostValue::Null))
            .unwrap()
    );
    assert!(tasks[1].waiting_for_host());
}

#[test]
fn asynchronous_text_preserves_code_units_and_allows_retry_after_limit() {
    use ruvex_engine::{HostRequest, HostValue};
    use std::sync::Mutex;
    let pending = Mutex::new(Vec::new());
    let start = |ticket: HostRequest, _: HostArguments<'_, '_>| {
        pending.lock().unwrap().push(ticket);
        Ok(())
    };
    let observed = AtomicUsize::new(0);
    let check = |args: HostArguments<'_, '_>| {
        assert_eq!(args.get(0)?, HostArgument::Text(&[0, 0xd800, 65]));
        assert_eq!(args.get(1)?, HostArgument::Text(&[0xdc00; 30]));
        assert_eq!(args.get(2)?, HostArgument::Text(&[]));
        observed.fetch_add(1, Ordering::Relaxed);
        Ok(HostReturn::Undefined)
    };
    let modules = [DataModule {
        specifier: "text",
        exports: &[
            (
                "start",
                ExportValue::AsyncFunction {
                    arity: 0,
                    call: &start,
                },
            ),
            (
                "check",
                ExportValue::Function {
                    arity: 3,
                    call: &check,
                },
            ),
        ],
    }];
    let program = compile_script(
        r#"
        import('text').then(async ({start, check}) => {
            const first = start(), second = start(), third = start();
            const a = await first;
            try { await second; } catch (b) { check(a, b, await third); }
        });
        42
    "#,
    )
    .unwrap();
    let mut task = Task::with_limits(&program, 65536, 512 << 10).unwrap();
    task.configure_imports(Some(&modules)).unwrap();
    assert_eq!(task.resume(&mut 10000), Progress::Paused);
    assert!(task.waiting_for_host());
    let tickets = pending.lock().unwrap().clone();
    assert_eq!(tickets.len(), 3);
    let large = vec![65; 300_000];
    assert_eq!(
        task.complete_host_call(tickets[0], Ok(HostValue::Text(&large))),
        Err(ruvex_heap::StorageError::Limit)
    );
    assert!(task.waiting_for_host());
    task.collect().unwrap();
    let mut units = [0, 0xd800, 65];
    assert!(
        task.complete_host_call(tickets[0], Ok(HostValue::Text(&units)))
            .unwrap()
    );
    units.fill(0);
    assert!(
        !task
            .complete_host_call(tickets[0], Err(HostValue::Text(&large)))
            .unwrap()
    );
    assert!(
        task.complete_host_call(tickets[1], Err(HostValue::Text(&[0xdc00; 30])))
            .unwrap()
    );
    assert!(
        task.complete_host_call(tickets[2], Ok(HostValue::Text(&[])))
            .unwrap()
    );
    task.collect().unwrap();
    assert_eq!(task.resume(&mut 10000), Progress::Done(Value::Number(42.)));
    assert_eq!(observed.load(Ordering::Relaxed), 1);
}

#[test]
fn failed_async_dispatch_does_not_park_the_task() {
    let hits = AtomicUsize::new(0);
    let start = |_: ruvex_engine::HostRequest, _: HostArguments<'_, '_>| {
        hits.fetch_add(1, Ordering::Relaxed);
        Err(Exception::RangeError)
    };
    let modules = [DataModule {
        specifier: "service",
        exports: &[(
            "start",
            ExportValue::AsyncFunction {
                arity: 0,
                call: &start,
            },
        )],
    }];
    let program = compile_script("import('service').then(({start})=>{try{start()}catch(e){if(e instanceof RangeError)start()}});42").unwrap();
    let mut task = Task::start(&program, 65536).unwrap();
    task.configure_imports(Some(&modules)).unwrap();
    assert_eq!(task.resume(&mut 10000), Progress::Done(Value::Number(42.)));
    assert_eq!(hits.load(Ordering::Relaxed), 2);
    assert!(!task.waiting_for_host());
}
