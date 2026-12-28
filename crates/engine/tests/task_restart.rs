use ruvex_engine::{Progress, Task, Value, compile_script};

#[test]
fn restart_preserves_realm_and_separates_captured_cells() {
    let program = compile_script(
        "let x=0; if(!Array.prototype.capture){x=40;Array.prototype.capture=()=>x;}else{x=2;} Array.prototype.capture()+x"
    ).unwrap();
    let mut task = Task::start(&program, 65536).unwrap();
    assert!(task.restart().is_err());
    for expected in [80., 42., 42.] {
        let mut fuel = 1;
        assert_eq!(task.resume(&mut fuel), Progress::Paused);
        assert!(task.restart().is_err());
        task.collect().unwrap();
        assert_eq!(
            task.resume(&mut 10000),
            Progress::Done(Value::Number(expected))
        );
        task.restart().unwrap();
        assert_eq!(task.position(), 0);
        assert!(task.configure_imports(None).is_err());
    }
}

#[test]
fn terminal_collection_or_exception_disables_restart() {
    let p = compile_script("'abc'+'def'").unwrap();
    let mut t = Task::start(&p, 65536).unwrap();
    assert!(matches!(t.resume(&mut 100), Progress::Done(_)));
    t.collect().unwrap();
    assert!(t.restart().is_err());
    assert!(matches!(t.resume(&mut 0), Progress::Done(Value::String(s)) if s.len()==6));
    let p = compile_script("throw 1").unwrap();
    let mut t = Task::start(&p, 65536).unwrap();
    assert!(matches!(t.resume(&mut 100), Progress::Raised(_)));
    assert!(t.restart().is_err());
}

#[test]
fn repeated_calls_keep_quotas_and_release_temporaries() {
    let p = compile_script("(function(){return 'x'.repeat(42).length})()").unwrap();
    let mut t = Task::with_limits(&p, 65536, 65536).unwrap();
    t.restrict_dynamic_code(1024);
    t.set_integer_work(1234);
    for _ in 0..1024 {
        assert_eq!(t.resume(&mut 1000), Progress::Done(Value::Number(42.)));
        t.restart().unwrap();
        assert_eq!(t.remaining_dynamic_code(), 1024);
        assert_eq!(t.remaining_integer_work(), 1234);
    }
    assert!(t.heap_stats().collections > 0);
}

#[test]
fn prototype_changes_persist_only_in_the_restarted_task() {
    let program = compile_script("Array.prototype.n=(Array.prototype.n||0)+1").unwrap();
    let mut task = Task::start(&program, 1 << 18).unwrap();
    let mut fuel = 20_000;
    assert_eq!(task.resume(&mut fuel), Progress::Done(Value::Number(1.0)));
    task.restart().unwrap();
    assert_eq!(task.resume(&mut fuel), Progress::Done(Value::Number(2.0)));
    let mut independent = Task::start(&program, 1 << 18).unwrap();
    assert_eq!(
        independent.resume(&mut fuel),
        Progress::Done(Value::Number(1.0))
    );
}

#[test]
fn private_record_collection_matches_materialization() {
    let program = compile_script(
        "(function(){let n=0;for(let i=0;i<256;i++){let o={x:i,y:1};n+=o.x+o.y;}return n})()",
    )
    .unwrap();
    let mut task = Task::with_limits(&program, 65536, 1 << 20).unwrap();
    task.set_collection_interval(core::num::NonZeroU32::new(16));
    for _ in 0..3 {
        assert_eq!(
            task.resume(&mut 100000),
            Progress::Done(Value::Number(32896.))
        );
        task.restart().unwrap();
    }
    let expected = if cfg!(feature = "disable-record-replacement") {
        3 * (256 / 16)
    } else {
        0
    };
    assert_eq!(task.heap_stats().collections, expected);
}

// Publish each record through an array so field updates alone cannot eliminate it.
#[test]
fn recycled_object_storage_preserves_results_and_logical_heap_charges() {
    let program = compile_script(
        "(function(){let a=[],n=0;for(let i=0;i<256;i++){let o={x:i,y:0};a[0]=o;o.y=1;n+=o.x+a[0].y;}return n})()",
    )
    .unwrap();
    let mut baseline = None;
    for slots in [0, 32] {
        let mut task = Task::with_limits(&program, 65536, 1 << 20).unwrap();
        assert_eq!(task.recycled_object_bytes(), 0);
        task.set_object_reuse(slots).unwrap();
        task.set_collection_interval(core::num::NonZeroU32::new(16));
        let mut fuel = 100000;
        for _ in 0..3 {
            assert_eq!(
                task.resume(&mut fuel),
                Progress::Done(Value::Number(32896.))
            );
            task.restart().unwrap();
        }
        let state = (task.heap_stats(), fuel);
        assert!(state.0.collections > 0);
        assert_eq!(*baseline.get_or_insert(state), state);
        assert_eq!(task.recycled_object_bytes() > 0, slots > 0);
        task.set_object_reuse(0).unwrap();
        assert_eq!(task.recycled_object_bytes(), 0);
    }
}
