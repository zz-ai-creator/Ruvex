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
