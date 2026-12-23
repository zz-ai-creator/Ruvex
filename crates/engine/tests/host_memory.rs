use ruvex_engine::{MemoryNamespace, MemoryOperation::*, Progress, Task, Value, compile_scripts};

const MEMORY: MemoryNamespace<'static> = MemoryNamespace {
    name: "memory",
    exports: &[
        ("release", DetachArrayBuffer),
        ("script", RunScript),
        ("global", GlobalObject),
        ("realm", CreateRealm),
        ("collect", Collect),
        ("external", Unavailable),
    ],
};

#[test]
fn weak_targets_and_cleanup_jobs() {
    for src in [
        "let x=new WeakRef({n:42});memory.collect();x.deref().n",
        "let x=new WeakRef(Symbol('a'));memory.collect();typeof x.deref()==='symbol'&&42",
        "try{new WeakRef(Symbol.for('a'))}catch(e){e instanceof TypeError&&42}",
        "let r=new FinalizationRegistry(()=>{});let k={};r.register({},1,k);r.register({},2,k);r.unregister(k)&&!r.unregister(k)&&42",
        "let r=new FinalizationRegistry(()=>{});let k={};try{r.register(k,k)}catch(e){e instanceof TypeError&&42}",
        "let r=new FinalizationRegistry(()=>{});let t=Symbol();r.register({},0,t);r.unregister(t)&&42",
    ] {
        stepped(src, Progress::Done(Value::Number(42.)));
    }
}

#[test]
fn child_namespaces_cannot_gain_ungranted_operations() {
    let spec = MemoryNamespace {
        name: "host",
        exports: &[("realm", CreateRealm), ("global", GlobalObject)],
    };
    let p=compile_scripts(&["let child=host.realm();child.global.host===child && !('release' in child) && !('script' in child) && 42"]).unwrap();
    let mut task = Task::with_memory(&p, 1 << 18, 1 << 20, &spec).unwrap();
    assert_eq!(task.resume(&mut 10000), Progress::Done(Value::Number(42.)));
}

#[test]
fn distinct_realm_globals() {
    for src in [
        "memory.global===globalThis&&42",
        "let r=memory.realm();r.global.memory===r&&r.script('memory')===r&&42",
        "let r=memory.realm(), b=new r.global.ArrayBuffer(8);r.global.memory.release(b);b.detached&&42",
        "let g=memory.realm().global;let C=g.eval('(class {})');try{C()}catch(e){e instanceof g.TypeError&&42}",
        "let g=memory.realm().global;Error.isError(new g.AggregateError([]))&&42",
        "let g=memory.realm().global;Error.isError(new g.SuppressedError())&&42",
        "let r=memory.realm();r.script('let a=40;var x=2');typeof a==='undefined'&&typeof x==='undefined'&&r.script('a+x')",
        "let r=memory.realm();r.global.eval('var a=42');typeof a==='undefined'&&r.global.a",
        "let g=memory.realm().global;g.x=41;let f=new g.Function('x++;return this');f()===g&&typeof x==='undefined'&&g.x",
        "let g=memory.realm().global;let f=new g.Function('return this');f.call(1) instanceof g.Number&&42",
        "let g=memory.realm().global;let f=new g.Function('null.x');try{f()}catch(e){e instanceof g.TypeError&&!(e instanceof TypeError)&&42}",
        "let g=memory.realm().global;let f=new g.Function('cb','return cb()');f(function(){return this})===globalThis&&42",
        "let g=memory.realm().global;try{''+{valueOf:g.String.prototype.valueOf}}catch(e){e instanceof g.TypeError&&42}",
        "let g=memory.realm().global;let f=new g.Function();f.prototype=null;Object.getPrototypeOf(Reflect.construct(Uint8Array,[2],f))===g.Uint8Array.prototype&&42",
        "let g=memory.realm().global;let f=new g.Function();f.prototype=null;Object.getPrototypeOf(Reflect.construct(Map,[],f))===g.Map.prototype&&42",
        "let g=memory.realm().global;let f=new g.Function();f.prototype=null;let a=Reflect.construct(Array,[],f);Object.getPrototypeOf(a)===g.Array.prototype&&42",
        "let g=memory.realm().global;let f=new g.Function();f.prototype=0;let d=Reflect.construct(Date,[0],f);Object.getPrototypeOf(d)===g.Date.prototype&&42",
        "let g=memory.realm().global;g!==this&&g.globalThis===g&&g.Array!==Array&&42",
        "let g=memory.realm().global;g.Symbol!==Symbol&&g.Symbol.iterator===Symbol.iterator&&42",
        "let g=memory.realm().global;g.Symbol.for('x')===Symbol.for('x')&&42",
        "let g=memory.realm().global;let a=new g.Array();Object.getPrototypeOf(a)===g.Array.prototype&&42",
        "let g=memory.realm().global;let f=new g.Function();Object.getPrototypeOf(f)===g.Function.prototype&&42",
        "let g=memory.realm().global;g.Array=1;typeof Array==='function'&&g.Array===1&&42",
    ] {
        stepped(src, Progress::Done(Value::Number(42.)));
    }
}
#[test]
fn scripts_share_globals_but_not_caller_locals() {
    for src in [
        "memory.script('40 + 2')",
        "let a=1;try{memory.script('var x;var a')}catch(e){e instanceof SyntaxError&&typeof x==='undefined'&&42}",
        "Object.defineProperty(this,'locked',{value:1});try{memory.script('var x;let locked')}catch(e){e instanceof SyntaxError&&typeof x==='undefined'&&42}",
        "Object.defineProperty(this,'q',{value:0,configurable:true});memory.script('function q(){return 42}');!Object.getOwnPropertyDescriptor(this,'q').configurable&&q()",
        "memory.script('let a=40; const b=2;');a+b",
        "memory.script('var a=42');delete globalThis.a===false&&a",
        "function f(){let hidden=1;return memory.script('typeof hidden')} f()==='undefined'&&42",
        "try{memory.script('return 5')}catch(e){e instanceof SyntaxError&&42}",
        "memory.script('function answer(){return 42}');answer()",
        "memory.script('this')===globalThis&&42",
    ] {
        stepped(src, Progress::Done(Value::Number(42.)));
    }
}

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
        "let b=new SharedArrayBuffer(2);let n=0;try{memory.release(b)}catch(e){if(e instanceof TypeError)n=40}n+b.byteLength",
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

#[test]
fn cleanup_delivers_held_values_once_and_respects_cancellation() {
    let ns = MemoryNamespace {
        name: "memory",
        exports: &[("emit", EmitText), ("collect", Collect)],
    };
    for single in [false, true] {
        let p = compile_scripts(&[r#"
            let r=new FinalizationRegistry(v=>memory.emit(v.text));
            let token={};
            Promise.resolve("a").then(memory.emit);
            function add(){r.register({}, {text:"x"},token);r.register({}, {text:"b"});}
            add();
            memory.collect();
            Promise.resolve("c").then(memory.emit);
            r.unregister(token);
            memory.collect();
            memory.emit("s");
            42
        "#])
        .unwrap();
        let output = std::sync::Mutex::new(Vec::new());
        let sink = |s: &[u16]| output.lock().unwrap().extend_from_slice(s);
        let mut t = Task::with_memory(&p, 1 << 18, 1 << 20, &ns).unwrap();
        t.set_text_sink(&sink);
        for _ in 0..2000 {
            if single {
                t.collect().unwrap();
            }
            let mut budget = if single { 1 } else { 20000 };
            let result = t.resume(&mut budget);
            if result == Progress::Paused {
                continue;
            }
            assert_eq!(result, Progress::Done(Value::Number(42.)));
            break;
        }
        assert_eq!(String::from_utf16(&output.lock().unwrap()).unwrap(), "sabc");
    }
}

#[test]
fn checkpoint_preserves_completion_and_roots_between_steps() {
    let ns = MemoryNamespace {
        name: "memory",
        exports: &[("emit", EmitText)],
    };
    let program=compile_scripts(&[
        "let p=Promise.resolve('a');p.then(x=>{memory.emit(x);return {then(f){f('c')}}}).then(memory.emit);p.then(()=>memory.emit('b'));'o'+'k'"
    ]).unwrap();
    let output = std::sync::Mutex::new(Vec::new());
    let sink = |line: &[u16]| output.lock().unwrap().extend_from_slice(line);
    let mut task = Task::with_memory(&program, 1 << 18, 1 << 20, &ns).unwrap();
    task.set_text_sink(&sink);
    for _ in 0..5000 {
        assert_eq!(task.resume(&mut 0), Progress::Paused);
        task.collect().unwrap();
        match task.resume(&mut 1) {
            Progress::Paused => continue,
            Progress::Done(Value::String(s)) => assert_eq!(s, &b"ok".map(u16::from)),
            other => panic!("{other:?}"),
        }
        assert_eq!(*output.lock().unwrap(), b"abc".map(u16::from));
        return;
    }
    panic!("checkpoint did not drain")
}

#[test]
fn recursive_jobs_are_metered() {
    let program =
        compile_scripts(&["function again(){Promise.resolve().then(again)}again();42"]).unwrap();
    let mut t = Task::start(&program, 1 << 18).unwrap();
    for _ in 0..8 {
        let mut n = 1000;
        assert_eq!(t.resume(&mut n), Progress::Paused);
        assert_eq!(n, 0);
        t.collect().unwrap();
        assert!(t.call_depth() < 4);
    }
}

#[test]
fn async_activations_survive_every_paid_step() {
    let ns = MemoryNamespace {
        name: "memory",
        exports: &[("emit", EmitText)],
    };
    for src in [
        "async function* g(){yield await 40;return 2}let a=g();Promise.all([a.next(),a.next()]).then(r=>memory.emit(String(r[0].value+r[1].value)));42",
        "async function* g(){try{yield 1}finally{await 0}}let a=g();a.next();a.return(Promise.resolve(42)).then(x=>memory.emit(String(x.value)));42",
        "async function* g(){yield* [40,2]}async function f(){let n=0;for await(let x of g())n+=x;return n}f().then(v=>memory.emit(String(v)));42",
        "async function f(){let n=0;for await(const v of [Promise.resolve(40),2])n+=v;return n}f().then(v=>memory.emit(String(v)));42",
        "let p=Promise.resolve(5);async function f(){for await(let x of {[Symbol.asyncIterator](){return {next(){return Promise.resolve({value:p})}}}})return x===p?42:0}f().then(v=>memory.emit(String(v)));42",
        "let n=1;async function f(){for await(let x of {[Symbol.asyncIterator](){return {next(){return {value:1}},return(){return Promise.resolve().then(()=>{n=42;return {}})}}}})break;return n}f().then(v=>memory.emit(String(v)));42",
        "async function f(x){let a=await x;return (await Promise.resolve(a))+2}f(40).then(v=>memory.emit(String(v)));42",
        "async function f(){try{return await Promise.reject(40)}catch(e){return e+await 2}finally{await 1}}f().then(v=>memory.emit(String(v)));42",
        "async function f(x=(()=>{throw 42})()){}f().catch(e=>memory.emit(String(e)));42",
        "let f=async(a,...rest)=>await a+rest[0];f.call(null,40,2).then(v=>memory.emit(String(v)));42",
        "let o={x:40,async m(a){return this.x+await a}};o.m(2).then(v=>memory.emit(String(v)));42",
        "async function f(x){return x?1+await f(x-1):40}f(2).then(v=>memory.emit(String(v)));42",
        "async function f(){return await {then(r){r(42)}}}Promise.resolve(1).then(f).then(v=>memory.emit(String(v)));42",
        "async function f(){let x=Promise.resolve();Object.defineProperty(x,'constructor',{get(){throw 42}});try{await x}catch(e){return e}}f().then(v=>memory.emit(String(v)));42",
        "async function f(){return await 42}Object.defineProperty(f,'prototype',{get(){throw 1}});f().then(v=>memory.emit(String(v)));42",
        "async function f(){await 1;return arguments[0]}f(42).then(v=>memory.emit(String(v)));42",
    ] {
        let program = compile_scripts(&[src]).unwrap_or_else(|e| panic!("{src}: {e:?}"));
        let output = std::sync::Mutex::new(Vec::new());
        let sink = |line: &[u16]| output.lock().unwrap().extend_from_slice(line);
        let mut task = Task::with_memory(&program, 1 << 18, 1 << 20, &ns).unwrap();
        task.set_text_sink(&sink);
        for _ in 0..4000 {
            assert_eq!(task.resume(&mut 0), Progress::Paused);
            task.collect().unwrap();
            match task.resume(&mut 1) {
                Progress::Paused => continue,
                Progress::Done(Value::Number(42.)) => break,
                other => panic!("{src}: {other:?}"),
            }
        }
        assert_eq!(
            task.resume(&mut 0),
            Progress::Done(Value::Number(42.)),
            "{src}"
        );
        assert_eq!(*output.lock().unwrap(), b"42".map(u16::from), "{src}");
    }
}

#[test]
fn task_local_imports() {
    let ns = MemoryNamespace {
        name: "memory",
        exports: &[("emit", EmitText)],
    };
    use ruvex_engine::{DataModule, ExportValue};
    let modules = [DataModule {
        specifier: "lib",
        exports: &[
            ("answer", ExportValue::Number(42.)),
            ("default", ExportValue::Text("hello")),
        ],
    }];
    for src in [
        "let p=import('lib'),q=import('lib',);Promise.all([p,q]).then(([a,b])=>{if(a===b&&p!==q)memory.emit(String(a.answer))});42",
        "import('lib',{with:{}},).then(x=>{if(x.default==='hello'&&Object.getPrototypeOf(x)===null&&!Object.isExtensible(x)&&Object.prototype.toString.call(x)==='[object Module]')memory.emit('42')});42",
        "let s='';import({toString(){s+='a';return 'lib'}},{get with(){s+='b';return {}}}).then(x=>{if(s==='ab')memory.emit('42')});42",
        "import('missing').catch(e=>{if(e instanceof TypeError)memory.emit('42')});42",
        "import({toString(){throw 42}}).catch(e=>memory.emit(String(e)));42",
        "import('lib',{get with(){throw 42}}).catch(e=>memory.emit(String(e)));42",
        "import('lib',{with:{get type(){throw 42}}}).catch(e=>memory.emit(String(e)));42",
        "import('lib',{with:{type:'json'}}).catch(e=>{if(e instanceof TypeError)memory.emit('42')});42",
        "let x=0;try{import((()=>{throw 42})())}catch(e){x=e}memory.emit(String(x));42",
        "let p=import('lib');p.then(a=>import('lib').then(b=>{if(a===b)memory.emit('42')}));42",
    ] {
        let program = compile_scripts(&[src]).unwrap_or_else(|e| panic!("{src}: {e:?}"));
        let output = std::sync::Mutex::new(Vec::new());
        let sink = |line: &[u16]| output.lock().unwrap().extend_from_slice(line);
        let mut task = Task::with_memory(&program, 1 << 18, 1 << 20, &ns).unwrap();
        task.configure_imports(Some(&modules)).unwrap();
        task.set_text_sink(&sink);
        for _ in 0..4000 {
            assert_eq!(task.resume(&mut 0), Progress::Paused);
            task.collect().unwrap();
            match task.resume(&mut 1) {
                Progress::Paused => continue,
                Progress::Done(Value::Number(42.)) => break,
                other => panic!("{src}: {other:?}"),
            }
        }
        assert_eq!(
            task.resume(&mut 0),
            Progress::Done(Value::Number(42.)),
            "{src}"
        );
        assert_eq!(*output.lock().unwrap(), b"42".map(u16::from), "{src}");
    }
}

#[test]
fn duplicate_module_names_and_exports_are_rejected() {
    use ruvex_engine::{DataModule, ExportValue};
    let p = compile_scripts(&["42"]).unwrap();
    let names = [
        DataModule {
            specifier: "a",
            exports: &[],
        },
        DataModule {
            specifier: "a",
            exports: &[],
        },
    ];
    let fields = [DataModule {
        specifier: "a",
        exports: &[("k", ExportValue::Null), ("k", ExportValue::Boolean(false))],
    }];
    let mut t = Task::start(&p, 1 << 18).unwrap();
    assert!(t.configure_imports(Some(&names)).is_err());
    assert!(t.configure_imports(Some(&fields)).is_err());
    assert_eq!(t.resume(&mut 100), Progress::Done(Value::Number(42.)));
}

#[test]
fn asynchronous_waiters_survive_gc_and_host_time() {
    use core::time::Duration;
    let ns = MemoryNamespace {
        name: "memory",
        exports: &[("emit", EmitText)],
    };
    for timer in [false, true] {
        let p = compile_scripts(&[r#"
            let a=new Int32Array(new SharedArrayBuffer(4));
            Atomics.waitAsync(a,0,0,5).value.then(v=>memory.emit("a"+v));
            Atomics.waitAsync(a,0,0).value.then(v=>memory.emit("b"+v));
            Atomics.notify(a,0,1);
            Atomics.notify(a,0);
            42
        "#])
        .unwrap();
        let output = std::sync::Mutex::new(Vec::new());
        let sink = |s: &[u16]| output.lock().unwrap().extend_from_slice(s);
        let mut t = Task::with_memory(&p, 1 << 18, 1 << 20, &ns).unwrap();
        t.set_text_sink(&sink);
        let mut advanced = false;
        for _ in 0..2000 {
            t.collect().unwrap();
            if timer && !advanced && t.pending_waits() == 2 {
                assert_eq!(t.advance_waits(Duration::from_millis(4)).unwrap(), 0);
                assert_eq!(t.advance_waits(Duration::from_millis(1)).unwrap(), 1);
                advanced = true;
            }
            match t.resume(&mut 1) {
                Progress::Paused => continue,
                result => {
                    assert_eq!(result, Progress::Done(Value::Number(42.)));
                    break;
                }
            }
        }
        assert_eq!(t.pending_waits(), 0);
        assert_eq!(
            String::from_utf16(&output.lock().unwrap()).unwrap(),
            if timer { "atimed-outbok" } else { "aokbok" }
        );
    }
}

#[test]
fn host_drives_finite_wait_after_script_returns() {
    use core::time::Duration;
    let ns = MemoryNamespace {
        name: "memory",
        exports: &[("emit", EmitText)],
    };
    let p=compile_scripts(&["let a=new Int32Array(new SharedArrayBuffer(4));Atomics.waitAsync(a,0,0,10).value.then(memory.emit);42"]).unwrap();
    let output = std::sync::Mutex::new(Vec::new());
    let sink = |s: &[u16]| output.lock().unwrap().extend_from_slice(s);
    let mut t = Task::with_memory(&p, 1 << 18, 1 << 20, &ns).unwrap();
    t.set_text_sink(&sink);
    t.set_wait_for_timers(true);
    assert_eq!(t.resume(&mut 20000), Progress::Paused);
    assert_eq!(t.waiting_ms(), Some(10.0));
    t.collect().unwrap();
    assert_eq!(t.advance_waits(Duration::from_millis(7)).unwrap(), 0);
    assert_eq!(t.waiting_ms(), Some(3.0));
    let mut fuel = 20;
    assert_eq!(
        t.resume_interruptible(&mut fuel, core::num::NonZeroU64::MIN, || panic!()),
        core::ops::ControlFlow::Continue(Progress::Paused)
    );
    assert_eq!(fuel, 20);
    assert_eq!(t.resume(&mut fuel), Progress::Paused);
    assert_eq!(fuel, 20);
    assert_eq!(t.advance_waits(Duration::from_millis(3)).unwrap(), 1);
    t.collect().unwrap();
    assert_eq!(t.resume(&mut 20000), Progress::Done(Value::Number(42.)));
    assert_eq!(
        String::from_utf16(&output.lock().unwrap()).unwrap(),
        "timed-out"
    );
}

#[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
#[test]
fn independent_agents_update_shared_words_and_preserve_adjacent_lanes() {
    use ruvex_engine::SharedBlock;
    let shared = SharedBlock::new(8, Some(16), 4096).unwrap();
    let barrier = std::sync::Barrier::new(4);
    std::thread::scope(|s| {
        for index in 0..4 {
            let shared = shared.clone();
            let barrier = &barrier;
            s.spawn(move||{
                let script=format!("let b=memory.shared;let a=new Int32Array(b);let v=new Uint8Array(b);for(let i=0;i<2000;i++){{Atomics.add(a,0,1);Atomics.add(v,{},1)}}b instanceof SharedArrayBuffer && 42",4+index);
                let p=compile_scripts(&[&script]).unwrap();
                let mut task=Task::with_shared_memory(&p,1<<18,1<<20,&MEMORY,shared).unwrap();
                barrier.wait();
                assert_eq!(task.resume(&mut 2000000),Progress::Done(Value::Number(42.)));
            });
        }
    });
    let mut data = [0; 8];
    shared.read(0, &mut data).unwrap();
    assert_eq!(u32::from_le_bytes(data[..4].try_into().unwrap()), 8000);
    assert_eq!(&data[4..], &[208; 4]);
}

#[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
#[test]
fn shared_growth_bulk_access_and_views() {
    let shared = ruvex_engine::SharedBlock::new(8, Some(20), 4096).unwrap();
    let p=compile_scripts(&["let b=memory.shared;let a=new Uint8Array(b);let v=new DataView(b);b.grow(20);a.fill(7);v.setUint32(6,0x11223344);a.copyWithin(10,6,10);let h=a.toHex();let t=b.slice(6,10);memory.collect();a.length===20&&v.getUint32(10)===0x11223344&&new Uint8Array(t).toHex()==='11223344'&&h.length===40&&42"]).unwrap();
    let mut task = Task::with_shared_memory(&p, 1 << 18, 1 << 20, &MEMORY, shared.clone()).unwrap();
    assert_eq!(task.resume(&mut 50000), Progress::Done(Value::Number(42.)));
    assert_eq!(shared.byte_length(), 20);
    let mut data = [0; 4];
    shared.read(10, &mut data).unwrap();
    assert_eq!(data, [17, 34, 51, 68]);
}

#[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
#[test]
fn cross_agent_notify_settles_only_in_the_waiting_heap() {
    let shared = ruvex_engine::SharedBlock::new(16, None, 4096).unwrap();
    let ns = MemoryNamespace {
        name: "memory",
        exports: &[("emit", EmitText)],
    };
    let p=compile_scripts(&["let a=new Int32Array(memory.shared);Atomics.waitAsync(a,2,0,100).value.then(memory.emit);42"]).unwrap();
    let output = std::sync::Mutex::new(Vec::new());
    let sink = |s: &[u16]| output.lock().unwrap().extend_from_slice(s);
    let mut task = Task::with_shared_memory(&p, 1 << 18, 1 << 20, &ns, shared.clone()).unwrap();
    task.set_text_sink(&sink);
    task.set_wait_for_timers(true);
    assert_eq!(task.resume(&mut 20000), Progress::Paused);
    task.collect().unwrap();
    std::thread::spawn(move||{
        let p=compile_scripts(&["let v=new BigInt64Array(memory.shared,8);Atomics.store(v,0,42n);Atomics.notify(v,0)===1&&Atomics.notify(v,0)===0&&42"]).unwrap();
        let mut other=Task::with_shared_memory(&p,1<<18,1<<20,&MEMORY,shared).unwrap();
        assert_eq!(other.resume(&mut 20000),Progress::Done(Value::Number(42.)));
    }).join().unwrap();
    assert_eq!(
        task.advance_waits(core::time::Duration::from_millis(101))
            .unwrap(),
        1
    );
    task.collect().unwrap();
    assert_eq!(task.resume(&mut 20000), Progress::Done(Value::Number(42.)));
    assert_eq!(String::from_utf16(&output.lock().unwrap()).unwrap(), "ok");
}

#[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
#[test]
fn peer_wait_can_be_polled_or_cancelled_on_completion() {
    let shared = ruvex_engine::SharedBlock::new(4, None, 4096).unwrap();
    let p = compile_scripts(&["let a=new Int32Array(memory.shared);Atomics.waitAsync(a,0,0);42"])
        .unwrap();
    for poll in [false, true] {
        let mut t =
            Task::with_shared_memory(&p, 1 << 18, 1 << 20, &MEMORY, shared.clone()).unwrap();
        t.set_wait_for_timers(poll);
        if poll {
            assert_eq!(t.resume(&mut 20000), Progress::Paused);
            assert_eq!(t.waiting_ms(), Some(f64::INFINITY));
            assert_eq!(shared.notify(0, 1), 1);
            assert_eq!(t.advance_waits(core::time::Duration::ZERO).unwrap(), 1);
        }
        assert_eq!(t.resume(&mut 20000), Progress::Done(Value::Number(42.)));
        assert_eq!(shared.notify(0, 1), 0);
        assert_eq!(t.pending_waits(), 0);
    }
}

#[test]
fn text_globals_require_explicit_permission() {
    let p = compile_scripts(&["print('ok');42"]).unwrap();
    let mut denied = Task::with_memory(&p, 1 << 18, 1 << 20, &MEMORY).unwrap();
    assert!(denied.bind_text_global("print", &|_| {}).is_err());
    let ns = MemoryNamespace {
        name: "memory",
        exports: &[("emit", EmitText)],
    };
    let output = std::sync::Mutex::new(Vec::new());
    let sink = |s: &[u16]| output.lock().unwrap().extend_from_slice(s);
    let mut t = Task::with_memory(&p, 1 << 18, 1 << 20, &ns).unwrap();
    for name in ["", "memory", "Object", "a.b"] {
        assert!(t.bind_text_global(name, &sink).is_err());
    }
    t.bind_text_global("print", &sink).unwrap();
    assert!(t.bind_text_global("duplicate", &sink).is_err());
    assert_eq!(t.resume(&mut 10000), Progress::Done(Value::Number(42.)));
    assert_eq!(*output.lock().unwrap(), [111, 107]);
}
