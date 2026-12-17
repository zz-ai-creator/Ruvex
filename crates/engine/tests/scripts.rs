use ruvex_engine::{Exception, Progress, Task, Value, compile_scripts};
const LIMIT: usize = 1 << 18;

fn check(parts: &[&str], expected: Progress<'_>, last: u16) {
    let p = compile_scripts(parts).unwrap_or_else(|e| panic!("{parts:?}: {e:?}"));
    let mut direct = Task::start(&p, LIMIT).unwrap();
    let mut fuel = 20000;
    assert_eq!(direct.resume(&mut fuel), expected, "{parts:?}");
    assert_eq!(direct.script_index(), last);
    let cost = 20000 - fuel;
    let mut paused = Task::start(&p, LIMIT).unwrap();
    paused.set_collection_interval(core::num::NonZeroU32::new(1));
    for n in 1..=cost {
        let before = paused.position();
        assert_eq!(paused.resume(&mut 0), Progress::Paused);
        assert_eq!(paused.position(), before);
        paused.collect().unwrap();
        let mut unit = 1;
        let r = paused.resume(&mut unit);
        assert_eq!(
            r,
            if n == cost {
                expected
            } else {
                Progress::Paused
            },
            "{parts:?} at {before}"
        );
        assert_eq!(unit, 0);
    }
    assert_eq!(paused.script_index(), last);
    paused.collect().unwrap();
    assert_eq!(paused.resume(&mut 0), expected);
}

#[test]
fn scripts_have_separate_declaration_phases_and_one_shared_realm() {
    let ok = Progress::Done(Value::Number(42.));
    for parts in [
        ["let x=39;function f(){return ++x}", "var y=f();", "f();f()"],
        [
            "function f(){return later()}",
            "function later(){return 42}",
            "f()",
        ],
        ["var x=42", "var x;", "x"],
        ["var x=41", "var x=x+1", "x"],
        ["let a=typeof x", "let x=1", "a==='undefined'&&x+41"],
        [
            "function f(){return typeof x}",
            "let a=f()",
            "let x=42;f()==='number'&&a==='undefined'&&x",
        ],
        [
            "function f(){return typeof x}",
            "let y=0",
            "try{f()}catch(e){y=42}let x;y",
        ],
        ["let x;", "x=42", "x"],
        ["var o={x:40};let f=()=>++o.x", "f()", "f()"],
        ["function f(){return '4'+'2'}", "let x=f()", "x==='42'&&42"],
        ["function f(){return 41n}", "let x=f()", "x+1n===42n&&42"],
        ["Array.prototype.x=42", "let a=[]", "a.x"],
        [
            "'use strict';function f(){return this}",
            "q=42;",
            "f()===undefined&&q",
        ],
        [
            "let a=[];for(let i=0;i<2;i++)a.push(()=>i)",
            "let b=[];for(let i=40;i<42;i++)b.push(()=>i)",
            "a[1]()+b[1]()",
        ],
        [
            "function f(){let n=40;return ()=>++n}",
            "const fn=f()",
            "fn();fn()",
        ],
        ["const add=x=>y=>x+y", "var f=add(40)", "f(2)"],
        ["var x=40//", "x++//", "++x"],
    ] {
        check(&parts, ok, 2)
    }
    check(&["42", ""], Progress::Done(Value::Undefined), 1);
    check(
        &["let x=0", "'use strict';y=42"],
        Progress::Thrown(Exception::ReferenceError),
        1,
    );
    check(
        &["const x=0", "x=42"],
        Progress::Thrown(Exception::TypeError),
        1,
    );
    check(
        &["let x", "var x"],
        Progress::Thrown(Exception::SyntaxError),
        1,
    );
    check(
        &["var x", "const x=42"],
        Progress::Thrown(Exception::SyntaxError),
        1,
    );
    check(&["throw 0", "42"], Progress::Raised(Value::Number(0.)), 0);
    check(
        &["function f(){throw 42}", "f()", "0"],
        Progress::Raised(Value::Number(42.)),
        1,
    );
}

#[test]
fn linked_tasks_do_not_share_mutations_or_closure_state() {
    let p = compile_scripts(&[
        "let a=[];var n=40;function next(){a.push(++n)}",
        "next();next();a[1]",
    ])
    .unwrap();
    let mut a = Task::start(&p, LIMIT).unwrap();
    let mut b = Task::start(&p, LIMIT).unwrap();
    assert_eq!(a.resume(&mut 10), Progress::Paused);
    assert_eq!(b.resume(&mut 1000), Progress::Done(Value::Number(42.)));
    assert_eq!(a.resume(&mut 1000), Progress::Done(Value::Number(42.)));
    assert!(compile_scripts(&[]).is_err());
    assert!(compile_scripts(&[""; 257]).is_err());
    assert!(compile_scripts(&["if(1){", "42}"]).is_err());
}

#[test]
fn each_script_publishes_only_its_current_global_properties() {
    check(
        &[
            "var z;let s='';for(let k in this)s+=k;var a;",
            "let hidden;for(let k in this)s+=k;var x;",
            "s==='zazax'&&42",
        ],
        Progress::Done(Value::Number(42.)),
        2,
    );
}
