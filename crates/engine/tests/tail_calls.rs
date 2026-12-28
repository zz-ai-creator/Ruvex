use ruvex_engine::{Progress, Task, Value, compile_script};

fn run(source: &str, depth: usize, step: u64) {
    let program = compile_script(source).unwrap_or_else(|err| panic!("{source}: {err:?}"));
    let mut task = Task::start(&program, 4096).unwrap();
    let mut peak = 0;
    let mut calls = 0;
    loop {
        assert_eq!(task.resume(&mut 0), Progress::Paused);
        let mut fuel = step;
        let done = match task.resume(&mut fuel) {
            Progress::Paused => false,
            Progress::Done(Value::Number(42.)) => true,
            other => panic!("{source} at {calls}: {other:?}"),
        };
        calls += 1;
        peak = peak.max(task.call_depth());
        assert!(peak <= depth, "{source}: {peak}");
        assert!(task.frame_bytes() <= 4096);
        assert!(calls * step < 3_000_000, "{source}");
        if done {
            break;
        }
        if step == 1 || calls % 64 == 0 {
            task.collect().unwrap();
        }
    }
    assert_eq!(task.call_depth(), 0);
    assert!(peak > 0);
}

#[test]
fn bound_call_tail_transfer() {
    run(
        "'use strict';function f(n){return n?g(n-1):this.v}let g=f.bind({v:42});g(10000)",
        1,
        97,
    );
    run(
        "'use strict';function f(a,n){return n?g(n-1):arguments[0].x}let g=f.bind(null,{x:42});g(25)",
        1,
        1,
    );
}
#[test]
fn strict_tail_calls_keep_constant_depth() {
    for source in [
        "'use strict';function f(n,a){return n?f(n-1,a+1):a}f(20000,-19958)",
        "'use strict';function f(n){return n?g(n-1):42}function g(n){return f(n-1)}f(20000)",
        "'use strict';let a={x:42,m(n){return n&&this.m(n-1)||this.x}};a.m(0);function f(n){return (n--,n>0?f(n):a.x)}f(20000)",
        "'use strict';let a={x:42,m(n){if(!n)return this.x;return n&&this.m(n-1)}};a.m(20000)",
        "'use strict';function f(n){try{throw n}catch(x){if(!x)return 42;return f(x-1)}}f(10000)",
        "'use strict';function f(n){try{return 0}finally{if(!n)return 42;return f(n-1)}}f(10000)",
        "'use strict';function f(n){if(n)return f(n-1);throw 42}try{f(15000)}catch(e){e}",
    ] {
        run(source, 1, 97)
    }
}

#[test]
fn incoming_values_and_construct_receiver_survive_collection() {
    for source in [
        "'use strict';function g(){return arguments[2].x+arguments.length}function f(){return g(0,1,{x:39})}f(2)",
        "'use strict';function g(a,...rest){return rest[0].x+a}function f(){return g(...[1,{x:41}])}f()",
        "'use strict';function f(n){if(n)return f(n-1,{x:n});return arguments[1].x+41}f(8)",
        "'use strict';function f(n){if(n)return f(...[n-1,{x:n}]);return arguments[1].x+41}f(8)",
        "'use strict';function g(n){return n?g(n-1):1}function C(){this.x=42;return g(3)}new C().x",
        "'use strict';function g(){return {x:42}}function C(){this.x=1;return g()}new C().x",
        "'use strict';function g(x){return x()}function f(){let y=42;return g(()=>y)}f()",
        "'use strict';function g(){return this.x}let a={x:42,g:g};let b={get x(){return a.g()}};b.x",
        "'use strict';function g(){return arguments[0]}function f(){return g(42)}let x={get foo(){return f()}};x.foo",
        "'use strict';function f(a,b,c){if(a)return f(0,b);return c===undefined&&b}f(1,42,0)",
    ] {
        run(source, 1, 1)
    }
}

#[test]
fn pending_effects_and_sloppy_frames_do_not_disappear() {
    for source in [
        "'use strict';function g(){throw 42}function f(){try{return g()}catch(e){return e}}f()",
        "'use strict';let n=0;function g(){return 41}function f(){try{return g()}finally{n++}}f()+n",
        "'use strict';function f(n){return n?1+f(n-1):40}f(2)",
        "function f(n){return n?f(n-1):42}f(2)",
    ] {
        let p = compile_script(source).unwrap();
        assert!(!(0..p.words().len()).any(|pc| p.tail_call(pc)), "{source}");
        run(source, 3, 1);
    }
}

#[test]
fn direct_transfers_alternate_with_arguments_and_captured_bindings() {
    for source in [
        "'use strict';function a(n){return n?b(n-1,41):42}function b(n){return arguments[1]===41?a(n):0}a(20)",
        "'use strict';function a(n){return n?b(...[n-1,{x:42}]):42}function b(n){return arguments[1].x===42?a(n):0}a(20)",
        "'use strict';function a(n){return n?b(n-1):42}function b(n){let x=n;return (()=>a(x))()}a(8)",
        "'use strict';let o={x:42,f(n,r){return n?r.f(n-1,this):this.x}};let p={x:0,f:o.f};p.f(19,o)",
        "'use strict';function f(a,b){if(a)return f(0);return b===undefined?42:b}f(1,{x:0})",
    ] {
        run(source, 1, 1);
    }
}

#[test]
fn empty_links_preserve_mutations_and_distinct_captures() {
    for src in [
        "'use strict';let k=2;function f(n){return n?g(n-1):k}function g(n){k+=2;return f(n)}f(20)",
        "'use strict';function make(x){return function f(n,other){return n?other(n-1,f):x}}let a=make(42),b=make(0);b(11,a)",
        "'use strict';function make(x){return function f(n,other){return n?other.call(null,n-1,f):x}}let a=make(42),b=make(0);b(11,a)",
        "'use strict';let k=40;function a(n){return n?b(n-1):()=>k}function b(n){return a(n)}let f=a(8);k+=2;f()",
        "'use strict';let a=[];function f(x){let y=x;a.push(()=>y);return x?g(x-1):0}function g(x){return f(x)}f(42);a[1]()+a[41]()",
    ] {
        run(src, 1, 1);
    }
}

#[test]
fn empty_links_bound_storage_independent_of_tail_depth() {
    let source =
        "'use strict';function f(n){return n?g(n-1):42}function g(n){return n?f(n-1):42}f(";
    let mut samples = Vec::new();
    for n in [16, 10000] {
        let p = compile_script(&format!("{source}{n})")).unwrap();
        let mut task = Task::with_limits(&p, 4096, 16384).unwrap();
        assert_eq!(task.resume(&mut 200000), Progress::Done(Value::Number(42.)));
        let stats = task.heap_stats();
        samples.push((stats.allocations, stats.peak_bytes, stats.collections));
    }
    if cfg!(feature = "disable-scope-reuse") {
        assert_eq!(samples[1].0 - samples[0].0, 10000 - 16);
        assert!(samples[1].1 <= 16384);
        assert!(samples[1].2 > samples[0].2);
    } else {
        assert_eq!(samples[0], samples[1]);
    }
}

#[test]
fn lexical_depth_survives_empty_links() {
    // Suspended callers retain local receivers and can observe updates
    // to the shared outer binding after the innermost call returns.
    for src in [
        "let n=40;function f(k){if(!k){n+=2;return 0}return g(k-1)+n}function g(k){return f(k)}f(1)",
        "let x=40;function a(k){return k?b(k-1):()=>x}function b(k){return a(k)}let read=b(2);x=42;read()",
        "'use strict';let n=42;function a(k){return k?b.apply(null,[k-1]):n}function b(k){return a.call(null,k)}a(4)",
        "let k=40;function a(n){if(n)return b(n-1)+this.y;return k}function b(n){return a(n)}let r={y:2,a:a};r.a(1)",
    ] {
        run(src, 12, 1);
    }
}

#[test]
fn empty_sibling_activations_bound_allocation_without_aliasing() {
    for (setup, action, calls) in [
        ("let x=41;function read(v){return x+v}", "read(1)", 1),
        (
            "function make(x){return function(v){return x+v}}let f=make(39),g=make(1)",
            "f(1)+g(1)",
            2,
        ),
        (
            "class A{get v(){return this.x}}class B extends A{read(){return super.v}}let b=new B();b.x=42",
            "b.read()",
            2,
        ),
        (
            "let a={__proto__:{m(){return this.x}},f(){return super.m()},x:42}",
            "a.f()",
            2,
        ),
    ] {
        let sample = |n: u32| {
            let src = format!(
                "(function(){{{setup};let sum=0;for(let i=0;i<{n};i++){{sum+={action}}}return sum/{n}}})()"
            );
            let p = compile_script(&src).unwrap();
            let mut task = Task::start(&p, 1 << 18).unwrap();
            assert_eq!(
                task.resume(&mut 500000),
                Progress::Done(Value::Number(42.)),
                "{src}"
            );
            let s = task.heap_stats();
            (s.allocations, s.peak_bytes, s.collections)
        };
        let small = sample(2);
        let large = sample(1024);
        if cfg!(feature = "disable-scope-reuse") {
            assert_eq!(large.0 - small.0, calls * (1024 - 2), "{setup}");
            assert!(large.1 <= 1 << 18);
        } else {
            assert_eq!(small, large, "{setup}");
        }
    }
}
