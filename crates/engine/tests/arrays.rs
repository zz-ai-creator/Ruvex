use ruvex_engine::{Error, Exception, Progress, Task, Value, compile_script, evaluate_script};

fn number_case(s: &str) {
    let p = compile_script(s).unwrap_or_else(|e| panic!("{s}: {e:?}"));
    assert_eq!(
        evaluate_script(s, 100_000, 65536),
        Ok(Value::Number(42.)),
        "{s}"
    );
    let mut t = Task::start(&p, 65536).unwrap();
    t.set_collection_interval(core::num::NonZeroU32::new(1));
    for _ in 0..4096 {
        let pc = t.position();
        assert_eq!(t.resume(&mut 0), Progress::Paused);
        assert_eq!(t.position(), pc);
        t.collect().unwrap();
        let progress = t.resume(&mut 1);
        if progress != Progress::Paused {
            assert_eq!(progress, Progress::Done(Value::Number(42.)), "{s}");
            assert_eq!(t.collect().unwrap().live_entries, 0);
            return;
        }
    }
    panic!("did not terminate: {s}")
}

#[test]
fn holes_length_and_shrink_at_each_cut() {
    for s in [
        "let a=[,undefined,,];!(0 in a)&&(1 in a)&&!(2 in a)&&a.length+39",
        "let a=[];a[4294967294]=1;a[4294967295]=42;a.length=0;a[4294967295]",
        "let a=[0,1,2,3,4,5];a.length='2';a.length=6;!(2 in a)&&a[1]+41",
        "let a=[1,,];a.__proto__={1:42};a[1]",
        "let a=[];a.__proto__={set 0(v){this.x=v}};a[0]=42;a.length+a.x",
        "let a=[,42];let b={...a};!('length'in b)&&!(0 in b)&&b[1]",
        "let a=[1,2,3];a.length={valueOf(){return 2}};a.length+40",
        "let i=0;let a=[];a.length={valueOf(){i++;a[100]=99;return 2}};!(100 in a)&&a.length+i+38",
        "let i=0;let a=[];a.length={valueOf(){return ++i===1?4294967298:2}};a.length+i+38",
        "let a=[];a.length={get valueOf(){return function(){return '4'+'2'}}};a.length",
        "let i=0;let a=[];a.length={get valueOf(){i++;return function(){i++;return 38}}};a.length+i",
        "let a=[];a.length={valueOf(){return {}},toString(){return '4'+'2'}};a.length",
        "let a=[];a.length={x:42,valueOf(){return this.x+arguments.length}};a.length",
        "let a=[1];let b=a;a.length={valueOf(){a=[];return 42}};b.length",
    ] {
        number_case(s)
    }
}
#[test]
fn list_calls_and_rest_have_independent_roots() {
    for s in [
        "let s='4'+'2';let a=[...[s]]; +a[0]",
        "let a=[...[,]]; 0 in a && a.length+41",
        r"let a=[...'\u{1F642}\uD800'];a[0].length===2&&a[1].length===1&&a.length+40",
        "function f(a,...b){return a+b[0]} f(...[40],2)",
        "function f(a,b=a+1,...rest){return a+b+rest.length} f(...[20,undefined,42])",
        "function f(...a){a[0]=0;return arguments[0]} f(...[42])",
        "function f(a,b){arguments[1]=2;return a+b}f(...[40,0])",
        "function f(...a){return ()=>a[0].x}f(...[{x:42}])()",
        "function f(x,...a){return a.length+arguments.length+42}f()",
        "let f=(x,...rest)=>x+rest.length;f(40,...[1,2])",
        "function f(){return [...arguments][1]}f(1,42)",
        "let i=0;function f(a,b,c){return a*10+b+c}f(i++, ...[i++, i++])+39",
        "function C(...a){this.x=a[0]}let a=new C(...[42]);a.x",
        "let o={x:40,f(...a){return this.x+a.length}};o.f(...[0,1])",
        "let o={get 0(){this.length=0;return 42},length:1,__proto__:[]};[...o][0]",
    ] {
        number_case(s)
    }
}
#[test]
fn invalid_lengths_and_non_iterables() {
    for (s, ex) in [
        ("let a=[];a.length=1.2", Exception::RangeError),
        ("let a=[];a.length=0n", Exception::TypeError),
        (
            "let a=[];a.length={valueOf(){return 0n}}",
            Exception::TypeError,
        ),
        (
            "let a=[];let i=0;a.length={valueOf(){return ++i}}",
            Exception::RangeError,
        ),
        (
            "let a=[];a.length={valueOf(){return {}},toString(){return {}}}",
            Exception::TypeError,
        ),
        ("[...42]", Exception::TypeError),
        ("[...{}]", Exception::TypeError),
        ("let a=[];a.__proto__=null;[...a]", Exception::TypeError),
        ("function f(...r){}f(...null,missing)", Exception::TypeError),
        ("let f=1;f(...[missing])", Exception::ReferenceError),
        ("function f(x=y,...y){}f()", Exception::ReferenceError),
    ] {
        assert_eq!(
            evaluate_script(s, 100_000, 65536),
            Err(Error::Thrown(ex)),
            "{s}"
        )
    }
    for s in [
        "[...]",
        "let a=[1 2]",
        "function f(...a,b){}",
        "function f(...a,){}",
        "function f(...a=1){}",
        "function f(...a){'use strict'}",
        "({set x(...a){}})",
    ] {
        assert!(compile_script(s).is_err(), "{s}");
    }
}
#[test]
fn dynamic_list_can_exceed_a_narrow_call_window() {
    let source = format!(
        "function f(...r){{return r[300]+arguments.length}} f(...[{}42])",
        "0,".repeat(300)
    );
    assert_eq!(
        evaluate_script(&source, 100_000, 65536),
        Ok(Value::Number(343.))
    );
}

#[test]
fn paid_work_scales_with_populated_keys_and_iterated_items() {
    for (script, extra) in [
        ("let a=[];a[4294967294]=1;a.length=0;a.length+42", 1),
        ("let a=[1,2,3,4];a.length=2;a.length+40", 2),
        ("let a=[...[1,,3]];a.length+39", 3),
        (r"let a=[...'a\u{1f642}b'];a.length+39", 3),
    ] {
        let p = compile_script(script).unwrap();
        let cost = p.words().len() as u64 + extra;
        for split in 0..cost {
            let mut t = Task::start(&p, 8192).unwrap();
            let mut fuel = split;
            assert_eq!(t.resume(&mut fuel), Progress::Paused, "{script}");
            assert_eq!(fuel, 0);
            t.collect().unwrap();
            let mut rest = cost - split;
            assert_eq!(
                t.resume(&mut rest),
                Progress::Done(Value::Number(42.)),
                "{script}"
            );
            assert_eq!(rest, 0);
        }
    }
}
#[test]
fn collection_with_a_temporary_returned_method_or_joined_primitive() {
    for s in [
        "let a=[];a.length={get valueOf(){return function(){return '4'+'2'}}};a.length",
        "let a=[];let i=0;a.length={valueOf(){i++;return this},get toString(){return function(){return 40}}};a.length+i",
        "let a={get 0(){return '4'+'2'},length:1,__proto__:[]}; +[...a][0]",
    ] {
        let p = compile_script(s).unwrap();
        let mut completed = 0;
        for bytes in (256..8192).step_by(113) {
            let mut t = Task::with_limits(&p, 65536, bytes).unwrap();
            match t.resume(&mut 1000) {
                Progress::Failed(ruvex_heap::StorageError::Limit) => {}
                Progress::Done(Value::Number(42.)) => completed += 1,
                other => panic!("{s} {bytes} {other:?}"),
            }
        }
        assert!(completed > 0)
    }
}

// The receiver and descriptor cases here install a realm. Its built-in
// roots remain live after completion, unlike the standalone literal tests.
#[path = "support/stepped.rs"]
mod stepped;

#[test]
fn direct_elements_and_writes_preserve_observable_lookup() {
    for s in [
        "let a=[];a[41]=1;!(40 in a)&&a.length",
        "let a=[];Object.defineProperty(Array.prototype,41,{set(v){this.x=v}});a[41]=42;a.length===0&&a.x",
        "let a=[];Object.defineProperty(Object.prototype,41,{value:42});a[41]=1;a.length===0&&a[41]",
        "let a=[];Object.defineProperty(a,'length',{writable:false});a[41]=1;a.length===0&&!(41 in a)&&42",
        "let a=[];Object.preventExtensions(a);a[41]=1;a.length===0&&!(41 in a)&&42",
        "let a=[];a[4294967294]=42;a.length===4294967295&&a[4294967294]",
        "let a=[0];a[-0]=42;a[0]",
        "let a=[2];a[4294967295]=40;a.length===1&&a[0]+a[4294967295]",
        "let a=[0,2];a[-1]=21;a[0.5]=19;a[1]+a[-1]+a[0.5]",
        "let a=[0,,2];Object.defineProperty(Array.prototype,1,{get(){return 40}});a[1]+a[2]",
        "let a=[2,,3];delete a[0];a[2]=42;a[2]",
        "let a=[0];Object.freeze(a);a[0]=1;a[0]+42",
        "'use strict';let a=[0];Object.freeze(a);try{a[0]=1}catch(e){e instanceof TypeError&&42}",
        "let a=[0];Object.seal(a);a[0]=42;a[0]",
        "let a={x:0};Object.preventExtensions(a);a.x=42;a.x",
        "let a=Object.create({set x(v){this.y=v}});a.x=42;a.y",
        "let a=[0];Object.defineProperty(a,0,{set(v){this.y=v},get(){return this.y}});a[0]=42;a[0]",
        "let a=[40,0];Object.defineProperty(a,1,{get(){delete a[1];a[1]=1;return 2}});a.reduce((x,y)=>x+y)",
        "function f(x){arguments[0]=42;return x}f(0)",
        "let a=new Uint8Array([1]);a[0]=298;a[0]",
        "let a=Object('A');a[0]='B';a[0]==='A'&&42",
        "let k='x';let a={x:0};a[k]={x:42};a.x.x",
    ] {
        stepped::check(s)
    }
}

#[test]
fn bulk_shrink_matches_single_steps_at_every_fuel_boundary() {
    for source in [
        "let a=[1,2,3,4,5,6,7,8];a.length=0;a.length+42",
        "let a=[42,,,3,,4];a[5000]=5;a.length=1;a[0]",
        "let a=[1,2,3,4];a.tag=42;a.length=0;a.tag",
        "let a=[0,1,2,3,4,5];Object.defineProperty(a,'1',{configurable:false});a.length=0;a.length===2&&!(2 in a)?42:0",
        "'use strict';let a=[0,1,2,3,4,5];Object.defineProperty(a,'1',{configurable:false});let n=0;try{a.length=0}catch(e){if(e instanceof TypeError)n=40}n+a.length",
        "let a=[1,2,3,4,5];let n=0;a.length={valueOf(){n++;return 0}};n+40",
    ] {
        let program = compile_script(source).unwrap();
        let mut reference = Task::start(&program, 1 << 20).unwrap();
        let mut cost = 0;
        loop {
            let mut task = Task::start(&program, 1 << 20).unwrap();
            let mut fuel = cost;
            assert_eq!(
                task.resume(&mut fuel),
                Progress::Paused,
                "{source} at {cost}"
            );
            assert_eq!(fuel, 0);
            assert_eq!(task.position(), reference.position());
            assert_eq!(
                task.heap_stats(),
                reference.heap_stats(),
                "{source} at {cost}"
            );
            let mut rest = 1000;
            assert_eq!(
                task.resume(&mut rest),
                Progress::Done(Value::Number(42.)),
                "{source}"
            );
            cost += 1;
            assert!(cost < 1000);
            if reference.resume(&mut 1) != Progress::Paused {
                assert_eq!(reference.resume(&mut 0), Progress::Done(Value::Number(42.)));
                break;
            }
        }
    }
}

#[test]
fn scalar_callbacks_match_every_fuel_cut() {
    for src in [
        "[1,2,42].find(x=>x===42)",
        "[1,42,3].findLast(x=>x>3)",
        "[1,2,3].findIndex((x,i)=>x+i===5)+40",
        "[1,2,3].findLastIndex((x,i)=>x+i<4)+41",
        "[1,2,3].every(x=>x>0)&&42",
        "![1,2,3].some(x=>x<0)&&42",
        "[1,2,42].some((x,i,a,extra)=>extra===undefined&&i===2)&&42",
        "[1,2,42].find((x,i,a)=>a&&x>3)",
        "[1,2,42].find(function(x){return x===this.n},{n:42})",
        "[1,2,42].find(function(x){return arguments[1]===2})",
        "[1,2,42].find(function(...a){return a[1]===2})",
        "[0,,42].findIndex(x=>x===undefined)+41",
        "[1,,42].every(x=>x>0)&&42",
        "let a=[1,2,3];Object.defineProperty(a,2,{get(){return 42}});a.find(x=>x>3)",
        "let a=[1,42,3];Object.defineProperty(a,2,{get(){throw 0}});a.find(x=>x>3)",
        "let a=[1,2,3];a.some((x,i)=>{if(i===0)a[1]=42;return x===42})&&42",
        "[10,20,12].reduce((a,b)=>a+b,0)",
        "[12,20,10].reduceRight((a,b)=>a+b)",
        "[10,20,9].reduce((a,b,i)=>a+b+i,0)",
        "[10,20,12].reduce((a,b)=>b>15?a+b:a+b,0)",
        "[1,2,,39].reduce((a,b)=>a+b,0)",
        "let a=[10,20,0];Object.defineProperty(a,2,{get(){return 12}});a.reduce((x,y)=>x+y,0)",
        "[10,20,12].reduce(function(a){return a+arguments[1]},0)",
        "[10,20,12].reduce(function(a,...args){return a+args[0]},0)",
        "let n=0;[10,20,9].reduce((a,b)=>{n++;return a+b},0)+n",
        "function f(x){if(x>10)return x+1;return x-1} f(40)+f(2)",
    ] {
        let p = compile_script(src).unwrap();
        let mut single = Task::start(&p, 65536).unwrap();
        for cut in 0..512 {
            let mut fast = Task::start(&p, 65536).unwrap();
            let mut fuel = cut;
            assert_eq!(fast.resume(&mut fuel), Progress::Paused, "{src} at {cut}");
            assert_eq!(fuel, 0);
            assert_eq!(fast.position(), single.position(), "{src} at {cut}");
            assert_eq!(fast.call_depth(), single.call_depth(), "{src} at {cut}");
            assert_eq!(
                fast.resume(&mut 2000),
                Progress::Done(Value::Number(42.)),
                "{src} at {cut}"
            );
            if single.resume(&mut 1) != Progress::Paused {
                assert_eq!(single.resume(&mut 0), Progress::Done(Value::Number(42.)));
                break;
            }
            assert!(cut < 511);
        }
    }
}

#[test]
fn dense_pop_matches_resumable_deletion() {
    for source in [
        "let a=[1,2,3];a.pop()+a.pop()+a.pop()+a.length",
        "let a=[{v:6}];a.pop(99).v+a.length",
        "let a=[6];Object.defineProperty(a,'0',{configurable:false});try{a.pop()}catch(e){}a[0]",
        "let a=[6];Object.defineProperty(a,'length',{writable:false});try{a.pop()}catch(e){}a.length===1&&!(0 in a)?6:0",
        "let a=[1];Object.defineProperty(a,'0',{get(){return 6}});a.pop()+a.length",
        "let a=[1];a.pop=()=>5;a.pop()+a.length",
    ] {
        let program = compile_script(source).unwrap();
        let mut reference = None;
        for quantum in [1u64, 4, 5, 128, 100_000] {
            let mut task = Task::start(&program, 65536).unwrap();
            let mut spent = 0;
            loop {
                let mut fuel = quantum;
                let progress = task.resume(&mut fuel);
                spent += quantum - fuel;
                assert!(spent < 100_000);
                if progress == Progress::Paused {
                    assert!(fuel < quantum);
                    continue;
                }
                assert_eq!(progress, Progress::Done(Value::Number(6.)), "{source}");
                assert_eq!(*reference.get_or_insert(spent), spent, "{source}");
                break;
            }
        }
    }
}
