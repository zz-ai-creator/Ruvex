use ruvex_engine::{
    Error, Exception, Feature, Progress, Task, Value, compile_script, evaluate_script,
};

const SPACE: usize = 1 << 18;

#[test]
fn uncaught_values_survive_paused_unwind_and_terminal_collection() {
    for (expr, expected) in [
        ("'4'+'2'", Progress::Raised(Value::String(&[52, 50]))),
        ("{answer:42}", Progress::RaisedObject),
        (
            "1n<<64n",
            Progress::Raised(Value::BigInt {
                negative: false,
                words: &[0, 0, 1],
            }),
        ),
    ] {
        let s = format!("function f(n){{if(n)return f(n-1);throw {expr}}}f(20)");
        let p = compile_script(&s).unwrap();
        let mut t = Task::start(&p, SPACE).unwrap();
        let mut popped = 0;
        for _ in 0..2000 {
            let depth = t.call_depth();
            t.collect().unwrap();
            let step = t.resume(&mut 1);
            let finished = step != Progress::Paused;
            if finished {
                assert_eq!(step, expected);
            }
            let next = t.call_depth();
            assert!(depth.abs_diff(next) <= 1);
            if next < depth {
                popped += 1;
            }
            if finished {
                break;
            }
        }
        assert_eq!(t.call_depth(), 0);
        assert_eq!(popped, 21);
        assert!(t.collect().unwrap().live_entries > 0);
        assert_eq!(t.resume(&mut 0), expected);
        assert_eq!(evaluate_script(&s, 5000, SPACE), Err(Error::Uncaught));
    }
}

#[test]
fn host_failures_do_not_enter_guest_handlers() {
    use ruvex_heap::StorageError;
    let p = compile_script("try{let a=[];throw a}catch{42}finally{throw 42}").unwrap();
    let mut t = Task::with_limits(&p, SPACE, 0).unwrap();
    assert_eq!(t.resume(&mut 5000), Progress::Failed(StorageError::Limit));
    assert_eq!(t.resume(&mut 0), Progress::Failed(StorageError::Limit));
    assert_eq!(
        evaluate_script("try{Function('return 1')}catch(e){42}", 5000, SPACE),
        Err(Error::Unsupported(Feature::ObjectTransfer))
    );
    let s = "function f(){try{return f()}catch(e){return 42}}f()";
    assert_eq!(
        evaluate_script(s, 5000, 1024),
        Err(Error::Storage(StorageError::Limit))
    );
    assert_eq!(evaluate_script(s, 5, SPACE), Err(Error::Exhausted));
}

fn every_word(source: &str) {
    let program = compile_script(source).unwrap_or_else(|e| panic!("{source}: {e:?}"));
    let mut fast = Task::start(&program, SPACE).unwrap();
    let mut fuel = 100_000;
    assert_eq!(
        fast.resume(&mut fuel),
        Progress::Done(Value::Number(42.)),
        "{source}"
    );
    let charged = 100_000 - fuel;
    let mut task = Task::start(&program, SPACE).unwrap();
    task.set_collection_interval(core::num::NonZeroU32::new(1));
    for i in 1..=charged {
        let pc = task.position();
        assert_eq!(task.resume(&mut 0), Progress::Paused);
        assert_eq!(task.position(), pc);
        task.collect().unwrap();
        let mut tick = 1;
        let actual = task.resume(&mut tick);
        assert_eq!(tick, 0);
        if i == charged {
            assert_eq!(actual, Progress::Done(Value::Number(42.)), "{source}");
        } else {
            assert_eq!(actual, Progress::Paused, "{source}: {i}")
        }
    }
    assert_eq!(task.call_depth(), 0);
    assert_eq!(task.resume(&mut 0), Progress::Done(Value::Number(42.)));
}

#[test]
fn loop_cells_are_independent_but_outer_bindings_stay_shared() {
    for s in [
        "let a=[];for(let i=0;i<3;i++)a.push(()=>i);a[0]()*100+a[1]()*40+a[2]()",
        "let n=40;let a=[];for(let i=0;i<2;i++){let j=i; a.push(()=>n+=j++ + i)}a[0]();a[1]()",
        "let a=[];for(let i=0,g=()=>i;i<3;i++){a.push(g);a.push(()=>i)}40+a[2]()+a[5]()",
        "let n=0;for(let i=0;i<3;i++){let f=()=>i; n+=f()}n+39",
        "let a=[];for(let i=0;i<3;a.push(()=>i),++i);a[0]()+a[2]()+38",
        "let f;for(let i=0;(f=()=>i)&&i<3;i++);f()+39",
        "let f;let n=0;while(n++<3){let x=40;f=()=>++x}f();f()",
        "let a=[];for(let i=0;i<2;i++){for(let j=0;j<2;j++){a.push(()=>i*40+j)}}a[1]()+a[3]()",
        "let a=[];for(let i=0;i<2;i++){try{throw i}catch(e){a.push(()=>++e)}}a[0]()*40+a[1]()",
        "let a=[];for(let i=0;i<2;i++){switch(i){case 0:case 1:let x=i;a.push(()=>++x)}}a[0]()*40+a[1]()",
        "let a=[];for(let i=0;i<2;i++){a.push(()=>x);if(!i)continue;let x=2}try{a[0]()}catch(e){e instanceof ReferenceError&&a[1]()+40}",
        "function f(n){let a=[];for(let i=0;i<2;i++)a.push(()=>n+=i);arguments[0]=40;a[1]();return a[1]()}f(0)",
        "function f(n){let a=[];for(let i=0;i<2;i++)a.push(()=>n+=i);a[1]();return arguments[0]+a[0]()}f(20)",
        "let n=0;function g(){return ++n}for(let i=0;i<2;i++){let f=()=>i;g()}g()+39",
        "let a=[];do{const x=a.length;a.push(()=>x)}while(a.length<3);40+a[0]()+a[2]()",
    ] {
        every_word(s)
    }
}

#[test]
fn continue_and_break_resume_after_the_correct_cleanup() {
    for s in [
        "let n=36;for(let i=0;i<3;i++){try{try{continue}finally{n++}}finally{n++}}n",
        "let n=40;for(let i=0;i<4;i++){try{if(!i)continue;break}finally{n++}}n",
        "let n=40;for(let i=0;i<2;i++){try{break}finally{n++;continue}}n",
        "let n=41;do{try{continue}finally{n++;break}}while(true);n",
        "let n=40;for(let i=0;i<2;i++){switch(i){case 0:try{continue}finally{n++}default:break}n++}n",
        "let n=40;switch(42){default:while(1){try{break}finally{n++}}n++;break}n",
        "let n=41;try{for(;;){break}}finally{n++}n",
        "function f(){let n=40;for(let i=0;i<2;i++){try{return 0}finally{n++;continue}}return n}f()",
        "function f(){let n=40;for(let i=0;i<2;i++){try{throw 1}finally{n++;continue}}return n}f()",
        "let a=0;let s='4'+'2';for(let i=0;i<2;i++){a=s;try{continue}finally{s=a}}+a",
        "let a=0;for(let i=0;i<2;i++)try{if(i===1)throw 2;continue}catch(e){a+=e;break}finally{a+=20}a",
    ] {
        every_word(s)
    }
    for src in [
        "continue",
        "switch(0){case 0:continue}",
        "while(0){let f=()=>{continue}}",
    ] {
        assert!(compile_script(src).is_err(), "{src}")
    }
}

#[test]
fn plain_loops_are_register_only_and_back_edges_remain_interruptible() {
    let p = compile_script("let s=0;for(let i=0;i<7;i++)s+=i*2;s").unwrap();
    assert_eq!(p.entry().cells, 0);
    let mut task = Task::with_limits(&p, SPACE, 0).unwrap();
    assert_eq!(task.resume(&mut 10000), Progress::Done(Value::Number(42.)));
    assert_eq!(task.heap_stats().allocations, 0);
    for script in [
        "for(;;);",
        "for(;;){try{continue}finally{}}",
        "do{}while(true)",
        "while(true){}",
    ] {
        let p = compile_script(script).unwrap();
        let mut task = Task::with_limits(&p, SPACE, 0).unwrap();
        for mut budget in [0, 1, 5, 16384, 0, 1] {
            assert_eq!(task.resume(&mut budget), Progress::Paused);
            assert_eq!(budget, 0);
            task.collect().unwrap();
        }
    }
}

#[test]
fn ordinary_instance_tests_read_the_live_prototype_only_once() {
    for s in [
        "function C(){}let c=new C();c instanceof C&&42",
        "function C(){}let c=new C();C.prototype={};!(c instanceof C)&&42",
        "function C(){}let x={__proto__:{__proto__:C.prototype}};x instanceof C&&42",
        "var let={};let instanceof Object&&42",
        "[] instanceof Array && [] instanceof Object && !({__proto__:null} instanceof Object)&&42",
        "try{null.x}catch(e){e instanceof TypeError&&e instanceof Error&&!(e instanceof RangeError)&&42}",
        "function C(){} C.prototype=4;!(0 instanceof C)&&42",
        "function C(){} C.prototype=4;try{({}) instanceof C}catch(e){e instanceof TypeError&&42}",
        "try{null instanceof {}}catch(e){e instanceof TypeError&&42}",
        "let a=()=>0;try{({}) instanceof a}catch(e){e instanceof TypeError&&42}",
        "let n=0;let f=()=>0;let p={};Object.defineProperty(f,'prototype',{get(){n++;return this===f&&p}});let a={__proto__:p};!(0 instanceof f)&&a instanceof f&&n+41",
        "let f=()=>0;Object.defineProperty(f,'prototype',{get(){throw 42}});try{({}) instanceof f}catch(e){e}",
        "let f=()=>0;Object.defineProperty(f,'prototype',{get(){return arguments.length===0&&Object.prototype}});({}) instanceof f&&42",
        "function E(x){if(!(this instanceof E))return new E(x);this.x=x}E(42).x",
        "let a=0; function F(){}function l(){a++;return new F()}function r(){a*=42;return F}l() instanceof r()===true&&a",
    ] {
        every_word(s)
    }
}

#[test]
fn switch_uses_strict_selection_and_ordered_fallthrough() {
    for s in [
        "switch('1'){case 1:0;break;case '1':42;break;default:1}",
        "switch(3){case 1:0;break;default:41;case 2:42}",
        "switch(3){case 1:0;break;default:1;break;case 3:42;break}",
        "switch(0){default:42}",
        "switch(1){case 1:42;case 2:;default:break}",
        "let n=0;switch(++n){case ++n:break;default:n+=39;break;case ++n:break}n",
        "let n=0;switch(1){case ++n:n++;case ++n:n+=40}n",
        "let n=0;switch(1){case 1:switch(2){case 2:n=40;break}n+=2;break}n",
        "let x=1;switch(x){case 1:let x=40;case 2:x+2}",
        "try{switch(2){case 1:let x=0;case 2:x}}catch(e){e instanceof ReferenceError&&42}",
        "let x=1;try{switch(x){case x:let x=2}}catch(e){e instanceof ReferenceError&&42}",
        "function f(v){switch(v){case 'a':case 'b':return 42;default:return 0}}f('b')",
        "let f;switch(1){case 1:let x=40;f=()=>++x;break}f();f()",
        "let n=0;switch('4'+'2'){case '2':break;case '4'+'2':n=42;break;}n",
        "switch(0){case 0:try{42;break}finally{0}default:1}",
        "let n=40;switch(1){default:try{try{break}finally{n++}}finally{n++}n=0}n",
        "let n=40;try{switch(1){default:try{break}finally{n++}}n++}finally{}n",
        "function f(){switch(0){case 0:try{return 1}finally{break}}return 42}f()",
        "function f(){switch(0){case 0:try{break}finally{return 42}}return 0}f()",
        "let n=0;switch(0){default:try{throw 40}catch(e){n=e;break}finally{n+=2}n=0}n",
    ] {
        every_word(s)
    }
    for s in [
        "1;switch(1){}",
        "1;switch(3){case 1:42}",
        "1;switch(2){case 1:42;case 2:break}",
    ] {
        assert_eq!(evaluate_script(s, 5000, SPACE), Ok(Value::Undefined), "{s}");
    }
    for s in [
        "break",
        "switch(1){default:;default:;}",
        "switch(1){case 1:let x;case 2:let x;}",
        "switch(1){case 1:var f=()=>{break}}",
    ] {
        assert!(compile_script(s).is_err(), "{s}");
    }
}

#[test]
fn branch_and_handler_scope() {
    for s in [
        "if(1)if(0)missing;else 42;else 0",
        "let x=0;if(++x){let y=41;x+=y}else x=1;x",
        "if(false) let // asi\nx=42;x",
        "let x=2;if(true){let x=40; x+2;var y=0}",
        "let f;try{throw 40}catch(e){f=()=>++e}f();f()",
        "try{throw 0}catch(x){var x=42;x}",
        "let a={x:42};try{throw a}catch(e){a===e&&e.x}",
        "try{throw 42}catch(e){{let e=0}e}",
        "let s='4'+'2';try{null.x}catch(e){+s}",
        "try{throw -0}catch(e){1/e===-Infinity&&42}",
        "try{throw (21n<<128n)}catch(e){(e>>128n)===21n&&42}",
        "try{throw 1}catch{42}",
    ] {
        every_word(s)
    }
    for s in [
        "1;if(false)42",
        "42;if(true){var x}",
        "1;try{}finally{42}",
        "1;try{throw 42}catch(e){}",
        "1;if(1);else 42",
    ] {
        assert_eq!(evaluate_script(s, 5000, SPACE), Ok(Value::Undefined), "{s}")
    }
}

#[test]
fn pending_finally_and_guest_callbacks() {
    for s in [
        "let n=0;function f(){try{return 40}finally{n+=2}}f()+n",
        "function f(){try{throw 0}finally{return 42}}f()",
        "function f(){try{return 0}finally{throw 42}}try{f()}catch(e){e}",
        "let n=0;function f(){try{try{return 40}finally{n++}}finally{n++}}f()+n",
        "function f(){try{throw 1}catch(e){return 0}finally{return 42}}f()",
        "function f(){try{try{throw 0}finally{return 1}}finally{return 42}}f()",
        "function f(){try{return '4'+'2'}finally{try{throw 0}catch(e){e}}}+f()",
        "let n=0;function f(){try{throw '4'+'0'}finally{n++}}try{f()}catch(e){+e+n+1}",
        "let n=0;let a={get x(){n++;throw '4'+'1'}};try{a.x}catch(e){+e+n}",
        "let n=0;let a={set x(v){n++;throw v}};try{a.x=41}catch(e){e+n}",
        "let n=0;let a={set 0(v){n++;throw v},push:[].push};try{a.push(41)}catch(e){e+n}",
        "let n=0;try{Object.defineProperty({},'x',{get value(){n++;throw 41}})}catch(e){e+n}",
        "function f(n){if(n)return f(n-1);throw {x:'4'+'2'}}try{f(30)}catch(e){+e.x}",
        "function F(){throw 42}try{new F()}catch(e){e}",
    ] {
        every_word(s)
    }
}

#[test]
fn errors_retain_identity_across_finally() {
    for s in [
        "let f=TypeError;TypeError=0;try{null.x}catch(e){e.constructor===f&&42}",
        "try{1n/0n}catch(e){e.name==='RangeError'&&42}",
        "try{let a=missing}catch(e){e.constructor===ReferenceError&&42}",
        "let t=new SyntaxError('x');try{throw t}catch(e){t===e&&e.message==='x'&&42}",
        "try{try{null.x}finally{1}}catch(e){e.constructor===TypeError&&42}",
    ] {
        every_word(s)
    }
    for s in [
        "throw new TypeError('x')",
        "try{null.x}finally{1}",
        "try{null.x}catch(e){throw e}",
    ] {
        assert_eq!(
            evaluate_script(s, 5000, SPACE),
            Err(Error::Thrown(Exception::TypeError))
        );
    }
}

#[test]
fn dynamic_handlers_keep_prewrite_values_through_collection() {
    for src in [
        "let x=42;try{x+=null.y}catch(e){x}",
        "let x=42;let a={get y(){throw 10}};try{x+=a.y}catch(e){x}",
        "let x=42;function fail(){throw 1}try{x+=fail()}catch(e){x}",
        "let x='4'+'2';try{x+=null.y}catch(e){+x}",
        "let a={x:42};try{a=null.x}catch(e){a.x}",
        "let x=0;try{try{throw 1}catch(e){x+=e;throw {v:40}}finally{x++}}catch(e){x+e.v}",
        "let x=0;try{try{throw 41}finally{x++}}catch(e){x+e}",
        "let x=0;try{try{throw 0}catch{}finally{throw 42}}catch(e){e}",
        "let x=0;try{try{throw 1}catch(e){x=e}finally{null.x}}catch(e){x+41}",
        "let a={x:42};try{throw a}catch(e){e===a?e.x:-1}",
        "let x=40;try{throw '4'+'2'}catch(e){x=+e}finally{x+=0}x",
        "function f(x){try{try{return x}finally{throw x}}catch(e){return e}}f(42)",
        "function f(x){try{if(x)return 42;throw 0}finally{if(!x)return 0}}f(1)",
        "let x=0;for(let i=0;i<7;i++){try{if(i===2)continue;x+=7}finally{x+=0}}x",
        "let x=0;while(true){try{try{throw 4}catch(e){x+=e;break}}finally{x+=38}}x",
        "let x=0;switch(3){default:try{throw 2}catch(e){x+=e}case 4:x+=40}x",
    ] {
        every_word(src)
    }
}

#[test]
fn an_infinite_loop_can_always_be_paused() {
    for src in [
        "for(;;){}",
        "while(true){if(false)break}",
        "for(;;){try{}finally{continue}}",
    ] {
        let p = compile_script(src).unwrap();
        let mut t = Task::start(&p, SPACE).unwrap();
        for _ in 0..64 {
            let mut fuel = 137;
            assert_eq!(t.resume(&mut fuel), Progress::Paused, "{src}");
            assert_eq!(fuel, 0);
            t.collect().unwrap();
        }
    }
}

#[test]
fn cleanup_routes_only_reachable_completion_kinds() {
    for src in [
        "try{42}finally{12}",
        "try{try{throw false}finally{1}}catch(e){e===false&&42}",
        "try{try{throw null}finally{1}}catch(e){e===null&&42}",
        "try{try{throw undefined}finally{1}}catch(e){e===undefined&&42}",
        "let i=0;try{try{throw 41}catch(e){throw e}finally{i++}}catch(e){i+e}",
        "let i=0;while(true){try{try{break}finally{i++}}finally{i+=41}}i",
        "let i=0;for(let j=0;j<2;j++){try{try{continue}finally{i++}}finally{i+=20}}i",
        "let i=0;function f(){try{try{1}finally{return 41}}finally{i++}}f()+i",
        "let i=0;function f(){try{return 41}finally{try{1}finally{i++}}}f()+i",
        "let i=0;try{try{throw 41}finally{try{throw 1}catch(e){i=e}}}catch(e){i+e}",
    ] {
        every_word(src)
    }
}

#[test]
fn void_observes_get_value_then_returns_undefined() {
    for src in [
        "let n=41;void n++;n",
        "let k=0;let a={get x(){k++;return 90}};void a.x===undefined?k+41:0",
        "let x=0;try{void noSuchName}catch(e){if(e instanceof ReferenceError)x=42}x",
        "let x=0;try{void late;let late=0}catch(e){if(e instanceof ReferenceError)x=42}x",
        "let n=0;function f(){throw 42}try{void f()}catch(e){n=e}n",
        "function f(undefined){return void 3}typeof f(7)==='undefined'?42:0",
        "let n=0;void ({valueOf(){n++}});n===0?42:0",
        "void 0===undefined&&(void 2 ?? 42)",
        "let gen=function*(){return void (yield 10)};let g=gen();g.next();g.next(42).value===undefined?42:0",
    ] {
        assert_eq!(
            evaluate_script(src, 20_000, SPACE),
            Ok(Value::Number(42.)),
            "{src}"
        );
    }
    assert!(compile_script("void 3 ** 2").is_err());
}

#[test]
fn debugger_preserves_empty_completion_and_statement_boundaries() {
    for source in [
        "42;debugger;",
        "let x=42; if(true)debugger;else x=0;x",
        "debugger\n(42)",
        "function f(){debugger;return 42} f()",
        "debugger; 'use strict'; with({n:42}) n",
        "eval('42;debugger;')",
    ] {
        assert_eq!(
            evaluate_script(source, 5000, SPACE),
            Ok(Value::Number(42.)),
            "{source}"
        );
    }
}

#[test]
fn nullish_checks_preserve_receivers_effects_and_resume_points() {
    for src in [
        "let a=null,n=0; a?.[++n]?.(++n);(a??42)+n",
        "let a={n:42,f(){return this.n}};a?.f?.()",
        "let a={get x(){throw 1}};let b=null;delete b?.[a.x]?42:0",
        "let a=0,n=42;a??=--n;n",
        "function f(undefined){return undefined??0}f(42)",
        "let n=40;let a=(++n,undefined)??++n;a",
        "let n=40;null??undefined??(n+=2)??++n;n",
        "let n=41;let x=void ++n??n;x",
        "let o={undefined:42};with(o){undefined??0}",
        "let a={valueOf(){throw 1},[Symbol.toPrimitive](){throw 2}};(a??0)===a&&42",
        "let it={next(){return {value:42}},return:null,[Symbol.iterator](){return this}};let [x]=it;x",
        "let n=42;try{let {[--n]:x}=undefined}catch(e){if(!(e instanceof TypeError))throw e}n",
    ] {
        every_word(src);
    }
}

#[test]
fn literal_loop_bounds_are_loaded_once_and_survive_resumption() {
    use ruvex_bytecode::Op;
    for condition in ["i<43", "43>i", "i!==43", "43!==i"] {
        let source = format!("function f(){{let i=0;while({condition})i++;return i-1}}f()");
        let p = compile_script(&source).unwrap();
        let loads = (0..p.words().len())
            .filter_map(|pc| p.at(pc))
            .filter(|d| d.op == Op::Constant && p.constant(d.bc()) == Some(43.0))
            .count();
        assert_eq!(loads, 1, "{source}");
        let mut task = Task::start(&p, SPACE).unwrap();
        for _ in 0..1000 {
            match task.resume(&mut 1) {
                Progress::Paused => task.collect().unwrap(),
                Progress::Done(Value::Number(42.)) => break,
                other => panic!("{source}: {other:?}"),
            };
        }
        assert_eq!(task.resume(&mut 0), Progress::Done(Value::Number(42.)));
    }
}

#[test]
fn literal_loop_bounds_preserve_nested_and_observable_tests() {
    for source in [
        "function f(){let n=0;for(let i=0;i<6;i++)for(let j=0;j<7;j++)n++;return n}f()",
        "function f(){let a=[];for(let i=0;i<43;i++)a[i]=i;return a[42]}f()",
        "function f(){let i=0,n=0;while(i<8){i++;if(i===3)continue;n+=i}while(i<17)i++;return n+i-8}f()",
        "function f(){let n=0,x={valueOf(){return n++}};while(x<41){}return n}f()",
        "function f(){let i=0;while(i>0)i++;return 42-i}f()",
    ] {
        let p = compile_script(source).unwrap();
        let mut task = Task::start(&p, SPACE).unwrap();
        assert_eq!(
            task.resume(&mut 10000),
            Progress::Done(Value::Number(42.)),
            "{source}"
        );
    }
}

#[test]
fn scalar_loops_preserve_strict_equality_and_resume_on_type_changes() {
    for (body, expected) in [
        ("x=!x; s+=x===true?1:0", 48.),
        ("x=i&1?null:undefined; s+=x===null?1:0", 48.),
        ("x=i<48?false:'text'; s+=!x?1:0", 48.),
        ("x=i<48?undefined:0; s+=x!==undefined?1:0", 48.),
        ("x=i<48?null:3; s+=x??1", 192.),
        ("x=i<48?0/0:-0; s+=!x?1:0", 96.),
    ] {
        let src =
            format!("(function(){{let x=false,s=0;for(let i=0;i<96;i++){{{body}}}return s}})()");
        let program = compile_script(&src).unwrap();
        let mut reference = None;
        for quantum in [1u64, 129, 257, 100_000] {
            let mut task = Task::start(&program, SPACE).unwrap();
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
                assert_eq!(progress, Progress::Done(Value::Number(expected)), "{src}");
                assert_eq!(*reference.get_or_insert(spent), spent, "{src}");
                break;
            }
        }
    }
}
