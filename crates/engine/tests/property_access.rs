#[path = "support/stepped.rs"]
mod stepped;

use stepped::check;

#[test]
fn insert_before() {
    check(r#"let p={label:20};let r=p.label;p[4]=1;p.label+=2;r+p.label"#);
}

#[test]
fn erase_before() {
    check(r#"let p={a:1,b:3,c:20,d:21};let x=p.c;delete p.b;p.c+=2;x+p.c"#);
}

#[test]
fn readd_after() {
    check(r#"let p={a:1,b:20,c:3};let x=p.b;delete p.b;p.b=22;p.b+x"#);
}

#[test]
fn switch_receiver() {
    check(
        r#"function f(p){p.value+=1;return p.value}let a={value:20},b={a:1,b:2,value:20};f(a)+f(b)"#,
    );
}

#[test]
fn keys_collide() {
    check(
        r#"let a={ab:2,ac:1,abc:3,abcd:4,abcde:5,abcdef:6};let s=0;for(let i=0;i<2;i++){s+=a.ac+a.ab+a.abc+a.abcd+a.abcde+a.abcdef}s"#,
    );
}

#[test]
fn non_ascii() {
    check(
        r#"let a={'\ud800':10,'\ud801':11};let r=a['\ud800']+a['\ud801'];delete a['\ud800'];a['\ud800']=10;r+a['\ud800']+a['\ud801']"#,
    );
}

#[test]
fn data_to_accessor() {
    check(r#"let p={q:20};let x=p.q;Object.defineProperty(p,'q',{get(){return 22}});p.q+x"#);
}

#[test]
fn setter_replacement() {
    check(r#"let p={q:21};let x=p.q;Object.defineProperty(p,'q',{set(v){x+=v}});p.q=21;x"#);
}

#[test]
fn inherited_write() {
    check(
        r#"let a={set v(x){this.out=x}};let o=Object.create(a);Object.defineProperty(o,'v',{value:20,configurable:true});let x=o.v;delete o.v;o.v=22;x+o.out"#,
    );
}

#[test]
fn frozen_strict() {
    check(
        r#"'use strict';let o={p:41};let v=o.p;Object.freeze(o);try{o.p=0}catch(e){if(e instanceof TypeError)v++}v"#,
    );
}

#[test]
fn mapped_parameter() {
    check(r#"function f(a){let x=arguments[0];a+=2;return arguments[0]+x}f(20)"#);
}

#[test]
fn proxy_record() {
    check(
        r#"let o={q:10};let r=o.q;let p=new Proxy(o,{get(t,k){return t[k]*2},set(t,k,v){t[k]=v;return true}});p.q=16;p.q+r"#,
    );
}

#[test]
fn symbol_suffix() {
    check(r#"let k=Symbol(),p={q:20};p[k]=1;let x=p.q;delete p.q;p.q=21;p.q+x+p[k]"#);
}

#[test]
fn array_length() {
    check(
        r#"let p={length:20},a=[1,2,3];let n=p.length;a.length=2;p.length=20;n+a.length+p.length"#,
    );
}

#[test]
fn deferred_member() {
    check(
        r#"let a={join:20};let n=a.join;let f=Array.prototype.join;typeof f==='function'?n+22:0"#,
    );
}

#[test]
fn write_object() {
    check(r#"let a={p:1};a.p={n:42};let r=a.p;a.p=null;r.n"#);
}

#[test]
fn repeat_key() {
    check(
        r#"function read(x){return x.cost}let a={cost:1},b={v:9,cost:2};let n=0;for(let i=0;i<14;i++){n+=read(a)+read(b)}n"#,
    );
}

#[test]
fn signed_shift() {
    check(r#"let n=-84; n>>=33; -n"#);
}

#[test]
fn unsigned_wrap() {
    check(r#"let n=-4294967254.9; n>>>0"#);
}

#[test]
fn large_shift() {
    check(r#"let n=9223372036854777856; ((n|0)===2048&&(n>>>10)===2)?42:0"#);
}

#[test]
fn coercion_order() {
    check(
        r#"let log=0,a={valueOf(){log=log*10+4;return 7}},b={valueOf(){log=log*10+2;return 5}};let n=a^b;n===2?log:0"#,
    );
}

#[test]
fn throwing_lhs() {
    check(r#"let n=0;try{({valueOf(){n=42;throw 7}})&({valueOf(){n=8}})}catch(e){}n"#);
}

#[test]
fn number_bigint() {
    check(r#"let n=0;try{n=1n|5}catch(e){if(e instanceof TypeError)n=42}n"#);
}

#[test]
fn bigint_signed() {
    check(r#"let n=-84n;Number(-(n>>1n))"#);
}

#[test]
fn bigint_unsigned() {
    check(r#"let n=0;try{n=84n>>>1n}catch(e){if(e instanceof TypeError)n=42}n"#);
}

#[test]
fn nonfinite() {
    check(r#"let x=Infinity,y=NaN;42+(x|y)+(y>>>-1)"#);
}

#[test]
fn double_complement() {
    check(r#"let n=42.9;~~n"#);
}

#[test]
fn negative_zero() {
    check(r#"let n=-0;Object.is(n<<0,0)&&Object.is(n>>>0,0)?42:0"#);
}

#[test]
fn detached_bytelength() {
    check(
        r#"let b=new ArrayBuffer(4);let v=new DataView(b,1,2);b.transfer();let n=0;try{n=v.byteLength}catch(e){n=e instanceof TypeError?42:0}n"#,
    );
}

#[test]
fn auto_bytelength() {
    check(
        r#"let b=new ArrayBuffer(5,{maxByteLength:7});let v=new DataView(b,2);b.resize(1);let n=0;try{n=v.byteLength}catch(e){n=e instanceof TypeError?40:0}b.resize(4);n+v.byteLength"#,
    );
}

#[test]
fn fixed_bytelength() {
    check(
        r#"let b=new ArrayBuffer(5,{maxByteLength:7});let v=new DataView(b,2,2);b.resize(1);let n=0;try{n=v.byteLength}catch(e){n=e instanceof TypeError?40:0}b.resize(4);n+v.byteLength"#,
    );
}

#[test]
fn detached_byteoffset() {
    check(
        r#"let b=new ArrayBuffer(4);let v=new DataView(b,1,2);b.transfer();let n=0;try{n=v.byteOffset}catch(e){n=e instanceof TypeError?42:0}n"#,
    );
}

#[test]
fn auto_byteoffset() {
    check(
        r#"let b=new ArrayBuffer(5,{maxByteLength:7});let v=new DataView(b,2);b.resize(1);let n=0;try{n=v.byteOffset}catch(e){n=e instanceof TypeError?40:0}b.resize(4);n+v.byteOffset"#,
    );
}

#[test]
fn fixed_byteoffset() {
    check(
        r#"let b=new ArrayBuffer(5,{maxByteLength:7});let v=new DataView(b,2,2);b.resize(1);let n=0;try{n=v.byteOffset}catch(e){n=e instanceof TypeError?40:0}b.resize(4);n+v.byteOffset"#,
    );
}

#[test]
fn take_large() {
    check(
        r#"let log=0;let p={get next(){log+=2;return function(){return {done:true}}},return(){log=0;return {}}};Iterator.prototype.take.call(p,{valueOf(){log=40;return 9007199254740992}});log"#,
    );
}

#[test]
fn take_invalid() {
    check(
        r#"let n=0,p={get next(){n=-10},return(){n+=2;return {}}};try{Iterator.prototype.take.call(p,NaN)}catch(e){if(e instanceof RangeError)n+=40}n"#,
    );
}

#[test]
fn drop_large() {
    check(
        r#"let log=0;let p={get next(){log+=2;return function(){return {done:true}}},return(){log=0;return {}}};Iterator.prototype.drop.call(p,{valueOf(){log=40;return 9007199254740992}});log"#,
    );
}

#[test]
fn drop_invalid() {
    check(
        r#"let n=0,p={get next(){n=-10},return(){n+=2;return {}}};try{Iterator.prototype.drop.call(p,NaN)}catch(e){if(e instanceof RangeError)n+=40}n"#,
    );
}

#[test]
fn inherited_caller() {
    check(r#"function f(){}let n=0;try{n=f.caller}catch(e){if(e instanceof TypeError)n=42}n"#);
}

#[test]
fn thrower_descriptor() {
    check(
        r#"let a=Object.getOwnPropertyDescriptor(Function.prototype,"caller");let b=Object.getOwnPropertyDescriptor(Function.prototype,"arguments");a.get===a.set&&a.get===b.get&&b.get===b.set&&a.configurable&&!a.enumerable?42:0"#,
    );
}

#[test]
fn restricted_caller_access_does_not_expose_invoking_frames() {
    for call in ["f()", "f.call(null)", "f.apply()", "f.bind(null)()"] {
        check(&format!(
            "function g(){{return arguments.callee.caller}}function f(){{return g()}}function invoke(){{'use strict';return {call}}}try{{invoke()}}catch(e){{e instanceof TypeError&&42}}"
        ));
    }
}

#[test]
fn lexical_functions_are_instantiated_at_block_entry() {
    for src in [
        "'use strict';{f(); function f(){return 42}}",
        "let f=0;{function f(){return 42} f()}",
        "let f=42;{function f(){return 0}} f",
        "function outer(){let x=40;{return f();function f(){return x+2}}}outer()",
        "let a=[];for(let i=0;i<3;i++){let x=i;a.push(f);function f(){return x}}a[0]()*100+a[1]()*40+a[2]()",
        "let n=0;{function f(){return g()}function g(){return 42}n=f()}n",
        "let n=0;switch(1){case 1:n=f();break;case 2:function f(){return 42}}n",
        "function x(){return 40}let y=x();{function x(){return 2} y+=x()}y",
        "42;{function g(){}}",
        "let f;try{throw 42}catch(e){f=g;function g(){return e}}f()",
        "let a;{a=f;function f(){return f===a&&42}}a()",
        "{function* g(){yield 42}g().next().value}",
    ] {
        check(src)
    }
}

#[test]
fn sloppy_block_functions_update_only_eligible_variable_bindings() {
    for src in [
        "{function f(){return 42}}f()",
        "function foo(){let a=f;{function f(){return 42}}return a===undefined&&f()}foo()",
        "function foo(x){{function x(){return 2}}return x}foo(42)",
        "let f=42;{function f(){return 0}}f",
        "'use strict';{function g(){return 1}}typeof g==='undefined'&&42",
        "var f=42;if(false){function f(){return 0}}f",
        "var f=1;{f=42;function f(){}}f",
        "function outer(){var f=42;{return read();function f(){return 0}}function read(){return f}}outer()",
        "let a;{a=f;function f(){return 42}}a===f&&f()",
    ] {
        check(src)
    }
}

#[test]
fn block_functions_respect_parameter_and_lexical_conflicts() {
    for src in [
        "function run(){try{throw 0}catch(f){{function f(){return 42}}}return f()}run()",
        "function run(arguments){{function arguments(){}}return arguments}run(42)",
        "function run(){{function arguments(){return 42}}return arguments()}run()",
        "function run(){let x;{x=f;function f(){return 0}function f(){return 42}}return x()}run()",
        "function run(){let f=42;{let f;{function f(){return 0}}}return f}run()",
    ] {
        check(src)
    }
    for src in [
        "'use strict';{function f(){}function f(){}}",
        "{function f(){}function* f(){}}",
        "{let f;function f(){}}",
        "{function f(){}var f}",
        "try{}catch(f){function f(){}}",
    ] {
        assert!(ruvex_engine::compile_script(src).is_err(), "{src}");
    }
}
