#[path = "support/stepped.rs"]
mod stepped;
use stepped::check;

#[test]
fn ordered_keys_with_live_descriptors_and_no_get() {
    for source in [
        "let s='';for(var k in {z:1,3:0,1:0,'01':1,'':1})s+=':'+k;s===':1:3:z:01:'&&42",
        "let a=[0,,1];a.x=3;let s='';for(const k in a)s+=k;s==='02x'&&42",
        "let n=0;let a={get x(){throw 1},get y(){n++}};for(var k in a)n+=21;n",
        "let p={x:0,y:0};let a=Object.create(p);Object.defineProperty(a,'x',{value:3});let s='';for(var k in a)s+=k;s==='y'&&42",
        "let a={x:0,y:1,z:2};let s='';for(var k in a){delete a.y;s+=k}s==='xz'&&42",
        "let s='';for(var k in {__proto__:{z:1},x:1,z:3})s+=k;s==='xz'&&42",
        "let a={x:0};let s='';for(var k in a){s+=k;a.y=1}s==='x'&&42",
        r"let s='';for(const k in 'a\uD83C\uDF31')s+=k;s==='012'&&42",
        "let n=42;for(let k in null)n++;for(const k in undefined)n++;n",
        "let n=0;Number.prototype.x=42;for(var k in 1)n+=Number.prototype[k];n",
        "Boolean.prototype.zz=42;for(let k in false)Boolean.prototype[k]",
        "String.prototype.x=1;let s='';for(let k in 'ab')s+=k;s==='01x'&&42",
        "function f(){let s='';for(let k in arguments)s+=k;return s==='01'&&42}f(1,2)",
        r"let s='';for(var k in {'\ud800':1,'\0':0})s+=k;s==='\ud800\0'&&42",
    ] {
        check(source)
    }
}

#[test]
fn declaration_lifetimes_and_order_of_reference_evaluation() {
    for source in [
        "let x='outer';let a=[];for(let x in {a:1,b:2})a.push(()=>x);x==='outer'&&a[0]()==='a'&&a[1]()==='b'&&42",
        "let a=[];for(const k in {x:1,y:1})a.push(()=>k);a[0]()==='x'&&a[1]()==='y'&&42",
        "let a=[];for(var k in {x:1,y:1})a.push(()=>k);a[0]()==='y'&&a[1]()==='y'&&42",
        "let x=42;let n=0;try{for(let x in x)n++}catch(e){if(e instanceof ReferenceError)n=x}n",
        "let f;for(let k in (f=()=>k,{a:1})){}try{f()}catch(e){e instanceof ReferenceError&&42}",
        "let s='';let i=0;let o={set x(v){s+=v}};for(o[(i++,'x')] in {a:1,b:2}){}s==='ab'&&i===2&&42",
        "let x=42;for(x in null){}x",
        "let n=0;for(let i=0;i<2;i++){for(const k in {a:0,b:0}){n+=10}n++}n",
        "let n=0;for(const k in {x:1}){try{k='a'}catch(e){if(e instanceof TypeError)n=42}}n",
        "let s='';for(let k in {a:0,b:0}){for(let k in {c:1})s+=k;s+=k}s==='cacb'&&42",
        "function f(){var k;function put(){k='y'}for(k in {x:1}){put();if(k==='y')return 42}}f()",
        "for(unbound in {x:42}){}unbound==='x'&&42",
    ] {
        check(source)
    }
}

#[test]
fn transfers_completion_and_nested_discriminants() {
    for source in [
        "for(let k in {x:1,y:2})42",
        "function f(){for(var k in {x:1}){try{return 42}finally{1}}}f()",
        "let s='';for(const k in {a:1,b:1,c:1}){try{if(k==='a')continue;s+=k;break}finally{s+='!'}}s==='!b!'&&42",
        "let s='';for(let k in {a:1,b:2}){switch(k){case 'a':continue;default:s+=k}}s==='b'&&42",
        "let s='';switch(1){case 1:for(var k in {a:1,b:2}){s+=k;break}break;default:s='x'}s==='a'&&42",
        "let n=0;try{for(var x in {a:1,b:1}){n++;throw 41}}catch(e){n+=e}n",
        "let n=0;function f(){n++;return {x:1,y:1}}for(var k in f())n+=20;n+1",
    ] {
        check(source)
    }
}

#[test]
fn malformed_heads_fail_before_execution() {
    for source in [
        "for(let a,b in {}){}",
        "for(const a=1 in {}){}",
        "'use strict';for(var a=1 in {}){}",
        "for(let a in {}){var a}",
        "'use strict';for(eval in {}){}",
        "for(const a;false;){}",
        "for((1+2) in {}){}",
    ] {
        assert!(ruvex_engine::compile_script(source).is_err(), "{source}");
    }
}

#[test]
fn global_keys_follow_declaration_order_and_hide_lexical_names() {
    for source in [
        "var z;let s='';for(var k in this)s+=k;var a;function f(){}s==='fzka'&&42",
        "'use strict';let s='';for(const k in this)s+=k;var last;s==='last'&&42",
        "function scan(x){let s='';for(let k in x)s+=k;return s}var x;scan(this)==='scanx'&&42",
        "let hidden=0;Object.prototype.hidden=1;let s='';for(let k in this)s+=k;s==='hidden'&&42",
        "function a(){}function b(){}function a(){}var a;let s='';for(let k in this)s+=k;s==='ba'&&42",
    ] {
        check(source);
    }
}
