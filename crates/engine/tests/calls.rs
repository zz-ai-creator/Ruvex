use ruvex_engine::{Error, Exception, Progress, Task, Value, compile_script, evaluate_script};
fn execute(s: &str) -> Result<Value, Error> {
    evaluate_script(s, 1_000_000, 65536)
}

#[test]
fn suspended_getter_setter_and_spread_do_not_replay() {
    for s in [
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
            assert_eq!(t.collect().unwrap().live_entries, 0);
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
