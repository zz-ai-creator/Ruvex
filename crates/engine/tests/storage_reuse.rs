use ruvex_engine::{Progress, ReusePolicy, Task, Value, compile_script};
#[test]
fn storage_preserves_steps_results_and_restarts() {
    for src in [
        "(function(){let s='abcdefghijk';for(let i=0;i<6;i++){let t=s+i;if(t.length!==12)throw 1}return 42})()",
        "(function(){let a=[];for(let i=0;i<32;i++)a.push({x:i});return a[20].x+a[22].x})()",
        "(function(){function* g(x){yield ()=>x}try{throw g(42).next().value}catch(f){return f()}})()",
    ] {
        let p = compile_script(src).unwrap();
        let mut reference = Task::start(&p, 65536).unwrap();
        let mut pooled = Task::start(&p, 65536).unwrap();
        pooled
            .set_reuse(ReusePolicy {
                budget: 65536,
                text: true,
                dense: true,
                object_slots: 16,
                profile: true,
            })
            .unwrap();
        pooled.set_vm_reuse(16384).unwrap();
        for round in 0..2 {
            if round > 0 {
                reference.restart().unwrap();
                pooled.restart().unwrap();
            }
            for i in 0..20000 {
                assert_eq!(reference.collect().unwrap(), pooled.collect().unwrap());
                if i % 13 == 0 {
                    pooled.release_idle();
                }
                let a = reference.resume(&mut 1);
                let b = pooled.resume(&mut 1);
                assert_eq!(a, b);
                if a == Progress::Done(Value::Number(42.)) {
                    break;
                }
                assert_eq!(a, Progress::Paused);
                assert!(i < 19999);
            }
        }
        assert!(pooled.reuse_stats().peak <= 65536);
        pooled.trim_reuse();
        assert_eq!(pooled.reuse_stats().peak, 0);
    }
}

#[test]
fn adaptive_collection_preserves_results_and_can_be_disabled() {
    let p = compile_script(
        "(function(){let a=[];for(let i=0;i<64;i++)a.push({n:i});return a[42].n})()",
    )
    .unwrap();
    let mut task = Task::start(&p, 65536).unwrap();
    task.set_reuse(ReusePolicy {
        budget: 65536,
        text: true,
        dense: true,
        object_slots: 16,
        profile: true,
    })
    .unwrap();
    task.adaptive_growth(true);
    for i in 0..100 {
        if i == 50 {
            assert!(task.heap_stats().collections > 0);
            task.adaptive_growth(false);
        }
        assert_eq!(task.resume(&mut 100000), Progress::Done(Value::Number(42.)));
        task.restart().unwrap();
    }
    assert!(task.reuse_stats().peak <= 65536);
}
