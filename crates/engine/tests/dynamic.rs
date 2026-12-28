#[path = "support/stepped.rs"]
mod stepped;
#[test]
fn constructed_functions() {
    for src in [
        "Function('x','return x+1')(41)",
        "new Function('return 42')()",
        "let a=40;function f(){let a=1;return Function('return a+2')()}f()",
        "let f=Function('a,b','return a+b');f.name==='anonymous'&&f.length===2&&f(40,2)",
        "let f=Function('return function(x){return x+2}');f()(40)",
        "let f=Function('return {foo:42}.foo');f()",
        "let f=Function('return 42n');f()===42n&&42",
        "let f=Function('return /ab/.test(\"ab\")');f()&&42",
        "let a=Function('return 41');let b=Function('return 1');a()+b()",
        "let n=0;try{Function('a','a','\"use strict\";return a')}catch(e){if(e instanceof SyntaxError)n=42}n",
        "let x='';let f=Function({toString(){x+='a';return 'v'}},{toString(){x+='b';return 'return v'}});x==='ab'&&f(42)",
        "let f=Function('throw 42');try{f()}catch(e){e}",
    ] {
        stepped::check(src)
    }
}

#[test]
fn dynamic_boundaries() {
    for src in [
        "let f=Function('x','return x');f.toString()==='function anonymous(x\\n) {\\nreturn x\\n}'&&42",
        "let x=40;function g(){let x=1;return (function(){}).constructor('return 2')()+x}g()===3&&x+2",
        "let f=Function('return typeof anonymous');f()==='undefined'&&42",
        "let f=Function('x','return function(){return x}');let g=f(42);Function('return 9')();g()",
        "let f=Function('return function*(){yield 42}')();let g=f();Function('return 7')();g.next().value",
        "let f=Function('x','try{throw x}catch(e){return e+1}');f(41)",
        "let n=0;try{Function('a) { /*','*/ return 42')}catch(e){if(e instanceof SyntaxError)n=42}n",
        "let f=Function('return Function(\"return 42\")()');f()",
        "let a=Function('return \"left\"');let b=Function('return \"right\"');a()+b()==='leftright'&&42",
    ] {
        stepped::check(src)
    }
}

#[test]
fn publication_is_private_and_bounded() {
    use ruvex_engine::{Progress, Task, Value, compile_script};
    let program = compile_script("try{Function('return 42')()}catch(e){0}").unwrap();
    let mut limited = Task::start(&program, 1 << 18).unwrap();
    limited.restrict_dynamic_code(32);
    limited.restrict_dynamic_code(64);
    assert_eq!(
        limited.resume(&mut 20000),
        Progress::Failed(ruvex_heap::StorageError::Limit)
    );
    assert_eq!(limited.remaining_dynamic_code(), 32);
    let mut independent = Task::start(&program, 1 << 18).unwrap();
    let before = independent.remaining_dynamic_code();
    assert_eq!(
        independent.resume(&mut 20000),
        Progress::Done(Value::Number(42.))
    );
    assert!(independent.remaining_dynamic_code() < before);
}
#[test]
fn narrow_literal_uses_local_pool() {
    let mut source = String::from("let o={};");
    for i in 0..300 {
        source.push_str(&format!("o['key{i}']={i};"));
    }
    source.push_str("let f=Function('return {answer:42}.answer');f()");
    stepped::check(&source);
}

#[test]
fn generator_and_async_constructors() {
    for src in [
        "let G=(function*(){}).constructor;let f=G('a','yield a');f(42).next().value",
        "let G=(function*(){}).constructor;let f=new G('yield 42');f instanceof G&&f().next().value",
        "let A=(async function(){}).constructor;let f=A('return 42');f instanceof A&&f() instanceof Promise&&42",
        "let A=(async function*(){}).constructor;let f=A('yield 42');f instanceof A&&f().next() instanceof Promise&&42",
        "let A=(async function(){}).constructor;A('return 42').toString()==='async function anonymous(\\n) {\\nreturn 42\\n}'&&42",
        "let G=(function*(){}).constructor;let n=0;try{new (G(''))()}catch(e){if(e instanceof TypeError)n=42}n",
        "let A=(async function*(){}).constructor;let n=0;try{A('x=await 1','yield 1')}catch(e){if(e instanceof SyntaxError)n=42}n",
    ] {
        stepped::check(src)
    }
}
#[test]
fn prototype_getter_does_not_recompile() {
    use ruvex_engine::{Progress, Task, Value, compile_script};
    let src = "let n=0;let T=Function.bind(null);let p={};Object.defineProperty(T,'prototype',{get(){n++;return p}});let f=Reflect.construct(Function,['return 42'],T);n===1&&Object.getPrototypeOf(f)===p&&f()";
    stepped::check(src);
    stepped::check(
        "let T=Function.bind(null);let g;Object.defineProperty(T,'prototype',{get(){g=Function('return 2');return {}}});let f=Reflect.construct(Function,['return 40'],T);f()+g()",
    );
    stepped::check(
        "let T=Function.bind(null);Object.defineProperty(T,'prototype',{get(){throw 42}});let v;try{Reflect.construct(Function,['return 0'],T)}catch(e){v=e}v",
    );
    stepped::check(
        "let T=Function.bind(null);Object.defineProperty(T,'prototype',{get(){throw 1}});let v;try{Reflect.construct(Function,['return )'],T)}catch(e){if(e instanceof SyntaxError)v=42}v",
    );
    let program = compile_script(src).unwrap();
    let mut task = Task::start(&program, 1 << 18).unwrap();
    task.set_integer_work(31);
    assert_eq!(task.resume(&mut 20000), Progress::Done(Value::Number(42.)));
}
#[test]
fn indirect_evaluation() {
    for src in [
        "let e=eval;let n=0;try{e('var a;function NaN(){};var b')}catch(x){if(x instanceof TypeError)n=42}typeof a==='undefined'&&typeof b==='undefined'&&n",
        "let e=eval;e('let NaN=42;NaN')",
        "let e=eval;e('\"use strict\";var Infinity=42;Infinity')",
        "eval('42')",
        "let x=40;eval('x+=2');x",
        "eval('var a=42');a",
        "eval('let a=42;a')",
        "eval('function f(){return 42}');f()",
        "(0,eval)('6*7')",
        "let e=eval;e('40+2')",
        "let x=42;function f(){let x=0;return (0,eval)('x')}f()",
        "let e=eval;e('let x=40;x+2')",
        "let e=eval;e('var x=42');x",
        "let e=eval;e('var x=42');delete globalThis.x&&typeof x==='undefined'&&42",
        "let e=eval;var x=42;e('var x');!(delete globalThis.x)&&x",
        "let e=eval;e('let x=1');typeof x==='undefined'&&42",
        "let e=eval;e('\"use strict\";var x=1');typeof x==='undefined'&&42",
        "let e=eval;e('let x=40;()=>x+2')()",
        "let e=eval;e('this')===globalThis&&42",
        "let e=eval;let n=0;try{e('return 42')}catch(x){if(x instanceof SyntaxError)n=42}n",
        "let e=eval;let n=0;try{e('throw 42')}catch(x){n=x}n",
        "eval.call(null,'42')",
        "eval?.('42')",
        "let e=eval;e('')===undefined&&42",
        "let e=eval;e('42;var y')",
        "let e=eval;e('function f(){return 42}');f()",
        "function f(eval){return eval(42)}f(x=>x)",
        "function f(eval){return eval(...[42])}f(x=>x)",
    ] {
        stepped::check(src)
    }
}

#[test]
fn evaluation_shares_the_task_code_limit() {
    use ruvex_engine::{Progress, Task, Value, compile_script};
    for src in ["eval('42')", "let e=eval;e('42')", "eval.call(null,'42')"] {
        let p = compile_script(src).unwrap();
        let mut restricted = Task::start(&p, 1 << 18).unwrap();
        restricted.restrict_dynamic_code(0);
        assert_eq!(
            restricted.resume(&mut 20000),
            Progress::Failed(ruvex_heap::StorageError::Limit)
        );
        let mut allowed = Task::start(&p, 1 << 18).unwrap();
        let before = allowed.remaining_dynamic_code();
        assert_eq!(
            allowed.resume(&mut 20000),
            Progress::Done(Value::Number(42.))
        );
        assert!(allowed.remaining_dynamic_code() < before);
    }
}

#[test]
fn strict_script_evaluation() {
    for src in [
        "'use strict';eval('42')",
        "'use strict';eval('var x=1');typeof x==='undefined'&&42",
        "'use strict';eval(...['var x=1']);typeof x==='undefined'&&42",
        "'use strict';let x=0;eval('x=42');x",
        "'use strict';eval('this')===globalThis&&42",
        "'use strict';eval('function f(){return this}; f()')===undefined&&42",
        "'use strict';eval('let x=42;()=>x')()",
        "'use strict';(0,eval)('var x=42');x",
        "'use strict';eval?.('var x=42');x",
        "'use strict';eval.call(null,'var x=42');x",
        "'use strict';eval('function f(){}');typeof f==='undefined'&&42",
        "'use strict';eval('var x=40; x+2')",
    ] {
        stepped::check(src)
    }
}

#[test]
fn strict_block_evaluation() {
    for src in [
        "'use strict';let n=0;try{eval('with({}){}')}catch(e){if(e instanceof SyntaxError)n=42}n",
        "'use strict';let n=0;try{eval('unbound=1')}catch(e){if(e instanceof ReferenceError)n=42}n",
        "'use strict';let n=0;try{eval('var eval=1')}catch(e){if(e instanceof SyntaxError)n=42}n",
        "'use strict';eval('eval(\"var x=1\")');typeof x==='undefined'&&42",
        "'use strict';let n=0;try{eval('010')}catch(e){if(e instanceof SyntaxError)n=42}n",
    ] {
        stepped::check(src)
    }
}

#[test]
fn local_evaluation() {
    for src in [
        "function f(){let x=40;return eval('x+2')}f()",
        "function f(x){eval('x+=2');return x}f(40)",
        "function f(){let x=0;let g=()=>x;eval('x=42');return g()}f()",
        "function f(){let x=40;let inc=eval('()=>++x');inc();return inc()}f()",
        "function f(){let x=42;return function(){return eval('x')}}f()()",
        "let x=1;{let x=40;eval('x+=2');if(x!==42)throw 1}x+41",
        "function f(){'use strict';let x=42;eval('var x=0');return x}f()",
        "function f(){const x=1;try{eval('x=2')}catch(e){if(e instanceof TypeError)return 42}}f()",
        "function f(){try{eval('x')}catch(e){if(e instanceof ReferenceError)return 42}let x}f()",
        "function f(x){return eval(...['x'])}f(42)",
        "function f(){let x=40;return eval('let y=2;x+y')}f()",
        "function f(){let x=42;return eval('eval(\"x\")')}f()",
    ] {
        stepped::check(src)
    }
}

#[test]
fn evaluation_receiver() {
    for src in [
        "function f(){return eval('this.x')}f.call({x:42})",
        "function f(){return eval('()=>this.x')}f.call({x:42})()",
        "function f(){'use strict';return eval('this')}f.call(42)",
        "function f(){return (()=>eval('this.x'))()}f.call({x:42})",
        "function f(){return eval('arguments[0]')}f(42)",
        "function f(x){eval('arguments[0]=42');return x}f(1)",
        "function f(x){'use strict';eval('arguments[0]=0');return x}f(42)",
        "function f(x){return (()=>eval('arguments[0]'))()}f(42)",
        "function f(eval){return eval(...[42])}f(function(){return arguments[0]})",
        "function f(eval){return eval(42)}f(function(){return arguments[0]})",
    ] {
        stepped::check(src)
    }
}

#[test]
fn eval_syntax_context() {
    for src in [
        "function f(){return eval('new.target')} f()===undefined&&42",
        "function F(){this.x=eval('new.target')}new F().x===F&&42",
        "function F(){this.x=(()=>eval('new.target'))()}new F().x===F&&42",
        "let o={__proto__:{x:42},f(){return eval('super.x')}};o.f()",
        "let o={__proto__:{x:42},f(){return (()=>eval('super.x'))()}};o.f()",
        "class A{get x(){return 42}}class B extends A{y=eval('super.x')}new B().y",
        "class A{get x(){return 42}}class B extends A{y=(()=>eval('super.x'))()}new B().y",
        "class A{x=eval('new.target')}new A().x===undefined&&42",
        "class A{x=(()=>eval('new.target'))()}new A().x===undefined&&42",
        "let n=0;class A{x=eval('n=1;arguments')}try{new A()}catch(e){if(n===0&&e instanceof SyntaxError)n=42}n",
        "let n=0;class A{x=(()=>eval('arguments'))()}try{new A()}catch(e){if(e instanceof SyntaxError)n=42}n",
        "let f=function g(){'use strict';try{eval('g=0')}catch(e){if(e instanceof TypeError)return 42}};f()",
    ] {
        stepped::check(src)
    }
}

#[test]
fn private_evaluation() {
    for src in [
        "class A{static #x=42;static f(){return eval('this.#x')}}A.f()",
        "class A{static #x=40;static f(){return eval('this.#x+=2')}}A.f()",
        "class A{#x=42;f(){return eval('this.#x')}}new A().f()",
        "class A{#x=42;f(){return eval('()=>this.#x')}}new A().f()()",
        "class A{#x=42;f(){try{(0,eval)('this.#x')}catch(e){if(e instanceof SyntaxError)return 42}}}new A().f()",
        "class A{#x=42}let n=0;try{eval('new A().#x')}catch(e){if(e instanceof SyntaxError)n=42}n",
    ] {
        stepped::check(src)
    }
}

#[test]
fn eval_function_name() {
    for src in [
        "let f=function g(){eval('g=0');return g===f&&42};f()",
        "let f=function g(){return eval('g=0;g')===f&&42};f()",
        "let f=function g(){return eval('()=>{g=0;return g}')};f()()===f&&42",
        "let f=function g(){try{eval('\"use strict\";g=0')}catch(e){if(e instanceof TypeError)return 42}};f()",
        "let f=function g(){const x=1;try{eval('x=0')}catch(e){if(e instanceof TypeError)return 42}};f()",
    ] {
        stepped::check(src)
    }
}

#[test]
fn eval_declaration_scope() {
    for src in [
        "function f(p=eval('var arguments=1')){}let n=0;try{f()}catch(e){if(e instanceof SyntaxError)n=42}n",
        "function f(x=eval('var y'),y=1){}let n=0;try{f()}catch(e){if(e instanceof SyntaxError)n=42}n",
        "function f(x=eval('var arguments')){let arguments}let n=0;try{f()}catch(e){if(e instanceof SyntaxError)n=42}n",
        "function f(){let x=1;try{eval('var x')}catch(e){if(e instanceof SyntaxError)return 42}}f()",
        "function f(){var x=42;eval('var x');return x}f()",
        "function f(x){eval('var x=42');return x}f(1)",
        "function f(x){eval('var x=42');return arguments[0]}f(1)",
        "function f(){var x=1;let read=()=>x;eval('var x=42');return read()}f()",
        "function f(){var x=1;eval('function x(){return 42}');return x()}f()",
        "function f(){var x=1;eval('eval(\"var x=42\")');return x}f()",
        "function f(p=42,q=eval('p')){return q}f()",
        "function f(){let x=42;eval('\"use strict\";var x=1');return x}f()",
    ] {
        stepped::check(src)
    }
}

#[test]
fn dynamic_variables() {
    for src in [
        "function f(){eval('var x=42');return x}f()",
        "let x=0;function f(){eval('var x=42');return x}f()===42&&x===0&&42",
        "function f(){let g=()=>x;eval('var x=42');return g}f()()",
        "function f(x){eval('var v=x');return ()=>++v}let a=f(40);let b=f(0);a();b();a()",
        "function f(){eval('function g(){return 42}');return g()}f()",
        "let f=(p=eval('var arguments=42'),q=()=>arguments)=>{let arguments=1;return q()};f()",
        "let f=(p=eval('var arguments=42'))=>arguments;f()",
        "function f(){eval('var y=41');eval('y++');return y}f()",
        "function f(){eval('var y=41');eval('var y');return y+1}f()",
        "function f(){eval('var y=42');return (0,eval)('typeof y')==='undefined'&&42}f()",
        "function f(){eval('var x=42');return eval('eval(\"x\")')}f()",
        "function f(){eval('var v=1');return eval('v=42');}f()",
    ] {
        stepped::check(src)
    }
}

#[test]
fn global_data_declarations() {
    for src in [
        "var flag=0;Object.defineProperty(this,'f',{configurable:true});eval('function f(){return 42}');for(let k in this)if(k==='f')flag+=f();flag",
        "Object.defineProperty(this,'f',{configurable:true});eval('function f(){return 42}');let d=Object.getOwnPropertyDescriptor(this,'f');d.enumerable&&d.configurable&&d.writable&&f()",
        "Object.defineProperty(this,'f',{enumerable:true,writable:true});(0,eval)('function f(){return 42}');!Object.getOwnPropertyDescriptor(this,'f').configurable&&f()",
        "Object.defineProperty(this,'f',{});try{eval('function f(){}');0}catch(e){e instanceof TypeError?42:0}",
        "Object.defineProperty(this,'n',{configurable:true,value:42});eval('var n=3');n",
    ] {
        stepped::check(src)
    }
}
#[test]
fn non_extensible_global() {
    for src in [
        "Object.preventExtensions(this);try{eval('var x');0}catch(e){e instanceof TypeError?42:0}",
        "Object.preventExtensions(this);try{(0,eval)('var y');0}catch(e){e instanceof TypeError?42:0}",
        "var n=1;Object.preventExtensions(this);eval('var n=42');n",
        "Object.preventExtensions(this);function f(){eval('var n=42');return n}f()",
        "Object.preventExtensions(this);ghost=2;typeof ghost==='undefined'?42:0",
        "Object.preventExtensions(this);eval('let n=42;n')",
    ] {
        stepped::check(src)
    }
}

#[test]
fn evaluation_shadowing() {
    for src in [
        "{let n=42;eval('var undefined=0');if(undefined!==void 0)throw 1;n}",
        "function f(){eval('var undefined=40');return eval('undefined+2')}f()",
        "function f(){eval('var Infinity=42');return eval('()=>Infinity')}f()()",
        "function f(){let read=()=>undefined;eval('var undefined=42');return read()}f()",
        "function f(){eval('var Infinity=41');return ++Infinity}f()",
        "function f(){eval('var NaN=42');let n=NaN;return delete NaN&&NaN!==NaN&&n}f()",
        "function f(){eval('var other=1');return typeof undefined==='undefined'&&Infinity>1&&NaN!==NaN&&42}f()",
        "function f(){function g(n){'use strict';return n===0?42:eval(n-1)}eval('var eval=g');return g(10)}f()",
        "function f(){const read=()=>Math;eval('var Math=40');Math+=2;return read()}f()===42&&typeof Math==='object'&&42",
        "function f(){eval('var Array=42');let n=Array;return delete Array&&typeof Array==='function'&&n}f()",
        "function f(){let n=41;eval('n++');return n}f()",
        "function f(){let x=0;function g(){x=(eval('var x'),42);return x}return g()===undefined&&x}f()",
        "function f(){let x=6;function g(){x*=(eval('var x=2'),7);return x}return g()===2&&x}f()",
        "function f(){let x=0;function g(){x||=(eval('var x=2'),42);return x}return g()===2&&x}f()",
        "function f(){var x=40;function g(){eval('var x=1');return ++x}return x+g()}f()",
        "function f(){var x=42;function g(){eval('var x=0');delete x;return x}return g()}f()",
        "function f(){let x=40;function g(){let get=()=>x;eval('var x=2');return get}return g()()+x}f()",
        "function f(){eval('var x=42');let n=x;return delete x&&typeof x==='undefined'&&n}f()",
        "function f(){eval('var x=1;delete x');return typeof x==='undefined'&&42}f()",
        "function f(){const x=42;function g(){eval('var x=1');return ++x}return g()===2&&x}f()",
        "function f(){const x=42;function g(){eval('var x=1');return eval('x+=1')}return g()===2&&x}f()",
    ] {
        stepped::check(src)
    }
}

#[test]
fn object_environments() {
    for src in [
        "function f(){var x=1;with({x:42})return eval('x')}f()",
        "var x=42;with({x:1})(0,eval)('x')",
        "with({x:42})eval('x')",
        "with({x:42})eval('eval(\"x\")')",
        "with({x:1}){let x=42;eval('x')}",
        "let f;with({x:42}){f=()=>eval('x')}f()",
        "let o={x:1};let f;with(o){f=()=>x}o.x=42;f()",
        "let fs=[];for(let i=0;i<2;i++){with({x:i+20}){fs.push(()=>x)}}fs[0]()+fs[1]()+1",
        "let f;with({x:0}){let x=42;f=()=>x}f()",
        "let f;with({x:42}){f=()=>()=>x}f()()",
        "let f;with({x:1}){f=x=>x}f(42)",
        "let obj={foo:0};with(obj){var foo=42}obj.foo",
        "let obj={foo:0};with(obj){foo=(delete obj.foo,42)}obj.foo",
        "with({x:42})x",
        "let x=1;with({x:42})x",
        "let x=2;with({x:1}){let x=42;x}",
        "with({x:42})with({y:5})x",
        "let x=42;with({x:1,[Symbol.unscopables]:{x:true}})x",
        "with({x:42,f(){return this.x}})f()",
        "let o={x:40};with(o){x+=2}o.x",
        "let o={x:41};with(o){x++}o.x",
        "let o={x:1};with(o){delete x} !('x' in o)&&42",
        "with({x:0})typeof x==='number'&&42",
        "with('abc')length*14",
        "try{with(null){} }catch(e){e instanceof TypeError&&42}",
        "let x=0;with({})x=42;x",
        "with({x:42,[Symbol.unscopables]:1})x",
    ] {
        stepped::check(src)
    }
}

#[test]
fn scope_reads_preserve_receivers_and_observable_lookups() {
    for src in [
        "let x=42;Object.prototype[Symbol.unscopables]={x:true};with({x:1})x",
        "let n=0;with({get x(){return ++n}})x;n===1&&42",
        "let n=0;with({x:40,get [Symbol.unscopables](){n++;return null}})x+x;n===2&&42",
        "let o={x:0};with(o){x===0&&42}",
        "let o={x:42};with(o){x}o[Symbol.unscopables]={x:true};let x=42; o.x=1;with(o)x",
        "function f(o){with(o)return read()}f({x:42,read(){return this.x}})",
        "let obj={x:42};eval('with(obj){x}')",
        "let o={x:1};with(o){let a=x;delete o.x;typeof x==='undefined'&&a===1&&42}",
    ] {
        stepped::check(src)
    }
}

#[test]
fn object_environment_patterns() {
    for src in [
        "let o={x:1};with(o){for(var k in o){x=42}}o.x",
        "let o={x:0};with(o){for(var x of [41,42]){}}o.x",
        "let o={x:0};with(o){for(x of [42]){}}o.x",
        "let o={x:42};with(o){for(let x of [1]){}}o.x",
        "let o={x:0};with(o){var {a:x=42}={}}o.x",
        "let o={x:0};with(o){[x]=[42]}o.x",
        "let o={x:0};with(o){var [x=42]=[]}o.x",
        "let o={x:0};with(o){({a:x=42}={})}o.x",
        "let o={x:0};with(o){var {...x}={n:42}}o.x.n",
        "let o={x:0};with(o){var [...x]=[42]}o.x[0]",
        "let o={x:0};with(o){var {a:x}={get a(){delete o.x;return 42}}}o.x",
        "let o={x:0};with(o){let {a:x}={a:1}}o.x===0&&42",
        "let o={x:0};with(o){({a:x=(()=>42)()}={})}o.x",
        "let o={};let x=0;with(o){({a:x}={get a(){o.x=1;return 42}})}x",
    ] {
        stepped::check(src)
    }
}

#[test]
fn symbol_reads_respect_shadowing_revocation_and_receiver() {
    for src in [
        "let k=Symbol(),n=0,p=new Proxy({},{get(t,x,r){n++;return x===k?r.v:0}});let o=Object.create(Object.create(p));o.v=42;o[k]===42&&n===1&&42",
        "let k=Symbol(),p=Proxy.revocable({},{}),b=Object.create(p.proxy),o=Object.create(b);Object.defineProperty(b,k,{get(){return this.v}});o.v=42;p.revoke();o[k]",
        "let k=Symbol(),p=Proxy.revocable({},{}),o=Object.create(Object.create(p.proxy));p.revoke();try{o[k]}catch(e){e instanceof TypeError&&42}",
        "let k=Symbol(),n=0,p=new Proxy({},{get(){n++;return 42}}),o=Object.create(p);Object.defineProperty(o,k,{value:undefined,configurable:true});o[k]===undefined&&n===0&&delete o[k]&&o[k]===42&&n===1&&42",
        "let k=Symbol(),p={[k]:1},o=Object.create(p);Object.defineProperty(p,k,{get(){Object.setPrototypeOf(o,{[k]:40});return 2}});o[k]+o[k]",
    ] {
        stepped::check(src);
    }
}

#[test]
fn symbol_keys_on_global_receivers() {
    for src in [
        "let s=Symbol();Object.defineProperty(globalThis,s,{value:42});Object.getOwnPropertyDescriptor(globalThis,s).value===42&&!Reflect.deleteProperty(globalThis,s)&&!Reflect.set(globalThis,s,1)&&42",
        "let s=Symbol();Reflect.defineProperty(globalThis,s,{get(){return this.x},configurable:true});Reflect.has(globalThis,s)&&Reflect.get(globalThis,s,{x:42})",
        "let s=Symbol();Reflect.set(globalThis,s,42);globalThis.propertyIsEnumerable(s)&&globalThis.hasOwnProperty(s)&&Reflect.getOwnPropertyDescriptor(globalThis,s).value",
        "let s=Symbol();Object.defineProperty(globalThis,s,{get(){return 42}});globalThis[s]",
        "let s=Symbol('x');globalThis[s]=42;let v=globalThis[s];delete globalThis[s]&&!(s in globalThis)&&v",
        "let s=Symbol('x');globalThis[s]=42;Object.getOwnPropertySymbols(globalThis).includes(s)&&globalThis[s]",
        "var v=1;globalThis[Symbol.unscopables]={v:true};function f(){var v=40;with(globalThis){v+=2}return v}f()===42&&globalThis.v===1&&42",
        "var v=42;function f(){var v=1;with(globalThis){return v}}f()",
        "let s=Symbol();Object.prototype[s]=42;globalThis[s]",
        "let s=Symbol();globalThis[s]={n:42};Object.create(globalThis)[s].n",
    ] {
        stepped::check(src)
    }
}

#[test]
fn dynamic_source_preserves_unpaired_code_units() {
    for source in [
        r#"eval("'\ud801'").charCodeAt(0)===0xd801&&42"#,
        r#"(0,eval)("'\udfff'").charCodeAt(0)===0xdfff&&42"#,
        r#"Function("return '\ud800'")().charCodeAt(0)===0xd800&&42"#,
        r#"eval("'\\\ud800'").charCodeAt(0)===0xd800&&42"#,
        r#"eval("'\ud83d\ude42'").codePointAt(0)===0x1f642&&42"#,
        r#"let n=0;for(let u of ['\ud801','\udca4'])for(let f of ['','u'])try{eval('/(?<a'+u+'>.)/'+f)}catch(e){if(e instanceof SyntaxError)n++}n+38"#,
    ] {
        stepped::check(source);
    }
}

#[test]
fn trivia_only_eval_retains_no_program_and_still_checks_grants() {
    use ruvex_engine::{Progress, Task, Value, compile_script};
    for source in [
        r#"eval('')"#,
        r#"eval('/* a */\u2028 // b')"#,
        r#"(0,eval)('#!ignored\n/*\ud800*/')"#,
        r#"let i=0;while(i++<500)eval('/*'+i+'*/')"#,
    ] {
        let program = compile_script(source).unwrap();
        let mut task = Task::start(&program, 1 << 18).unwrap();
        let before = task.remaining_dynamic_code();
        assert_eq!(
            task.resume(&mut 100000),
            Progress::Done(Value::Undefined),
            "{source}"
        );
        assert_eq!(task.remaining_dynamic_code(), before);
        let mut denied = Task::start(&program, 1 << 18).unwrap();
        denied.restrict_dynamic_code(0);
        assert_eq!(
            denied.resume(&mut 100000),
            Progress::Failed(ruvex_heap::StorageError::Limit)
        );
    }
    for source in [
        r#"try{eval('/*')}catch(e){e instanceof SyntaxError&&42}"#,
        r#"eval('/* */42//')"#,
        r#"eval('// comment\u202942')"#,
        r#"eval('/x/.test("x")&&42')"#,
    ] {
        stepped::check(source);
    }
}

#[test]
fn eval_text_and_regexp_results_own_their_storage() {
    use ruvex_engine::{Progress, Task, Value, compile_script};
    let program = compile_script(
        r#"
        let first=eval('/x/g'), second=(0,eval)('/x/g'), text=eval("'abc'");
        first.lastIndex=1;
        for(let i=0;i<128;i++)eval('/x'+i+'/g');
        first!==second && first.lastIndex===1 && second.lastIndex===0 &&
            first.test('ax') && first.source==='x' && first.flags==='g' &&
            first instanceof RegExp && text==='abc' && 42
    "#,
    )
    .unwrap();
    let mut task = Task::start(&program, 1 << 18).unwrap();
    task.restrict_dynamic_code(8192);
    let before = task.remaining_dynamic_code();
    loop {
        task.collect().unwrap();
        let result = task.resume(&mut 31);
        if result != Progress::Paused {
            assert_eq!(result, Progress::Done(Value::Number(42.)));
            break;
        }
    }
    assert_eq!(task.remaining_dynamic_code(), before);
    let mut limited = Task::start(&program, 1 << 18).unwrap();
    limited.restrict_dynamic_code(32);
    assert_eq!(
        limited.resume(&mut 10000),
        Progress::Failed(ruvex_heap::StorageError::Limit)
    );
    stepped::check("let x=0;let r=eval('x++; /abc/g');x===1&&r.test('abc')&&42");
}

#[test]
fn evaluated_patterns_distinguish_original_units_from_escape_spelling() {
    for source in [
        r#"let x='\ud801';eval('/* '+x+' */ (/'+x+'/)').source===x&&42"#,
        r#"let x='\udfff';eval('/\\'+x+'/').source==='\\'+x&&42"#,
        r#"let x='\ud801';let a=eval('[/'+x+'/,/\\ud801/]');a[0].source===x&&a[1].source==='\\ud801'&&42"#,
        r#"let x='\udfff';let f=eval('()=>/'+x+'/');f().source===x&&f().test(x)&&42"#,
        r#"let x='\ud801';(0,eval)('/a'+x+'b/u').source==='a'+x+'b'&&42"#,
    ] {
        stepped::check(source);
    }
}

#[test]
fn literal_eval_keeps_scope_syntax_and_nonliteral_effects() {
    for source in [
        "let x;for(let i=0;i<43;i++)x=eval(String(i));x",
        "function f(a){let b=2;return eval('true')&&eval('null')===null&&eval('40')+b}f(1)",
        r#"let x=40;eval('true')&&eval('null')===null&&eval('false')===false&&x+eval('2')"#,
        r#"let e=eval;e(' /* a */ (4.2e1); ')"#,
        r#"eval('4_2')===42&&eval('0x2A')===42&&eval('042')===34&&42"#,
        r#"eval("'\\u0034\\x32'")==='42'&&42"#,
        r#"let x=0;eval('x++; "done"');x+41"#,
        r#"function f(){'use strict';try{eval('042')}catch(e){return e instanceof SyntaxError&&42}}f()"#,
        r#"let r=eval('(/foo/gi)');r.test('FOO')&&r.lastIndex===3&&42"#,
    ] {
        stepped::check(source);
    }
}

#[test]
fn direct_eval_rebinds_cached_code_on_every_activation() {
    for source in [
        "function outer(x){function f(flag){if(flag)eval('var x=32');return eval('x')}return f(false)+f(true)}outer(10)",
        "function f(x){return eval('x+=1')}f(9)+f(31)",
        "function f(x){'use strict';return eval('x+=1')}f(9)+f(31)",
        "function f(x){return eval('this.n+x')}f.call({n:1},19)+f.call({n:2},20)",
        "function f(s){return eval(s)}f('21')+f('20')+f('1')",
        "function f(){return eval('({x:42})')}let a=f(),b=f();a!==b&&b.x",
        "function f(x){return eval('()=>x')}let a=f(10),b=f(32);a()+b()",
        "function tag(s){return s}function f(){return eval('tag`x`')}f()!==f()&&42",
        "function f(x){try{return eval('if(x<0)throw 40;x')}catch(e){return e}}f(-1)+f(2)",
        "function f(x){return eval('x')}let x=1;function g(){return eval('x')}f(41)+g()",
    ] {
        stepped::check(source);
    }
}

#[test]
fn transient_eval_does_not_retain_code() {
    use ruvex_engine::{Progress, Task, Value, compile_script};
    for source in [
        "eval(' /* blank */ ')===undefined&&42",
        r#"eval("'answer'")==='answer'&&42"#,
        "eval('/a/i').test('A')&&42",
    ] {
        let program = compile_script(source).unwrap();
        let mut task = Task::start(&program, 1 << 18).unwrap();
        task.restrict_dynamic_code(8192);
        let grant = task.remaining_dynamic_code();
        assert_eq!(
            task.resume(&mut 10000),
            Progress::Done(Value::Number(42.)),
            "{source}"
        );
        assert_eq!(task.remaining_dynamic_code(), grant, "{source}");
    }
}

#[test]
fn repeated_direct_eval_stops_growing_code_storage() {
    use ruvex_engine::{Progress, Task, Value, compile_script};
    for (source, expected) in [
        ("let x=0;for(let i=0;i<1000;i++)eval('x+=1');x", 1000.),
        (
            "let x=0;for(let i=0;i<1000;i++)eval(i%2?'x+=1':'x+=2');x",
            1500.,
        ),
    ] {
        let program = compile_script(source).unwrap();
        let mut task = Task::start(&program, 1 << 18).unwrap();
        task.restrict_dynamic_code(8192);
        assert_eq!(task.resume(&mut 1000), Progress::Paused);
        let remaining = task.remaining_dynamic_code();
        assert!(remaining < 8192);
        task.collect().unwrap();
        assert_eq!(
            task.resume(&mut 100000),
            Progress::Done(Value::Number(expected))
        );
        assert_eq!(task.remaining_dynamic_code(), remaining);
    }
}

#[test]
fn cached_eval_checks_encoded_bytes_again_after_pause() {
    use ruvex_engine::{Progress, Task, Value, compile_script};
    for expression in ["x+=1/*語*/", "x+=1/*a longer comment containing 語*/"] {
        let source = format!("let x=0;for(let i=0;i<100;i++)eval('{expression}');x");
        let program = compile_script(&source).unwrap();
        for extra in [0, 1] {
            let mut task = Task::start(&program, 1 << 18).unwrap();
            let initial = task.remaining_dynamic_code();
            assert_eq!(task.resume(&mut 300), Progress::Paused);
            assert!(task.remaining_dynamic_code() < initial);
            task.restrict_dynamic_code(expression.len() + extra);
            let expected = if extra == 0 {
                Progress::Failed(ruvex_heap::StorageError::Limit)
            } else {
                Progress::Done(Value::Number(100.))
            };
            assert_eq!(task.resume(&mut 10000), expected);
        }
    }
}

#[test]
fn dynamic_positions_follow_live_scopes_and_saved_references() {
    for source in [
        "function outer(x){function f(){eval('var y=1,x=40');let a=x;delete x;return a+x}return f()}outer(2)",
        // Compound assignment writes through the reference resolved before the RHS.
        "function outer(x){function f(){x+=eval('var x=2;30');return x}return f()===2&&x===40&&42}outer(10)",
        "function outer(x){function f(){let n=0;for(let i=0;i<3;i++){if(i===1)eval('var x=38');if(i===2)delete x;n+=x}return n}return f()}outer(2)",
        "function f(){eval('var a=1,x=9');let n=0;for(let i=0;i<3;i++){if(i===1)delete a;x+=3;n+=x}return n-3}f()",
    ] {
        stepped::check(source);
    }
}

#[test]
fn proxy_environment_resolution() {
    for source in [
        "let x=0,p=new Proxy(new Proxy({x:42},{}),{});with(p){if(x!==42)throw 1};42",
        "let x=42,p=new Proxy({x:1},{has(){throw 2}});try{with(p){x}}catch(e){if(e!==2||x!==42)throw 1};42",
        "let x=1,p={x:42};with(p){if(eval('x')!==42)throw 1};42",
        "let x=1,p={x:42};with(p){eval('x=3')}if(x!==1||p.x!==3)throw 1;42",
        "let x=1,p={x:42},f;with(p){f=eval('()=>x')}if(f()!==42)throw 1;42",
        "let x=1,p={x:42},f;with(p){f=()=>eval('x')}if(f()!==42)throw 1;42",
        "let x=1,p={x:42};with(p){if(eval('let x=2;x')!==2)throw 1};42",
        "let x=1,p={x:42};with(p){if(eval('typeof x')!=='number')throw 1};42",
        "let x=1,p={x:42};with(p){eval('delete x')}if('x' in p)throw 1;42",
        "let x=1,p={x:42};with(p){if(eval('this')!==this)throw 1};42",
        "let x=1,p={x:42};with(p){if(eval('x+1')!==43)throw 1};42",
        "let x=1,p={x:42};with(p){if(eval('(()=>x)()')!==42)throw 1};42",
        "let p=new Proxy({x:42},{});Object.setPrototypeOf(this,p);if(x!==42)throw 1;42",
        "let p=new Proxy({x:42},{get(){return 41}});Object.setPrototypeOf(this,p);if(x!==41)throw 1;42",
        "let p=new Proxy({x:42},{has(){return false}});Object.setPrototypeOf(this,p);if(typeof x!=='undefined')throw 1;42",
        "let p=new Proxy({x:42},{has(){throw 9}});Object.setPrototypeOf(this,p);try{x;throw 1}catch(e){if(e!==9)throw 2};42",
        "let p=new Proxy({x:42},{set(t,k,v){t.y=v;return true}});Object.setPrototypeOf(this,p);x=2;if(p.y!==2)throw 1;42",
        "let p=new Proxy({x:42},{});let o=Object.create(p);with(o){if(x!==42)throw 1};42",
        "let p=new Proxy({x:42},{});let o=Object.create(p);if(o.x!==42)throw 1;42",
        "let x=1,p=new Proxy({x:42},{});with(p){if(eval('x')!==42)throw 1};42",
        "let x=1,p=new Proxy({x:42},{has(t,k){if(k==='x')throw 10;return false}});try{with(p){eval('x')}throw 1}catch(e){if(e!==10)throw 2};42",
        "let n=0;Object.setPrototypeOf(this,new Proxy({x:42},{get(t,k,r){n++;return t[k]}}));if(x!==42||n!==1)throw 1;42",
        "let n=0,g=this;Object.setPrototypeOf(g,new Proxy({x:1},{set(t,k,v,r){if(r!==g)throw 2;n++;return true}}));x=9;if(n!==1)throw 1;42",
        "'use strict';let n=0;Object.setPrototypeOf(this,new Proxy({x:42},{set(){n++;return false}}));try{x=1;throw 1}catch(e){if(!(e instanceof TypeError)||n!==1)throw 2};42",
        "'use strict';let n=0;Object.setPrototypeOf(this,new Proxy({},{set(){n++;return true}}));try{x=1;throw 1}catch(e){if(!(e instanceof ReferenceError)||n!==0)throw 2};42",
        "let x=42;Object.setPrototypeOf(this,new Proxy({},{has(){throw 1}}));if(x!==42)throw 2;42",
        "let g=this;Object.setPrototypeOf(g,new Proxy({x:1},{has(){Object.defineProperty(g,'x',{value:42});return true},get(){throw 1}}));if(x!==42)throw 2;42",
        "let n=0;Object.setPrototypeOf(this,new Proxy({x:1},{get(){n++;throw 42}}));try{x;throw 2}catch(e){if(e!==42||n!==1)throw 1};42",
        "let p=Proxy.revocable({x:1},{});Object.setPrototypeOf(this,p.proxy);p.revoke();try{x;throw 2}catch(e){if(!(e instanceof TypeError))throw 1};42",
        "let n=0;Object.setPrototypeOf(this,new Proxy({},{set(){n++;return true}}));x=9;if(n!==1)throw 1;42",
        "let n=0;Object.setPrototypeOf(this,new Proxy({x:42},{has(){return ++n===1},get(){throw 1}}));if(x!==undefined||n!==2)throw 2;42",
        "let n=0;Object.setPrototypeOf(this,new Proxy({x:42},{has(){return ++n===1},get(){throw 1}}));function f(){'use strict';return x}try{f();throw 2}catch(e){if(!(e instanceof ReferenceError)||n!==2)throw 3};42",
        "let n=0;Object.setPrototypeOf(this,new Proxy({x:42},{has(){if(++n===2)throw 42;return true}}));try{x;throw 1}catch(e){if(e!==42||n!==2)throw 2};42",
        "let n=0;Object.setPrototypeOf(this,new Proxy({x:42},{has(){return ++n===1},set(){n++;return true}}));x=1;if(n!==3)throw 1;42",
        "'use strict';let n=0;Object.setPrototypeOf(this,new Proxy({x:42},{has(){return ++n===1},set(){throw 1}}));try{x=1;throw 2}catch(e){if(!(e instanceof ReferenceError)||n!==2)throw 3};42",
        "'use strict';let n=0;Object.setPrototypeOf(this,new Proxy({x:42},{has(){return ++n===1},get(){throw 1}}));try{x;throw 2}catch(e){if(!(e instanceof ReferenceError)||n!==2)throw 3};42",
    ] {
        stepped::check(source);
    }
}

#[test]
fn proxy_assignment_order() {
    for source in [
        "let log='';Object.setPrototypeOf(this,new Proxy({x:1},{has(){log+='h';return true},set(){log+='s';return true}}));x=(log+='r',2);log==='hrhs'&&42",
        "'use strict';let log='';Object.setPrototypeOf(this,new Proxy({x:1},{has(){log+='h';return true},set(){log+='s';return true}}));x=(log+='r',2);log==='hrhs'&&42",
        "let log='';Object.setPrototypeOf(this,new Proxy({},{has(){log+='h';return false},set(){log+='s';return true}}));x=(log+='r',2);log==='hrs'&&42",
        "let n=0;Object.setPrototypeOf(this,new Proxy({},{has(){throw 42}}));try{x=++n}catch(e){if(e!==42)throw 1}n===0&&42",
        "let log='';Object.setPrototypeOf(this,new Proxy({x:1},{has(){log+='h';return true},set(){throw 2}}));function fail(){log+='r';throw 42}try{x=fail()}catch(e){if(e!==42)throw 1}log==='hr'&&42",
        "let log='';Object.setPrototypeOf(this,new Proxy({x:1},{has(){log+='h';return true},get(){log+='g';return 1},set(){log+='s';return true}}));x+=(log+='r',2);log==='hhgrhs'&&42",
        "function f(){x=eval('var x=2;42');return x}if(f()!==2||this.x!==42)throw 1;42",
        "var x=1;function f(){x=eval('var x=2;42');return x}if(f()!==2||x!==42)throw 1;42",
        "let x=1;function f(){x=eval('var x=2;42');return x}if(f()!==2||x!==42)throw 1;42",
        "function f(){eval('var z=1');z=42;return z}f()",
        "function f(){eval('var z=1');z=(delete z,42);return z}f()",
        "function f(){eval('var z=1');function inner(){z=eval('var z=3;42');return z}return inner()===3&&z}f()",
    ] {
        stepped::check(source);
    }
}

#[test]
fn saved_target_compound() {
    for source in [
        "var x=40;function f(){x+=eval('var x=7;2');return x}f()===7&&x",
        "let x=0;function f(){x||=eval('var x=7;42');return x}f()===7&&x",
        "let x=null;function f(){x??=eval('var x=7;42');return x}f()===7&&x",
        "var x=1;function f(){x&&=eval('var x=7;42');return x}f()===7&&x",
        "function outer(){eval('var x=40');function f(){x+=eval('var x=7;2');return x}return f()===7&&x}outer()",
        "let x=42;function f(){x||=eval('var x=7;2');return x}f()",
        "var x=40;function f(){try{x+=eval('var x=7;throw 2')}catch(e){return x===7&&e}}x+f()",
    ] {
        stepped::check(source);
    }
}

#[test]
fn saved_target_destructuring() {
    for source in [
        "var x=1;function f(){[x=eval('var x=7;42')]=[];return x}f()===7&&x",
        "var x=1;function f(){({x=eval('var x=7;42')}={});return x}f()===7&&x",
        "function outer(x){function f(){[x=eval('var x=7;42')]=[];return x}return f()===7&&x}outer(1)",
        "function outer(x){function f(){({x=eval('var x=7;42')}={});return x}return f()===7&&x}outer(1)",
        "let log='';Object.setPrototypeOf(this,new Proxy({x:0},{has(){log+='h';return true},set(){log+='s';return true}}));({x}={get x(){log+='g';return 1}});log==='hghs'&&42",
        "let log='';Object.setPrototypeOf(this,new Proxy({x:0},{has(){log+='h';return true},set(){log+='s';return true}}));[x]=[undefined];log==='hhs'&&42",
        "'use strict';let log='';try{({x}={get x(){log+='g';return 9}})}catch(e){if(e instanceof ReferenceError)log+='e'}log==='ge'&&42",
        "'use strict';let log='';try{[x]={[Symbol.iterator](){return this},next(){log+='n';return {value:1}},return(){log+='c';return {}}}}catch(e){if(e instanceof ReferenceError)log+='e'}log==='nce'&&42",
        "let log='';Object.setPrototypeOf(this,new Proxy({},{has(){log+='h';throw 7}}));try{[x]={[Symbol.iterator](){return this},next(){log+='n';return {value:1}},return(){log+='c';return {}}}}catch(e){if(e===7)log+='e'}log==='hce'&&42",
        "let x=0;[x,...rest]=[1,2,40];rest[0]+rest[1]",
        "let x=1;function f(){({a:{b:x=eval('var x=3;42')}}={a:{}});return x}f()===3&&x",
        "let n=0;Object.setPrototypeOf(this,new Proxy({x:40},{has(){n++;return true},set(t,k,v){if(v!==42)throw 1;n++;return true}}));function f(){x+=eval('2')}f();n===4&&42",
    ] {
        stepped::check(source);
    }
}

#[test]
fn iterator_close_and_with_fallback() {
    for source in [
        "let n=0;function* g(){[x=yield 1]={[Symbol.iterator](){return this},next(){return {}},return(){n++;return {}}}}let it=g();it.next();it.return(41).value+n",
        "let n=0;function* g(){[x=yield 1]={[Symbol.iterator](){return this},next(){return {}},return(){n++;throw 0}}}let it=g();it.next();try{it.throw(41)}catch(e){n+=e}n",
        "let n=0;function* g(){[x=yield 1]={[Symbol.iterator](){return this},next(){return {done:true}},return(){n++;return {}}}}let it=g();it.next();it.return(42).value+n",
        "let n=0;function* g(){[x=yield 1]={[Symbol.iterator](){return this},next(){return {}},return(){n++;throw 41}}}let it=g();it.next();try{it.return(1)}catch(e){n+=e}n",
        "let n=0;function* g(){[x=yield 1]={[Symbol.iterator](){return this},next(){return {}},return(){n++;return {}}};return x}let it=g();it.next();it.next(41).value+n",
        "let n=0;let s={set x(v){throw 41}};try{with(s){[x]={[Symbol.iterator](){return this},next(){return {value:1}},return(){n++;throw 0}}}}catch(e){n+=e}n",
        "let n=0;let s={x:0,get [Symbol.unscopables](){throw 41}};try{with(s){[x]={[Symbol.iterator](){return this},next(){n+=100;return {}},return(){n++;throw 0}}}}catch(e){n+=e}n",
        "let n=0;let s={x:0,get [Symbol.unscopables](){throw 41}};try{with(s){[,x]={[Symbol.iterator](){return this},next(){return {done:true}},return(){n++;throw 0}}}}catch(e){n+=e}n+1",
        "let n=0;function f(){let o={};with(o){[x=eval('var x=7;42')]=[]}return x}f()===7&&this.x",
        "let n=0;let o={};with(o){[x=(o.x=2,42)]=[]}this.x",
        "let n=0;let o={x:0};with(o){[x=(delete o.x,42)]=[]}o.x",
        "let n=0;let s={set x(v){throw 40}};try{[[s.x]]={[Symbol.iterator](){return this},next(){return {value:{[Symbol.iterator](){return this},next(){return {}},return(){n++;throw 0}}}},return(){n++;throw 0}}}catch(e){n+=e}n",
        "function f(){with({}){x=eval('var x=7;42')}return x}f()===7&&this.x",
        "var x=40;function f(){with({}){x+=eval('var x=7;2')}return x}f()===7&&x",
        "var x=1;function f(){with({}){({x=eval('var x=7;42')}={})}return x}f()===7&&x",
        "function outer(x){function f(){with({}){[x=eval('var x=7;42')]=[]}return x}return f()===7&&x}outer(1)",
        "let o={x:1};function f(){with(o){x=eval('var x=7;42')}return x}f()===undefined&&o.x",
        "let o={x:1};function f(){with(o){[x=eval('var x=7;42')]=[]}return x}f()===undefined&&o.x",
        "let o={x:1,[Symbol.unscopables]:{x:true}};function f(){with(o){x=eval('var x=7;42')}return x}f()===7&&o.x===1&&this.x",
        "let f;with({}){f=function(){'use strict';try{x=(globalThis.x=7,1)}catch(e){if(e instanceof ReferenceError)return 42}}}f()",
        "let f;with({}){f=function(){'use strict';try{[x=(globalThis.x=7,1)]=[]}catch(e){if(e instanceof ReferenceError)return 42}}}f()",
        "let f,o={x:0};with(o){f=function(){'use strict';x=42}}f();o.x",
        "let o={x:1};function f(){with(o){eval('var x=42')}return x}f()===undefined&&o.x",
        "let o={x:1};function f(){with(o){return eval('var x=42;x')}}f()===42&&o.x===42&&42",
        "let o={x:1};function f(){with(o){return eval('let x=42;x')}}f()===42&&o.x===1&&42",
        "let o={x:1};function f(){with(o){return eval(\"'use strict';var x=42;x\")}}f()===42&&o.x===1&&42",
        "let o={x:1};function f(){with(o){return eval('var x=7;()=>x')}}let a=f();o.x=42;a()",
        "let o={x:1,[Symbol.unscopables]:{x:true}};function f(){with(o){eval('var x=42')}return x}f()===42&&o.x===1&&42",
    ] {
        stepped::check(source);
    }
}

#[test]
fn direct_eval_shares_the_derived_constructor_activation() {
    for src in [
        "class B{constructor(n){this.n=n}}class D extends B{x=this.n+1;constructor(n){eval('super(n)')}}new D(41).x",
        "class D extends Object{#x=42;constructor(){(()=>eval('super()'))()}get x(){return this.#x}}new D().x",
        "class D extends Object{constructor(){eval('super()');try{eval('super()')}catch(e){this.x=e instanceof ReferenceError}}}new D().x&&42",
        "class D extends Object{constructor(){try{eval('this')}catch(e){if(!(e instanceof ReferenceError))throw e}eval('super()');this.x=eval('new.target')===D}}new D().x&&42",
        "class D extends Object{constructor(){let f=eval('()=>super()');f();this.x=42}}new D().x",
        "class D extends Object{constructor(){eval('(()=>eval(\"super()\"))()');this.x=42}}new D().x",
        "class D extends Object{constructor(){super();try{(0,eval)('super()')}catch(e){this.x=e instanceof SyntaxError}}}new D().x&&42",
        "class D extends Object{constructor(){super();try{(function(){eval('super()')})()}catch(e){this.x=e instanceof SyntaxError}}}new D().x&&42",
        "class D extends Object{constructor(){eval('super()');this.x=eval('super.valueOf()')===this}}new D().x&&42",
        "class D extends Object{constructor(){let x=42;eval('super()');this.x=eval('x')}}new D().x",
        "class A extends Object{constructor(){eval(\"super();this\");this.x=42}}if(new A().x!==42)throw 1;42",
        "class A extends Object{constructor(){(()=>super())();this.x=42}}if(new A().x!==42)throw 1;42",
        "class A extends Object{constructor(){(()=>eval(\"super()\"))();this.x=42}}if(new A().x!==42)throw 1;42",
        "class A extends Object{constructor(){eval(\"(()=>super())()\");this.x=42}}if(new A().x!==42)throw 1;42",
        "class A extends Object{constructor(){eval(\"eval('super()')\");this.x=42}}if(new A().x!==42)throw 1;42",
    ] {
        stepped::check(src);
    }
}

#[test]
fn derived_eval_respects_parameters_escapes_and_nested_class_boundaries() {
    for source in [
        "class D extends Object{constructor(x=eval('super()')){this.x=x===this?42:0}}if(new D().x!==42)throw 1;42",
        "class D extends Object{constructor(x=()=>eval('super()')){x();this.x=42}}if(new D().x!==42)throw 1;42",
        "class D extends Object{constructor(){let f=eval('()=>eval(\"super()\")');f();this.x=42}}if(new D().x!==42)throw 1;42",
        "class D extends Object{constructor(){eval('super()')}x=eval('super()')}try{new D();throw 1}catch(e){if(!(e instanceof SyntaxError))throw e}42",
        "class D extends Object{constructor(){eval('super()');let f=()=>eval('super()');try{f();throw 1}catch(e){if(!(e instanceof ReferenceError))throw e}}}new D();42",
        "class D extends Object{constructor(){return ()=>eval('super()')}x=42}let f=new D();if(f().x!==42)throw 1;42",
        "class D extends Object{constructor(){return eval('()=>super()')}x=42}let f=new D();if(f().x!==42)throw 1;42",
        "class D extends Object{constructor(){let f=()=>()=>eval('super()');f()();this.x=42}}if(new D().x!==42)throw 1;42",
        "class D extends Object{constructor(){super();let a=eval('class F extends Object {constructor(){eval(\"super()\")}};new F()')}}new D();42",
        "class D extends Object{constructor(){super();let f=()=>eval('class F {constructor(){eval(\"super()\")}};new F()');try{f();throw 1}catch(e){if(!(e instanceof SyntaxError))throw e}}}new D();42",
    ] {
        stepped::check(source);
    }
}

#[test]
fn direct_eval_distinguishes_catch_parameters_from_variable_bindings() {
    for src in [
        r#"let n;try{throw 42}catch(x){eval('var x');n=x};n===42&&x===undefined&&42"#,
        r#"let n;try{throw 1}catch(x){eval('var x=42');n=x};n===42&&x===undefined&&42"#,
        r#"let n;try{throw 1}catch(x){eval('function x(){return 42}');n=x};n===1&&x()"#,
        r#"let n;try{throw {x:1}}catch({x}){try{eval('var x')}catch(e){if(e instanceof SyntaxError)n=42}};n"#,
        r#"let n;{let x;try{throw 1}catch(x){try{eval('var x')}catch(e){if(e instanceof SyntaxError)n=42}}};n"#,
        r#"let n;try{throw 42}catch(x){eval('"use strict";var x=1');n=x};n"#,
        r#"function g(){var x=2,n;try{throw 1}catch(x){eval('var x=40');n=x}return x+n};g()"#,
        r#"function g(){var x=2,n;try{throw 1}catch(x){eval('function x(){return 41}');n=x}return x()+n};g()"#,
        r#"let f;try{throw 1}catch(x){eval('var x=42;f=()=>x')};f()"#,
        r#"let n;try{throw 1}catch(x){eval('eval("var x=42")');n=x};n"#,
        r#"function f(x){let n;try{throw 1}catch(x){eval('function x(){return 41}');n=x}return x()+n};f(0)"#,
        r#"let n;try{throw 1}catch(x){eval('var x;eval("var x=42")');n=x};n"#,
        r#"function f(){let n;try{throw 1}catch(x){eval('function x(){return 41}');n=x}return x()+n};f()"#,
        r#"let n;try{throw 1}catch(x){eval('var x=42');n=x};n===42&&Object.hasOwn(globalThis,'x')&&42"#,
        r#"let n;try{throw 1}catch(x){eval('var x;for(x of [42]){}');n=x};n"#,
        r#"let n;try{throw 1}catch(x){let y;try{eval('var y')}catch(e){if(e instanceof SyntaxError)n=42}};n"#,
        r#"let n;try{throw 1}catch(x){try{throw 2}catch(x){eval('var x=41');n=x}n+=x};n"#,
    ] {
        stepped::check(src);
    }
}

#[test]
fn script_html_comments_respect_token_and_line_boundaries() {
    for src in [
        "--> ignored\n42",
        " \t/*x*/ --> ignored\n42",
        "let a=42;a<!-- ignored\n",
        "let a=42;/*\n*/--> ignored\na",
        "let a=43,b=0;a-->b;a",
        "let a=43,b=0;a /*x*/ -->b;a",
        "let a=42;\u{2028} --> ignored\na",
        "let x='<!--';x.length+38",
        "let x=/<!--/;x.test('<!--')&&42",
        "let f=Function('--> ignored\\nreturn 42');f()",
        "let x=eval('<!-- ignored\\n42');x",
        "let n=0;try{Function('-->', '')}catch(e){if(e instanceof SyntaxError)n=42};n",
    ] {
        stepped::check(src);
    }
}

#[test]
fn dynamic_budget_counts_mapped_bytes_and_constructor_delimiters() {
    use ruvex_engine::{Progress, Task, Value, compile_script};
    for (src, allowed) in [
        ("Function(' '.repeat(65499)+'return 42')()", true),
        ("Function(' '.repeat(65500)+'return 42')()", false),
        (r#"eval('/*'+'\ud800'.repeat(11000)+'*/42')"#, false),
        (r#"(0,eval)('/*'+'\ud800'.repeat(11000)+'*/42')"#, false),
        (
            r#"Function('/*'+'\ud800'.repeat(11000)+'*/return 42')()"#,
            false,
        ),
        (r#"Function('return eval("40+2")')()"#, true),
    ] {
        let program = compile_script(src).unwrap();
        let mut task = Task::start(&program, 1 << 18).unwrap();
        let expected = if allowed {
            Progress::Done(Value::Number(42.))
        } else {
            Progress::Failed(ruvex_heap::StorageError::Limit)
        };
        assert_eq!(task.resume(&mut 1_000_000), expected, "{src}");
    }
}

#[test]
fn eval_closures_follow_dynamic_bindings_through_aliases() {
    for src in [
        r#"function outer(x){function f(){let g=eval('()=>x');eval('var x=32');return g()+10}return f()}outer(1)"#,
        r#"function outer(x){function f(){let g=eval('()=>++x');eval('var x=31');g();return x+10}return f()}outer(1)"#,
        r#"function outer(x){function f(){return eval('eval("var x=32");x')}return f()+10}outer(1)"#,
        r#"function outer(x){function f(){let g=eval('()=>eval("x")');eval('var x=32');return g()+10}return f()}outer(1)"#,
        r#"function outer(x){function f(){let g=eval('()=>x');eval('var x=31');let a=g();delete x;return a+g()}return f()}outer(11)"#,
        r#"function outer(x){function f(){let g=eval('()=>x');eval('var x=10');let h=eval('()=>x');delete x;return g()+h()}return f()}outer(21)"#,
        r#"function outer(x){function f(){let g=eval('()=>x+=2');eval('var x=10');let a=g();delete x;return a+g()}return f()}outer(28)"#,
        r#"function outer(x){function f(){let g=eval('()=>delete x');eval('var x=10');return g()?x:0}return f()}outer(42)"#,
        r#"function outer(x){function f(){let g=eval('()=>x=42');eval('var x=10');g();return x}return f()}outer(1)"#,
        r#"const x=1;function f(){let g=eval('()=>x=42');eval('var x=10');g();return x}f()"#,
        r#"function outer(x){function f(){let g=eval('()=>eval("x")');eval('var x=22');let n=g();delete x;return n+g()}return f()}outer(20)"#,
        r#"function outer(x){function f(){let g=eval('()=>x');eval('var x=10');return eval('delete x; x')}return f()}outer(42)"#,
    ] {
        stepped::check(src);
    }
}

#[test]
fn saved_eval_reference_survives_rhs_deletion() {
    for src in [
        r#"function outer(x){function f(){eval('var x=1');x=(delete x,42);return x}return f()}outer(5)"#,
        r#"function outer(x){function f(){eval('var x=2');x+=(delete x,40);return x}return f()}outer(5)"#,
        r#"function outer(x){function f(){eval('var x=2');let g=eval('()=>x+=(delete x,40)');g();return x}return f()}outer(5)"#,
        r#"function outer(x){function* f(){eval('var x=2');x+=yield (delete x,40);return x}let g=f();g.next();return g.next(40).value}outer(5)"#,
        r#"function outer(x){function f(){eval('var x=2');let g=eval('()=>{x+=(delete x,40);return delete x}');return g()&&x}return f()}outer(42)"#,
        r#"function outer(x){function f(){eval('var x=2');let g=eval('()=>{\"use strict\";x+=drop()}');function drop(){delete x;return 40}try{g()}catch(e){return e instanceof ReferenceError?42:0}}return f()}outer(5)"#,
        r#"function outer(x){function f(){eval('var x=2');x+=(delete x,eval('var x=1'),40);return x}return f()}outer(4)"#,
        r#"function outer(x){function* f(){eval('var x=2');try{x+=yield (delete x,1)}catch(e){return x+e}}let g=f();g.next();return g.throw(40).value}outer(2)"#,
        r#"function outer(x){function f(){eval('var x=2');x=(delete x,{n:42});return x.n}return f()}outer(5)"#,
        r#"function outer(x){function f(){eval('var x=2');let g=eval('()=>{x+=(delete x,40);return x}');return g()}return f()}outer(5)"#,
    ] {
        stepped::check(src);
    }
}

#[test]
fn numeric_updates_keep_the_reference_across_conversion() {
    for src in [
        r#"function outer(x){function f(){eval('var x={valueOf(){delete x;return 41}}');let v=x++;return x===42&&v===41?42:0}let v=f();return x===5?v:0}outer(5)"#,
        r#"function outer(x){function f(){eval('var x={valueOf(){delete x;return 41}}');let v=eval('x++');return x===42&&v===41?42:0}let v=f();return x===5?v:0}outer(5)"#,
        r#"function outer(x){function f(){eval('var x={valueOf(){delete x;return 41}}');let v=++x;return x===42&&v===42?42:0}let v=f();return x===5?v:0}outer(5)"#,
        r#"function outer(x){function f(){eval('var x={valueOf(){delete x;return 41}}');let v=eval('++x');return x===42&&v===42?42:0}let v=f();return x===5?v:0}outer(5)"#,
        r#"function outer(x){function f(){eval('var x={valueOf(){delete x;return 43}}');let v=x--;return x===42&&v===43?42:0}let v=f();return x===5?v:0}outer(5)"#,
        r#"function outer(x){function f(){eval('var x={valueOf(){delete x;return 43}}');let v=eval('x--');return x===42&&v===43?42:0}let v=f();return x===5?v:0}outer(5)"#,
        r#"function outer(x){function f(){eval('var x={valueOf(){delete x;return 43}}');let v=--x;return x===42&&v===42?42:0}let v=f();return x===5?v:0}outer(5)"#,
        r#"function outer(x){function f(){eval('var x={valueOf(){delete x;return 43}}');let v=eval('--x');return x===42&&v===42?42:0}let v=f();return x===5?v:0}outer(5)"#,
        r#"function outer(x){function f(){eval('var x={valueOf(){delete x;throw 42}}');try{x++}catch(e){return x===5?e:0}}return f()}outer(5)"#,
        r#"function outer(x){function f(){eval('var x={valueOf(){delete x;return 41}}');function g(){'use strict';return ++x}try{g()}catch(e){return e instanceof ReferenceError&&x===5?42:0}}return f()}outer(5)"#,
        r#"function outer(x){function f(){eval('var x=1');x&&=(delete x,42);return x===42}let answer=f();return answer&&x===5?42:0}outer(5)"#,
        r#"function outer(x){function f(){eval('var x=0');x||=(delete x,42);return x===42}let answer=f();return answer&&x===5?42:0}outer(5)"#,
        r#"function outer(x){function f(){eval('var x=null');x??=(delete x,42);return x===42}let answer=f();return answer&&x===5?42:0}outer(5)"#,
    ] {
        stepped::check(src);
    }
}

#[test]
fn eval_destructuring_resolves_before_iterator_steps_and_getters() {
    for src in [
        r#"function outer(x){function f(){eval('var x=1');eval('[x=(delete x,42)]=[]');return x===42}let ok=f();return ok&&x===5?42:0}outer(5)"#,
        r#"function outer(x){function f(){eval('var x=1');eval('({x=(delete x,42)}={})');return x===42}let ok=f();return ok&&x===5?42:0}outer(5)"#,
        r#"function outer(x){function f(){eval('var x=1');eval('({a:x}={get a(){delete x;return 42}})');return x===42}let ok=f();return ok&&x===5?42:0}outer(5)"#,
        r#"function outer(x){function f(){eval('var x=1');eval('[x]={[Symbol.iterator](){return {next(){delete x;return {value:42}}}}}');return x===42}let ok=f();return ok&&x===5?42:0}outer(5)"#,
        r#"function outer(x){function f(){eval('var x=1');eval('[...x]={[Symbol.iterator](){return {next(){delete x;return {done:true}}}}}');return Array.isArray(x)&&x.length===0}let ok=f();return ok&&x===5?42:0}outer(5)"#,
        r#"function outer(x){function f(){eval('var x=1');eval('({...x}={get a(){delete x;return 42}})');return x.a===42}let ok=f();return ok&&x===5?42:0}outer(5)"#,
        r#"function outer(x){function f(){eval('var x=1');eval('[[x=(delete x,42)]]=[[]]');return x===42}let ok=f();return ok&&x===5?42:0}outer(5)"#,
        r#"function outer(x){function f(){eval('var x=1');eval('({a:{b:x=(delete x,42)}}={a:{}})');return x===42}let ok=f();return ok&&x===5?42:0}outer(5)"#,
        r#"function outer(x){function f(){eval('var x=1');let n=0;let it={[Symbol.iterator](){return this},next(){delete x;return {value:42}},return(){n++;return {}}};eval('[x]=it');return n===1&&x===42}return f()&&x===5?42:0}outer(5)"#,
        r#"function outer(x){function f(){eval('var x=1');let n=0;let it={[Symbol.iterator](){return this},next(){delete x;return {value:42}},return(){n++;throw 2}};try{eval('"use strict";[x]=it')}catch(e){return e instanceof ReferenceError&&n===1&&x===5}}return f()?42:0}outer(5)"#,
        r#"function outer(x){function f(){eval('var x=1');let n=0;let it={[Symbol.iterator](){return this},next(){delete x;throw 42},return(){n++;return {}}};try{eval('[x]=it')}catch(e){return e===42&&n===0&&x===5}}return f()?42:0}outer(5)"#,
    ] {
        stepped::check(src);
    }
}

#[test]
fn with_update_keeps_the_selected_binding_during_conversion() {
    for (op, initial, result) in [
        ("x++", 41, 41),
        ("++x", 41, 42),
        ("x--", 43, 43),
        ("--x", 43, 42),
    ] {
        for expr in [op.to_owned(), format!("eval('{op}')")] {
            stepped::check(&format!(
                r#"
                function outer(x) {{
                    function f() {{
                        eval('var x={{valueOf(){{delete x;return {initial}}}}}');
                        let v;
                        with ({{}}) v={expr};
                        return x===42 && v==={result};
                    }}
                    return f() && x===5 && 42;
                }}
                outer(5)
            "#
            ));
        }
    }
    for src in [
        "let x=5,o={x:{valueOf(){delete o.x;return 41}}};with(o){x++}x===5&&o.x",
        "let x=41,o={x:1,[Symbol.unscopables]:{x:true}};with(o){++x}o.x===1&&x",
        "let x={valueOf(){throw 42}},n;try{with({}){x++}}catch(e){n=e}typeof x==='object'&&n",
    ] {
        stepped::check(src);
    }
}

#[test]
fn nested_eval_preserves_object_environment_order() {
    for body in [
        r##"return (function f(){return eval('typeof f')==='function'?42:0})()"##,
        r##"let o={f:0};with(o){return (function f(){return eval('typeof f')==='function'?42:0})()}"##,
        r##"return (function f(){return eval('eval("typeof f")')==='function'?42:0})()"##,
        r##"var p={x:1};with(p){let x=42;return eval('eval("x")')}"##,
        r##"var p={x:1};with(p){let x=42;return (()=>eval('x'))()}"##,
        r##"var p={x:1};with(p){let x=42;with({})return eval('eval("x")')}"##,
        r##"var p={x:1};with(p){let x=42;with({x:10})return eval('eval("x")')===10?42:0}"##,
        r##"var p={x:1};with(p){let x=42;with({x:10,[Symbol.unscopables]:{x:true}})return eval('eval("x")')}"##,
        r##"var p={x:1};with(p){let x=42;return eval('(()=>eval("x"))()')}"##,
        r##"var x=0,p={x:2};with(p){eval('var x=42;eval("x++")')}return p.x===43&&x===0?42:0"##,
        r##"var x=0,p={x:2};with(p){eval('var x=42')}return p.x"##,
        r##"var x=0,p={x:2};with(p){eval('"use strict";var x=42')}return p.x===2&&x===0?42:0"##,
        r##"var x=0,p={x:2};with(p){eval('let x=42')}return p.x===2&&x===0?42:0"##,
        r##"var x=0,p={x:2};with(p){eval('var x=42;eval("x=43")')}return p.x===43&&x===0?42:0"##,
        r##"var x=0,p={x:2};let g;with(p){g=eval('var x=42;()=>x')}return g()"##,
        r##"var x=0,p={x:2};with(p){let x=4;try{eval('var x=42')}catch(e){if(e instanceof SyntaxError)return 42}}"##,
        r##"var x=0,p={x:2,[Symbol.unscopables]:{x:true}};with(p){eval('var x=42')}return p.x===2?x:0"##,
        r##"var x=0,p={x:2};with(p){eval('var x=42;var y=x')}return y"##,
        r##"var x=0,p={x:2};with(p){eval('var x=42;var y=eval("x")')}return y"##,
        r##"var x=0,p={x:2};with(p){eval('var x=42;var y=(()=>eval("x"))()')}return y"##,
        r##"var x=0,p={x:2};with(p){eval('var x=42;var y=(()=>x)()')}return y"##,
        r##"var x=0,p={x:2};with(p){eval('var x=42;delete x')}return x===0&&!('x' in p)?42:0"##,
        r##"var x=0;let p={x:2};with(p){eval('var x=1')}return x===0&&p.x==1?42:0"##,
        r##"var x=0;let p={x:2};with(p){eval('var [x]=[1]')}return x===0&&p.x==1?42:0"##,
        r##"var x=0;let p={x:2};with(p){eval('var {x}={x:1}')}return x===0&&p.x==1?42:0"##,
        r##"var x=0;let p={x:2};with(p){eval('for(var x of [1]){}')}return x===0&&p.x==1?42:0"##,
        r##"var x=0;let p={x:2};with(p){eval('for(var [x] of [[1]]){}')}return x===0&&p.x==1?42:0"##,
        r##"var x=0;let p={x:2};with(p){eval('for(var {x} of [{x:1}]){}')}return x===0&&p.x==1?42:0"##,
        r##"var x=0;let p={x:2};with(p){eval('for(var x in {1:true}){}')}return x===0&&p.x==1?42:0"##,
        r##"var x=0;let p={x:2};with(p){eval('var [x=(delete p.x,1)]=[]')}return x===0&&p.x==1?42:0"##,
        r##"var x=0;let p={x:2};with(p){eval('var {x=(delete p.x,1)}={}')}return x===0&&p.x==1?42:0"##,
        r##"var x=0;let p={x:2};with(p){eval('var [x]=[1,2]')}return x===0&&p.x==1?42:0"##,
        r##"var x=0;let p={x:2};with(p){eval('var [x=(p[Symbol.unscopables]={x:true},1)]=[]')}return x===0&&p.x==1?42:0"##,
        r##"var x=0;let p={x:2};with(p){eval('var [x]={[Symbol.iterator](){return this},next(){delete p.x;return {value:1}}}')}return x===0&&p.x==1?42:0"##,
    ] {
        stepped::check(&format!("(function(){{{body}}})()"));
    }
}

#[test]
fn eval_variables_shadow_function_expression_names() {
    for body in [
        r##"return (function x(){eval("var x=42");return x})()"##,
        r##"return (function x(){eval("var x=42");return (()=>x)()})()"##,
        r##"return (function x(){eval("var x=41");return ++x})()"##,
        r##"return (function x(){eval("var x=42");return delete x && typeof x==="function"?42:0})()"##,
        r##"return (function x(){try{eval('"use strict";x=1')}catch(e){return e instanceof TypeError?42:0}})()"##,
        r##"return (function x(){eval('x=1');return typeof x==='function'?42:0})()"##,
        r##"return (function x(){eval('var x=41');return eval('"use strict";++x')})()"##,
        r##"return (function x(){eval('var x=42');return eval('delete x && typeof x==="function"')?42:0})()"##,
        r##"return (function x(){let get=()=>eval("x");eval('var x=42');return get()})()"##,
        r##"return (function x(){return eval('var x=41;eval("x+=1")')})()"##,
        r##"{return (function x(){return eval('var x=42;eval("x")')})()}"##,
        r##"with({x:2}){return (function x(){return eval('var [x]=[42];eval("x")')})()}"##,
        r##"with({}){return (function x(){return eval('function x(){return 42};(eval("x"))()')})()}"##,
        r##"let p=new Proxy({x:1},{has(t,k){if(k==='x')throw 1;return k in t}});with(p){let x=42;return eval('eval("x")')}"##,
    ] {
        stepped::check(&format!("(function(){{{body}}})()"));
    }
}

#[test]
fn parameter_closures_keep_their_own_eval_environment() {
    for body in [
        r##"let x=42;return (function (a=()=>x){eval("var x=2");return a()===42&&x===2?42:0})()"##,
        r##"let x=42;return (function (a=()=>eval("x")){eval("var x=2");return a()===42&&x===2?42:0})()"##,
        r##"let x=42;return (function (a=()=>(()=>x)()){eval("var x=2");return a()===42&&x===2?42:0})()"##,
        r##"let x=42;return (function x(a=()=>x){eval("var x=2");return typeof a()==="function"?42:0})()"##,
        r##"let x=42;return (function x(a=()=>eval("x")){eval("var x=2");return typeof a()==="function"?42:0})()"##,
        r##"let x=42;return (function x(a=()=>(()=>x)()){eval("var x=2");return typeof a()==="function"?42:0})()"##,
        r##"let x=42;return (function(a=1,f=()=>a+x){eval("var x=2");a=0;return f()})()"##,
        r##"let x=42;return (function(a=()=>x,b=eval("0")){eval("var x=2");return a()})()"##,
        r##"return (function(a=eval("var x=42"),b=()=>x){eval("var x=2");return b()})()"##,
        r##"return (function (a=eval("var x=42"),get=()=>x){return x})()"##,
        r##"return (function (a=eval("var x=41"),get=()=>x){return ++x})()"##,
        r##"return (function (a=eval("var x=41"),get=()=>x){return eval("++x")})()"##,
        r##"return (function (a=eval("var x=42"),get=()=>x){eval("var x=2");return get()})()"##,
        r##"return (function (a=eval("var x=42"),get=()=>x){eval("var x=2");delete x;return x})()"##,
        r##"return (function (a=eval("var x=42"),get=()=>x){x=(eval("var x=2"),42);return get()})()"##,
        r##"return (function (a=eval("var x=41"),get=()=>x){x+=(eval("var x=2"),1);return get()})()"##,
        r##"return (function (a=eval("var x=42"),get=()=>x){eval("var x=2");return x===2&&get()===42?42:0})()"##,
        r##"return (function x(a=eval("var x=42"),get=()=>x){return x})()"##,
        r##"return (function x(a=eval("var x=41"),get=()=>x){return ++x})()"##,
        r##"return (function x(a=eval("var x=41"),get=()=>x){return eval("++x")})()"##,
        r##"return (function x(a=eval("var x=42"),get=()=>x){eval("var x=2");return get()})()"##,
        r##"return (function x(a=eval("var x=42"),get=()=>x){eval("var x=2");delete x;return x})()"##,
        r##"return (function x(a=eval("var x=42"),get=()=>x){x=(eval("var x=2"),42);return get()})()"##,
        r##"return (function x(a=eval("var x=41"),get=()=>x){x+=(eval("var x=2"),1);return get()})()"##,
        r##"return (function x(a=eval("var x=42"),get=()=>x){eval("var x=2");return x===2&&get()===42?42:0})()"##,
    ] {
        stepped::check(&format!("(function(){{{body}}})()"));
    }
}

#[test]
fn eval_declarations_hide_formals_but_assignments_mutate_them() {
    for body in [
        r##"return (function(x=42,get=()=>x){{eval('var x=2')}return get()===42&&x===2?42:0})()"##,
        r##"return (function(x=42,get=()=>eval("x")){with({}){eval('var x=2')}return get()===42&&x===2?42:0})()"##,
        r##"return (function(x=42,get=()=>x){{eval('var [x]=[2]')}return get()===42&&x===2?42:0})()"##,
        r##"return (function(x=42,get=()=>eval("x")){with({}){eval('var [x]=[2]')}return get()===42&&x===2?42:0})()"##,
        r##"return (function(x=42,get=()=>x){{eval('function x(){return 2}')}return get()===42&&x()===2?42:0})()"##,
        r##"return (function(x=42,get=()=>eval("x")){with({}){eval('function x(){return 2}')}return get()===42&&x()===2?42:0})()"##,
        r##"return (function(x=41,get=()=>x){x=42;return get()===42&&eval("x")===42?42:0})()"##,
        r##"return (function(x=41,get=()=>x){eval("x=42");return get()===42&&eval("x")===42?42:0})()"##,
        r##"return (function(x=41,get=()=>x){(()=>x=42)();return get()===42&&eval("x")===42?42:0})()"##,
        r##"return (function(x=41,get=()=>x){x++;return get()===42&&eval("x")===42?42:0})()"##,
        r##"return (function(x=41,get=()=>x){eval("++x");return get()===42&&eval("x")===42?42:0})()"##,
        r##"return (function(x=41,get=()=>x){eval("var x=1");delete x;x=42;return get()===42&&eval("x")===42?42:0})()"##,
        r##"return (function(x=41,get=()=>x){eval("var x=1");eval("delete x");x=42;return get()===42&&eval("x")===42?42:0})()"##,
    ] {
        stepped::check(&format!("(function(){{{body}}})()"));
    }
}

#[test]
fn only_parameter_expressions_separate_eval_declarations() {
    for body in [
        r##"return (function(x){eval("var arguments=2");return (delete arguments)===false?42:0})(42)"##,
        r##"return (function(x){eval("var x=2");return (delete x)===false?42:0})(42)"##,
        r##"return (function(x=1){eval("var arguments=2");return (delete arguments)===true?42:0})(42)"##,
        r##"return (function(x=1){eval("var x=2");return (delete x)===true?42:0})(42)"##,
        r##"return (function({x}){eval("var arguments=2");return (delete arguments)===false?42:0})({x:42})"##,
        r##"return (function({x}){eval("var x=2");return (delete x)===false?42:0})({x:42})"##,
        r##"return (function({x=1}){eval("var arguments=2");return (delete arguments)===true?42:0})({x:42})"##,
        r##"return (function({x=1}){eval("var x=2");return (delete x)===true?42:0})({x:42})"##,
        r##"return (function([x]){eval("var arguments=2");return (delete arguments)===false?42:0})([42])"##,
        r##"return (function([x]){eval("var x=2");return (delete x)===false?42:0})([42])"##,
        r##"return (function([x=1]){eval("var arguments=2");return (delete arguments)===true?42:0})([42])"##,
        r##"return (function([x=1]){eval("var x=2");return (delete x)===true?42:0})([42])"##,
        r##"return (function(...x){eval("var arguments=2");return (delete arguments)===false?42:0})(42)"##,
        r##"return (function(...x){eval("var x=2");return (delete x)===false?42:0})(42)"##,
        r##"return (function({["x"]:x}){eval("var x=2");return (delete x)===true?42:0})({x:42,a:{x:42}})"##,
        r##"return (function({"x":x}){eval("var x=2");return (delete x)===false?42:0})({x:42,a:{x:42}})"##,
        r##"return (function({a:{x}}){eval("var x=2");return (delete x)===false?42:0})({x:42,a:{x:42}})"##,
        r##"return (function({a:{x=1}}){eval("var x=2");return (delete x)===true?42:0})({x:42,a:{x:42}})"##,
        r##"return (function({a:{["x"]:x}}){eval("var x=2");return (delete x)===true?42:0})({x:42,a:{x:42}})"##,
        r##"return (function(x=42,get=()=>arguments){eval('var arguments=2');return get()[0]===42&&arguments===2?42:0})(42)"##,
        r##"return (function(x=42,get=()=>arguments){eval('var [arguments]=[2]');return get()[0]===42&&eval("arguments")===2?42:0})(42)"##,
        r##"return (function(x=42,get=()=>arguments){eval('function arguments(){return 2}');return get()[0]===42&&((()=>arguments)())()===2?42:0})(42)"##,
        r##"return (function(x=42,get=()=>eval("arguments")){eval('var [arguments]=[2]');return get()[0]===42&&arguments===2?42:0})(42)"##,
        r##"return (function(x=42,get=()=>eval("arguments")){eval('function arguments(){return 2}');return get()[0]===42&&(eval("arguments"))()===2?42:0})(42)"##,
    ] {
        stepped::check(&format!("(function(){{{body}}})()"));
    }
}

#[test]
fn dynamic_variables_precede_only_outer_object_environments() {
    for body in [
        r##"with({x:1}){return (function(){{eval('var x=42');return x}})()}"##,
        r##"with({x:1}){return (function(){{eval('function x(){return 42}');return (x)()}})()}"##,
        r##"with({x:1}){return (function(){{eval('var x=42');return eval("x")}})()}"##,
        r##"with({x:1}){return (function(){{eval('function x(){return 42}');return (eval("x"))()}})()}"##,
        r##"with({x:1}){return (function(){{eval('var x=42');return (()=>x)()}})()}"##,
        r##"with({x:1}){return (function(){{eval('function x(){return 42}');return ((()=>x)())()}})()}"##,
        r##"with({x:1}){return (function(){{eval('var x=42');return (()=>eval("x"))()}})()}"##,
        r##"with({x:1}){return (function(){{eval('function x(){return 42}');return ((()=>eval("x"))())()}})()}"##,
        r##"with(new Proxy({x:0},{has(t,k){if(k==='x')throw 1;return k in t}})){return (function(){eval('var x=42');return x})()}"##,
        r##"with(new Proxy({x:0},{has(t,k){if(k==='x')throw 1;return k in t}})){return (function(){eval('var [x]=[42]');return eval("x")})()}"##,
        r##"with(new Proxy({x:0},{has(t,k){if(k==='x')throw 1;return k in t}})){return (function(){eval('var x=41');return ++x})()}"##,
        r##"with(new Proxy({x:0},{has(t,k){if(k==='x')throw 1;return k in t}})){return (function(){eval('var [x]=[41]');x+=1;return x})()}"##,
        r##"with(new Proxy({x:0},{has(t,k){if(k==='x')throw 1;return k in t}})){return (function(){eval('var x=41');return eval("x+=1;x")})()}"##,
        r##"with(new Proxy({x:0},{has(t,k){if(k==='x')throw 1;return k in t}})){return (function(){eval('var [x]=[42]');return eval("eval(\"x\")")})()}"##,
        r##"with(new Proxy({x:0},{has(t,k){if(k==='x')throw 1;return k in t}})){return (function(){eval('var x=42');return delete x?42:0})()}"##,
        r##"with({x:42}){return (function(){eval("var x=41");with({x:42}){return x}})()}"##,
        r##"with({x:42}){return (function(){eval("var x=41");return x+1})()}"##,
        r##"with({x:42}){return (function(){eval("var x=41");with({x:1,[Symbol.unscopables]:{x:true}}){return eval("x")+1}})()}"##,
        r##"with({x:42}){return (function(){eval("var x=41");delete x;return (()=>x)()})()}"##,
        r##"with({x:42}){return (function(){eval("var x=41");with({x:42}){return (()=>eval("x"))()}})()}"##,
        r##"with({x:42}){return (function(){eval("var x=41");return (()=>eval("x"))()+1})()}"##,
    ] {
        stepped::check(&format!("(function(){{{body}}})()"));
    }
}

#[test]
fn deleted_eval_binding_keeps_its_assignment_base() {
    // A saved declarative reference cannot fall through to globalThis.
    // A computed RHS of a destructuring assignment precedes target lookup.
    for assignment in [
        "v=(drop(),42)",
        "v+=(drop(),41)",
        "v&&=(drop(),42)",
        "[v=(drop(),42)]=[]",
        "({v=(drop(),42)}={})",
    ] {
        for (directive, result) in [("", "v===42"), ("'use strict';", "caught && v===7")] {
            stepped::check(&format!(
                r#"
                globalThis.v=7;
                (function() {{
                    eval("var v=1");
                    function drop() {{ delete v }}
                    let caught=false;
                    try {{ (function() {{ {directive} {assignment} }})() }}
                    catch (e) {{ caught=e instanceof ReferenceError }}
                    return {result} && globalThis.v===7 ? 42 : 0
                }})()
            "#
            ));
        }
    }
    stepped::check(
        r#"
        globalThis.v=7;
        (function() {
            eval("var v=1");
            function drop() { delete v }
            (function() { "use strict"; [v]=[(drop(),42)] })();
            return globalThis.v
        })()
    "#,
    );
}
