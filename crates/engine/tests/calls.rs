use ruvex_engine::{Error, Exception, Progress, Task, Value, compile_script, evaluate_script};
fn execute(s: &str) -> Result<Value, Error> {
    evaluate_script(s, 1_000_000, 65536)
}

#[test]
fn suspended_getter_setter_and_spread_do_not_replay() {
    for s in [
        "class A{constructor(x,y){this.v=new.target===B?x+y:0}}class B extends A{}new B(10,32).v",
        "class A{constructor(x){this.v=x}}class B extends A{constructor(){super(41);this.v++}}new B().v",
        "function f(x){return arguments.length+x+arguments[1]}f(10,30)",
        "function C(v){this.x=v} C.prototype.y=2;let a=new C(40);a.constructor===C && a.x+a.y",
        "function C(){this.x=42;return 1}let o=new C();o.x",
        "function C(){this.x=0;return {x:42}}let o=new C();o.x",
        "let o={x:42,f(){return ()=>()=>this.x}};let g=o.f();o.f=g;g()()",
        "let o={x:42,f(){return ()=>this.x}};let p={x:1,g:o.f()};p.g()",
        "let f=()=>this;let p={f};p.f()===this&&42",
        "'use strict';function f(){return ()=>this}f()()===undefined&&42",
        "function f(a){arguments[0]=42;return a}f(1)",
        "function f(a){a=42;return arguments[0]}f(1)",
        "function f(a){'use strict';a=0;return arguments[0]}f(42)",
        "function f(a=0){arguments[0]=1;return a}f(42)",
        "function f(a){delete arguments[0];arguments[0]=0;return a}f(42)",
        "function f(a){a=0;return !('0' in arguments)&&42}f()",
        "function f(a,a){a=1;return arguments[0]+arguments[1]}f(41,0)",
        "function f(a,a){a=1;return arguments[0]}f(42)",
        "function f(a){return {args:arguments,get:()=>a}}let p=f(1);p.args[0]={x:42};p.get().x",
        "function f(a){return {args:arguments,set:v=>a=v}}let p=f(1);p.set('4'+'2');+p.args[0]",
        "function f(){return ()=>arguments[1].x}f(1,{x:42})()",
        "function f(a){a=40;return {...arguments}}let o=f(0,2);o[0]+o[1]",
        "function f(){return arguments.callee===f&&arguments.length+arguments[2]}f(0,0,39)",
        "function f(a,b=arguments[0]){return a+b}f(21)",
        "function f(a,b=a+1){return b+f.length}f(40)",
        "let x=42;function f(a=x){var x=1;return a}f()",
        "function f(arguments){return arguments}f(42)",
        "let o={set x(v){this.z=arguments[0]},get x(){return this.z+arguments.length}};o.x=42;o.x",
        "function F(a){this.x=arguments[0]}let o=new F(42);o.x",
        "let i=0;let a={get x(){i++;return 40},set x(v){i+=v;return 99}};a.x++;i",
        "let i=0;let a={get x(){i++;delete this.y;this.z=0;return 41},y:1};let b={...a};!('z'in b)&&!('y'in b)&&b.x+i",
        "let a={get x(){return '2'+'1'}}; let p={get y(){let b={...a};return b.x*2}}; ({...p}).y",
        "let i=0;let a={get f(){++i;return function(){return this.x}},x:41}; a.f(a.f=0)+i",
        "let p={set x(v){this.y=v},get x(){return this.y}};let o={__proto__:p};o.x=42;o.x",
        "let a={get ['t'+'x'](){return 42}};a.tx",
        "let a={get x(){this.y=42;return 5},y:6};let o={...a};o.y",
        "let i=0;let p={get x(){i++;return '4'+'2'}};let a={...p};i===1&&+a.x",
        "let i=0;let a={get x(){return i+1},set x(v){i=v}};a.x+=41;i",
        "let a={get x(){return 9},x:42};a.x",
        "function g(x){return function(y){return function(z){return x+y+z}}}g(20)(20)(2)",
        "let a=40;{let a=0;let f=()=>++a; f(); f();} a+2",
        "function outer(x){let o={inc(){return ++x},dec(){return --x}};return o}let a=outer(41);a.inc();a.dec();a.inc()",
        "function f(x){let a='ab'+'cd';return x?f(x-1)+a.length:2}f(10)",
        "let f; {let n=41; f=()=>++n} f()",
        "let a=42; let f=()=>{let b=0;return a+b};f()",
        "(function(){function g(m){return x=>m*x}let a=g(3),b=g(4);a(1);b(1);return a(6)+b(6)})()",
        "(function(){let m=1;let f=x=>m*x;f(7);m=6;return f(7)})()",
        "(function(){let n=40;let f=()=>++n;f();return f()})()",
        "(function(){let n=21;let f=()=>n;f();n={valueOf(){return 42}};return +f()})()",
        "let k=0;let a={f(v){return this.x+v},x:40};a[(++k)&&'f'](k++)+1",
    ] {
        let p = compile_script(s).unwrap_or_else(|e| panic!("{s}: {e:?}"));
        assert_eq!(execute(s), Ok(Value::Number(42.)), "{s}");
        let mut t = Task::start(&p, 65536).unwrap();
        t.set_collection_interval(core::num::NonZeroU32::new(1));
        for i in 0..2000 {
            let pc = t.position();
            assert_eq!(t.resume(&mut 0), Progress::Paused);
            assert_eq!(pc, t.position());
            t.collect().unwrap();
            let r = t.resume(&mut 1);
            if r == Progress::Paused {
                assert_ne!(i, 1999);
                continue;
            }
            assert_eq!(r, Progress::Done(Value::Number(42.)), "{s}");
            assert_eq!(t.collect().unwrap().live_entries, 0, "{s}");
            break;
        }
    }
}

#[test]
fn binding_and_call_errors_keep_their_order() {
    for (s, e) in [
        (
            "function f(){return a}f();let a=1",
            Exception::ReferenceError,
        ),
        (
            "function f(a=b,b=0){return a}f()",
            Exception::ReferenceError,
        ),
        (
            "function f(){'use strict';return arguments.callee}f()",
            Exception::TypeError,
        ),
        (
            "function f(a=0){arguments.callee=1}f()",
            Exception::TypeError,
        ),
        ("let f=()=>42;new f()", Exception::TypeError),
        ("let f=()=>42;new f(missing)", Exception::ReferenceError),
        ("let o={f(){}};new o.f()", Exception::TypeError),
        ("const a=0;function f(){a=2}f()", Exception::TypeError),
        ("function f(){a=2}f();const a=1", Exception::ReferenceError),
        (
            "let o={get x(){return missing}};o.x(1n/0n)",
            Exception::ReferenceError,
        ),
        ("let o={x:0};o.x(1n/0n)", Exception::RangeError),
        (
            "'use strict';let o={get x(){return 0}};o.x=1",
            Exception::TypeError,
        ),
        ("let f=()=>a;f();let a", Exception::ReferenceError),
        (
            "let a={get x(){return 0n/0n}};({...a})",
            Exception::RangeError,
        ),
    ] {
        assert_eq!(execute(s), Err(Error::Thrown(e)), "{s}")
    }
    for s in [
        "'use strict';function f(x,x){}",
        "function f(a){const a=3}",
        "({get x(a){}})",
        "({set x(){}})",
        "({f(x,x){}})",
    ] {
        assert!(matches!(execute(s), Err(Error::Compile(_))), "{s}");
    }
}
#[test]
fn deep_source_and_argument_windows_are_bounded() {
    let nested = "(function(){".repeat(40) + &"})()".repeat(40);
    assert_eq!(execute(&nested), Ok(Value::Undefined));
    let invalid = "function f(){".repeat(1000) + &"}".repeat(1000);
    assert!(matches!(execute(&invalid), Err(Error::Compile(_))));
    let many = format!("function f(x){{return x}}f({}42)", "0,".repeat(256));
    assert!(matches!(execute(&many), Err(Error::Compile(_))));
}

#[path = "support/stepped.rs"]
mod stepped;

#[test]
fn captured_callbacks_recheck_cells_and_initialization() {
    stepped::check(
        "(function(){let n=3;let f=(a,b)=>a+b*n;let v=[1,2,3,1];v.reduce(f,0);n=6;return v.reduce(f,0)})()",
    );
    stepped::check(
        "(function(){let n=40;let f=x=>x?n:m;f(true);try{f(false)}catch(e){return e instanceof ReferenceError&&42}let m=0})()",
    );
    fn retained(src: &str) -> usize {
        let p = compile_script(src).unwrap();
        let mut task = Task::start(&p, 1 << 18).unwrap();
        assert_eq!(task.resume(&mut 20_000), Progress::Done(Value::Number(42.)));
        task.collect().unwrap().live_entries
    }
    assert_eq!(
        retained(
            "(function(){let n=3;let f=(a,b)=>a+b*n;let v=[1,2,3,1];v.reduce(f,0);n=6;return v.reduce(f,0)})()"
        ),
        retained("(function(){let v=[1,2,3,1];return v.reduce((a,b)=>a+b*6,0)})()")
    );
}

#[test]
fn closure_stores_commit_once_at_every_fuel_cut() {
    for src in [
        "(function(){let n=38;function inc(){return n++}inc();inc();let x=inc();return x+n-39})()",
        "(function(){let n=0;function add(x){return n+=x}add(10);add(11);return add(21)})()",
        "(function(){let n=0,m=0;function f(){n++;return m+=n}f();f();f();return n*12+m})()",
        "(function(){let n=0;function f(x){return x?n+=2:n+=3}f(true);f(false);return f(true)*6})()",
        "(function(){let n=2,f=(a,b)=>a+b*n,v=[1,1,1,1,1];v.reduce(f,0);Object.defineProperty(v,1,{get(){n=10;return 1}});return v.reduce(f,0)})()",
        "(function(){let n=0,f=(a,b)=>n+=b;[10,11,21].reduce(f,0);return n})()",
    ] {
        let p = compile_script(src).unwrap();
        let mut task = Task::start(&p, 1 << 18).unwrap();
        let mut remaining = 20000;
        let expected = Progress::Done(Value::Number(42.));
        assert_eq!(task.resume(&mut remaining), expected, "{src}");
        let cost = 20000 - remaining;
        for cut in 0..cost {
            let mut t = Task::start(&p, 1 << 18).unwrap();
            let mut first = cut;
            assert_eq!(t.resume(&mut first), Progress::Paused, "{src} at {cut}");
            assert_eq!(first, 0);
            let mut rest = cost - cut;
            assert_eq!(t.resume(&mut rest), expected, "{src} at {cut}");
            assert_eq!(rest, 0);
        }
        stepped::check(src);
    }
}

#[test]
fn borrowed_arguments_never_expose_caller_temporaries() {
    for src in [
        "(function(f){return f(41,1)})(function(x,y){return x+y})",
        "(function(f){return f(42,99)})(function(x){return x})",
        "(function(f){return f(7)===undefined?42:0})(function(x,y){return y})",
        "(function(f){let n=f(1);return n!==n?42:0})(function(x,y){return x+y})",
        "(function(f){let x=41;return f(x)+x-41})(function(x){return ++x})",
        "(function(f){let n=0;let x={valueOf(){n++;return 40}};return f(x,1)+n})(function(x,y){return x+y})",
    ] {
        stepped::check(src);
    }
}

#[test]
fn native_arguments_and_callbacks_survive_each_fuel_cut() {
    for src in [
        "Math.abs(-21)+Number(21)",
        "'*'.charCodeAt(0)",
        "[0,1,2,3].map(Boolean).filter(Boolean).length+39",
        "[1,0.5,3,NaN].filter(Number.isInteger).length+40",
        "let o={};Object.defineProperty(o,'ok',{get:Boolean});!o.ok&&42",
        "new Uint16Array(21).byteLength",
        "let v=new Uint8Array(new ArrayBuffer(64),42);v['byte'+'Offset']",
        "Reflect.get(new DataView(new ArrayBuffer(42)),'byteLength')",
    ] {
        stepped::check(src);
    }
}

#[test]
fn restored_callers_preserve_continuations_and_roots() {
    for src in [
        "let n=0;function fail(x){n++;throw x}function f(a){try{fail(a)}catch(e){return e.v+n}}f({v:41})",
        "let n=0;let o={get x(){n++;throw 41}};function f(){try{return o.x}catch(e){return n+e}}f()",
        "function f(a,b){return arguments.length+a+b}function g(...args){return f(...args)+1}g(19,20)",
        "let m=0;function bad(){throw 1}function f(x){try{bad()}finally{m+=x}}try{f(41)}catch(e){m+=e}m",
        "let n=0;class A{constructor(v){n++;this.v=v}}class B extends A{constructor(v){super(v);return 1}}try{new B(0)}catch(e){if(e instanceof TypeError)n+=41}n",
        "let n=0;function f(){try{[1,2].map(v=>{n++;throw v})}catch(e){return n+e+40}}f()",
    ] {
        stepped::check(src);
    }
}

#[test]
fn callback_snapshot_survives_redirect_and_collection() {
    for src in [
        "function f(x){return arguments[2][arguments[1]]+arguments.length} [39].map(f.bind(null))[0]",
        "function f(k,x){return arguments[3][arguments[2]]+k} [40].map(f.bind(null,2))[0]",
        "function f(x){return [1].map(Number)[0]+arguments[0].v} [{v:41}].map(f)[0]",
    ] {
        stepped::check(src);
    }
}
