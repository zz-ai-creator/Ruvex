use ruvex_engine::{MemoryNamespace, MemoryOperation::*, Progress, Task, Value, compile_scripts};

const MEMORY: MemoryNamespace<'static> = MemoryNamespace {
    name: "memory",
    exports: &[
        ("release", DetachArrayBuffer),
        ("collect", Collect),
        ("external", Unavailable),
    ],
};

#[test]
fn opt_in() {
    let program = compile_scripts(&[
        "let b=new ArrayBuffer(7);memory.release(b);memory.collect();b.detached&&42",
    ])
    .unwrap();
    let mut t = Task::with_memory(&program, 1 << 18, 1 << 20, &MEMORY).unwrap();
    assert_eq!(t.resume(&mut 1000), Progress::Done(Value::Number(42.)));
    assert_eq!(t.heap_stats().collections, 1);
}

fn stepped(src: &str, expected: Progress<'_>) {
    let p = compile_scripts(&[src]).unwrap_or_else(|e| panic!("{src} {e:?}"));
    let task = || Task::with_memory(&p, 1 << 18, 1 << 20, &MEMORY).unwrap();
    let mut direct = task();
    let mut fuel = 20000;
    assert_eq!(direct.resume(&mut fuel), expected, "{src}");
    let mut paused = task();
    let cost = 20000 - fuel;
    for step in 1..=cost {
        let pc = paused.position();
        paused.collect().unwrap();
        assert_eq!(paused.resume(&mut 0), Progress::Paused);
        assert_eq!(paused.position(), pc);
        let mut tick = 1;
        assert_eq!(
            paused.resume(&mut tick),
            if step == cost {
                expected
            } else {
                Progress::Paused
            },
            "{src} step {step} at {pc}"
        );
        assert_eq!(tick, 0);
    }
    paused.collect().unwrap();
    assert_eq!(paused.resume(&mut 0), expected);
}

#[test]
fn aliases_keys_and_reentry() {
    for src in [
        "let b=new ArrayBuffer(7),v=new Uint8Array(b);b.x=42;memory.release(b);memory.release(b);v.length===0&&v.buffer===b&&b.x",
        "let n=0,b=new ArrayBuffer(9);try{memory.release(b,1)}catch(e){n+=b.byteLength}try{memory.release({})}catch(e){n+=33}n",
        "let b=new ArrayBuffer(1);memory.release.call(null,b);b.detached&&42",
        "let b=new ArrayBuffer(1);memory.release.apply(null,[b]);b.detached&&42",
        "let b=new ArrayBuffer(1);let f=memory.release.bind(null,b);memory.collect();f();b.detached&&42",
        "let n=0;try{new memory.collect()}catch(e){n=42}n",
        "let a=new Uint8Array(2);let b=a.buffer;let n=0;a.set({length:2,get 0(){memory.release(b);memory.collect();n+=40;return 7},get 1(){memory.collect();n+=2;return 9}});b.detached&&n",
        "let a=new Uint8Array(2);a.set([{valueOf(){memory.collect();return 42}}]);a[0]",
        "let o={x:42};Object.defineProperty(o,'y',{get:memory.collect});o.y===undefined&&o.x",
        "let memory={x:42};memory.x",
        "let a=[2,20,20];a.reduce((x,y)=>{memory.collect();return {n:x.n+y}},{n:0}).n",
        "let a=new Uint8Array(4);a[3]=42;Array.prototype.reduceRight.call(a,(x,y)=>{memory.release(a.buffer);memory.collect();return x+y},0)",
        "let x=memory.collect;memory=0;x();memory===0&&42",
        "function f(){'use strict';return memory.collect()}let a={x:42};f();a.x",
        "let b=new ArrayBuffer(1);let v=new DataView(b);let n=0;memory.release(b);try{v.byteOffset}catch(e){if(e instanceof TypeError)n+=2}try{v.byteLength}catch(e){if(e instanceof TypeError)n+=40}n",
        "let b=new ArrayBuffer(3);let a=new Uint8Array(b);a[0]=42;let other=b.transfer();memory.release(b);new Uint8Array(other)[0]",
        "memory.collect.length===0&&memory.release.length===1&&42",
    ] {
        stepped(src, Progress::Done(Value::Number(42.)));
    }
}

#[test]
fn permissions_are_task_local() {
    let p = compile_scripts(&["typeof memory==='object'?42:0"]).unwrap();
    let mut normal = Task::start(&p, 1 << 18).unwrap();
    let mut denied = Task::start(&p, 1 << 18).unwrap();
    denied.reserve_script_globals(&["memory"]);
    let absent = Progress::Unsupported(ruvex_engine::Feature::HostBinding);
    assert_eq!(denied.resume(&mut 100), absent);
    let mut granted = Task::with_memory(&p, 1 << 18, 1 << 20, &MEMORY).unwrap();
    assert_eq!(granted.resume(&mut 100), Progress::Done(Value::Number(42.)));
    assert_eq!(normal.resume(&mut 100), Progress::Done(Value::Number(0.)));
    stepped("try{memory.external}catch(e){}42", absent);
}

#[test]
fn incomplete_publication_is_a_terminal_storage_failure() {
    let p = compile_scripts(&["try{memory.collect()}catch(e){}42"]).unwrap();
    let mut failures = 0;
    for limit in [
        64,
        128,
        256,
        512,
        1024,
        2048,
        4096,
        8192,
        16384,
        65536,
        1 << 20,
    ] {
        let mut t = Task::with_memory(&p, 1 << 18, limit, &MEMORY).unwrap();
        let exhausted = Progress::Failed(ruvex_heap::StorageError::Limit);
        let outcome = t.resume(&mut 1000);
        if outcome == exhausted {
            failures += 1;
            assert_eq!(t.resume(&mut 1000), exhausted);
            assert!(t.heap_stats().peak_bytes <= limit);
            continue;
        }
        assert_eq!(outcome, Progress::Done(Value::Number(42.)));
        assert!(t.heap_stats().peak_bytes <= limit);
        assert!(failures > 0);
        return;
    }
    panic!("missing successful namespace creation")
}

#[test]
fn validate_before_publication() {
    let p = compile_scripts(&["42"]).unwrap();
    for (name, exports) in [
        ("a", &[("x", Collect), ("x", DetachArrayBuffer)][..]),
        ("9bad", MEMORY.exports),
        ("a", &[("", Collect)]),
        ("", &[]),
        ("a", &[("x", Collect); 65]),
    ] {
        assert!(
            Task::with_memory(&p, 1 << 18, 1 << 20, &MemoryNamespace { name, exports }).is_err()
        );
    }
    let mut plain = Task::start(&p, 1 << 18).unwrap();
    let mut opted = Task::with_memory(&p, 1 << 18, 8 << 20, &MEMORY).unwrap();
    assert_eq!(plain.resume(&mut 100), opted.resume(&mut 100));
    assert_eq!(plain.heap_stats().peak_bytes, opted.heap_stats().peak_bytes);
}
