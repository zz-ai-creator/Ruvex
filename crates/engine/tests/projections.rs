use ruvex_bytecode::Op;
use ruvex_engine::{Progress, Task, Value, compile_script};

fn check(body: &str, removed: bool) {
    let src = format!("'use strict';function run(){{{body}}}run()");
    let p = compile_script(&src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
    let start = p.functions()[1].start as usize;
    let end = p.functions()[2].start as usize;
    let has_declaration = (start..end).any(|pc| p.at(pc).unwrap().op == Op::NamedClosure);
    assert_eq!(has_declaration, !removed, "{src}");
    let mut t = Task::start(&p, 1 << 18).unwrap();
    for _ in 0..1000 {
        t.collect().unwrap();
        assert_eq!(t.resume(&mut 0), Progress::Paused);
        let result = t.resume(&mut 1);
        if result != Progress::Paused {
            assert_eq!(result, Progress::Done(Value::Number(42.)), "{src}");
            return;
        }
    }
    panic!("{src}")
}

#[test]
fn effects_are_ordered_before_free_reads_and_after_argument_snapshots() {
    for body in [
        "function f(x,y){return x}let n=0;return f(++n,n=41)+n",
        "function f(x,y){return y}return f(1)===undefined&&42",
        "function f(){return x}let x=1;return f(x=42)",
        "function f(x){return x}let a={v:42};return f(f(a),a=0).v",
        "return f(42);function f(x){return x}",
        "function f(){return x}try{return f()}catch(e){return e instanceof ReferenceError&&42}let x=0",
        "function f(x){return x}try{return f(0,missing)}catch(e){return e instanceof ReferenceError&&42}",
    ] {
        check(body, true)
    }
}

#[test]
fn preserve_identity_shadowing_receivers_and_rebinding() {
    for body in [
        "function f(x){return x}let g=f;return f(41)+(g===f)",
        "function f(x){return x}f=()=>42;return f(1)",
        "function f(){return x}let x=42;{let x=0;return f()}",
        "function f(){return x}let x=42;try{throw 0}catch(x){return f()}",
        "function f(x){return x}{let f=()=>42;return f(1)}",
        "function f(x){return x}return f(...[42])",
        "function f(x){return x}return new f({v:42}).v",
        "function f(x){return x}return f.call(null,42)",
        "function f(x=42){return x}return f()",
        "function f(){return arguments}return f(42)[0]",
        "function f(){return f}return f().name==='f'&&42",
        "function f(x){return x}function g(){return f}return g()(42)",
        "function f(x){return x}var f=()=>42;return f(1)",
    ] {
        check(body, false)
    }
}

#[test]
fn indirect_tail_calls_stay_within_the_same_work_budget() {
    let p=compile_script("'use strict';let v=41;(function loop(n){if(n===0){v++;return;}function next(){return loop}return next()(n-1)}(100000));v").unwrap();
    let mut t = Task::start(&p, 4096).unwrap();
    for _ in 0..100 {
        assert!(t.call_depth() <= 1);
        let result = t.resume(&mut 10000);
        if result != Progress::Paused {
            assert_eq!(result, Progress::Done(Value::Number(42.)));
            return;
        }
        t.collect().unwrap();
    }
    panic!("work budget exhausted")
}

fn direct(source: &str, inline: bool) {
    let p = compile_script(source).unwrap_or_else(|e| panic!("{source}: {e:?}"));
    let entry = 0..p.functions()[1].start as usize;
    let ops: Vec<_> = entry.map(|pc| p.at(pc).unwrap().op).collect();
    assert_eq!(
        ops.contains(&Op::NamedClosure),
        !inline,
        "{source}: {ops:?}"
    );
    if inline {
        assert!(!ops.contains(&Op::Call), "{source}: {ops:?}");
    }
    let mut task = Task::start(&p, 1 << 18).unwrap();
    for _ in 0..5000 {
        task.collect().unwrap();
        let r = task.resume(&mut 1);
        if r != Progress::Paused {
            assert_eq!(r, Progress::Done(Value::Number(42.)), "{source}");
            return;
        }
    }
    panic!("{source}");
}

#[test]
fn isolated_scripts_reuse_call_headers_for_small_expressions() {
    for s in [
        "function add(a,b){return a+b}add(40,2)",
        "function f(a,b,c){return a*b+c}f(6,6,6)",
        "'use strict';function f(x,y){return -(x*y)+2}f(-8,5)",
        "function f(x){return x*x+6}f(f(0))",
        "function f(a,a){return a}f(9,42)",
        "function f(a,a){return a}f(42)===undefined&&42",
        "function f(a,a){return -a}f(3,-42)",
        "function f(x){return 42}let i=0;f(++i,++i)+i-2",
        "function f(a,b){return a-b}let n=44;f(n,n=2)",
        "function f(x){return x===null}f(null)&&42",
        "function f(a,b){return a===b}f()&&42",
        "function f(x){return x+1}let n=41;f(n,++n)",
        "function f(a,b){return a===b}let o={};f(o,o)?42:0",
        "function f(a,b){return a*b}f(6n,7n)===42n&&42",
        "function f(a,b){return a*b}try{f(1n,2)}catch(e){e instanceof TypeError&&42}",
        "function f(a,b){return a+b}try{f(0,1,missing)}catch(e){e instanceof ReferenceError&&42}",
        "function f(x){return x*x}let n=0;while(n<6)n++;f(n)+6",
        "function f(a){return a}let x={v:42};f(x,x=null).v",
        "function f(a){return a+1}f(40);f(41)",
    ] {
        direct(s, true)
    }
}

#[test]
fn retain_dynamic_calls_and_observable_identities() {
    for s in [
        "function f(x){return x+1}let g=f;g(41)",
        "function f(x){return x+1}let k=f.name;f(41)",
        "function f(x){return x+1}let o={f};o.f(41)",
        "function f(x){return x+1}let g=()=>f(41);g()",
        "function f(x){return x+1}f(...[41])",
        "function f(x){return x+1}f=()=>42;f(0)",
        "function f(x){return x+1}function f(x){return x+2}f(40)",
        "function f(x){return x+1}{let f=()=>42;f(0)}",
        "function f(x=41){return x+1}f()",
        "function f(x){return x+arguments.length}f(41)",
        "function f(x){return x&&42}f(true)",
        "function f(x){return x+(x*5)}f(7)",
        "function f(x){return x+1}this;f(41)",
        "function f(x){return x+1}let q=0;q++;f.call(null,41)",
    ] {
        direct(s, false)
    }
}

#[test]
fn linked_scripts_keep_public_declarations() {
    let p = ruvex_engine::compile_scripts(&["function f(a){return a+1}f(1)", "f(41)"]).unwrap();
    let mut task = Task::start(&p, 4096).unwrap();
    assert_eq!(task.resume(&mut 500), Progress::Done(Value::Number(42.)));
}
