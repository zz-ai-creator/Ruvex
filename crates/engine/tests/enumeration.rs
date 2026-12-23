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
        "for(var a=1 of []){}",
        "for(let a=1 in {}){}",
        "for(var [a]=[] in {}){}",
        "for(var {a}={} in {}){}",
        "for(var a=1,b in {}){}",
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

#[test]
fn iterable_bindings_and_observable_order() {
    for src in [
        "let sum=0;for(const x of [20,22])sum+=x;sum",
        "let sum=0;for(let x of [41,,])sum+=x===undefined?1:x;sum",
        "let a=[40];let s=0;for(let x of a){s+=x;if(x===40)a.push(2)}s",
        "let a=[];for(let x of [40,2])a.push(()=>x);a[0]()+a[1]()",
        "let a=[];for(const x of [40,2])a.push(()=>x);a[0]()+a[1]()",
        "let a=[];for(var x of [2,21])a.push(()=>x);a[0]()+a[1]()",
        "let x=42;try{for(let x of x){}}catch(e){e instanceof ReferenceError&&x}",
        "let f;for(const k of (f=()=>k,[1])){}try{f()}catch(e){e instanceof ReferenceError&&42}",
        "let x=1;for(x of [42]){}x",
        "let a={};let i=0;for(a[i++] of [40,2]){}a[0]+a[1]",
        "let n=0;let a={set x(v){n+=v}};for(a.x of [37,5]){}n",
        "let s=0;for(let x of new Uint8Array([40,2]))s+=x;s",
        "let n=0;for(let x of 'a\\uD83C\\uDF31')n+=21;n",
        "function f(){let n=0;for(let x of arguments)n+=x;return n}f(40,2)",
        "let s=0;for(let x of Iterator.from([20,1]).map(v=>v*2))s+=x;s",
        "let Symbol=0;for(let v of [42])v",
        "let k=Symbol.iterator;Symbol=undefined;let a={};a[k]=()=>[42].values();for(const v of a)v",
        "let b=0;for(let x of [1,2])for(let y in {a:1,b:1})for(let z of [3,4])b+=x*z;b",
        "let sum=0;for(let x of [1,2,3]){if(x===2)continue;sum+=x}sum+38",
        "for(let x of [1,2,42])x",
        "for(const of of [42])of",
        "let async;for((async) of [42]);async",
        "let async={};for(async.x of [42]);async.x",
        "var let={};for((let).x of [42]);let.x",
        "let x=0;for(x of (0,[42])){}x",
        "let s=0;for(const x of [42])try{x=1}catch(e){if(e instanceof TypeError)s=x}s",
        "let p=Object.create([40,2]);let n=0;for(let x of p)n+=x;n",
        "let n=0;let a={};a[Symbol.iterator]=function(){n++;return [40,1].values()};for(let x of a)n+=x;n",
        "let i=0;let a={get next(){i++;return function(){return {done:i++>1,value:39}}}};a[Symbol.iterator]=()=>a;for(let x of a){}i+39",
        "let i=0;let a={next(){this.next=1;return {done:++i>1,value:40}}};a[Symbol.iterator]=()=>a;for(let x of a){}i+40",
        "let n=0;let a={next(){return {done:{},get value(){throw 0}}}};a[Symbol.iterator]=()=>a;for(let x of a)n++;n+42",
    ] {
        check(src);
    }
}

#[test]
fn iterator_cleanup_abrupt_and_normal() {
    for src in [
        "let n=0;let a={next(){return {}},return(){n++;return 0}};a[Symbol.iterator]=()=>a;try{for(let x of a)throw 41}catch(e){e+n}",
        "let a={next(){return {}},get return(){throw 42}};a[Symbol.iterator]=()=>a;try{for(let x of a)break}catch(e){e}",
        "let n=0;let a={next(){return {}},return(){n++;return {}}};a[Symbol.iterator]=()=>a;let x=1;for(let k of a){try{break}finally{if(n===0){n=1;continue}}}n+40",
        "let n=0;let a={next(){return {value:1}},return(){n++;return {}}};a[Symbol.iterator]=()=>a;for(let x of a)break;n+41",
        "let n=0;let a={next(){return {value:1}},return(){n++;return {}}};a[Symbol.iterator]=()=>a;for(const x of a){if(++n===1)continue;break}n+39",
        "let n=0;let a={next(){return {done:true}},get return(){n++;throw 1}};a[Symbol.iterator]=()=>a;for(let x of a){}n+42",
        "let n=0;let a={next(){return {value:1}},return(){n++;return {}}};a[Symbol.iterator]=()=>a;function f(){for(let x of a)return 41}f()+n",
        "let n=0;let a={next(){return {value:1}},return(){n++;return {}}};a[Symbol.iterator]=()=>a;function f(b){for(let x of a){if(b)break;return 20}return 20}f(true)+f(false)+n",
        "let n=0;let a={next(){return {value:1}},return(){n++;throw 3}};a[Symbol.iterator]=()=>a;try{for(let x of a)throw 41}catch(e){e+n}",
        "let n=0;let a={next(){return {value:1}},get return(){n++;throw 3}};a[Symbol.iterator]=()=>a;try{for(let x of a)throw {k:41}}catch(e){e.k+n}",
        "let n=0;let a={next(){return {value:1}},return(){throw 42}};a[Symbol.iterator]=()=>a;try{for(let x of a)break}catch(e){e}",
        "let n=0;let a={next(){return {value:1}},return(){throw 42}};a[Symbol.iterator]=()=>a;function f(){for(let x of a)return 1}try{f()}catch(e){e}",
        "let a={next(){return {}},return(){return 0}};a[Symbol.iterator]=()=>a;try{for(let x of a)break}catch(e){e instanceof TypeError&&42}",
        "let a={next(){return {}},return:null};a[Symbol.iterator]=()=>a;for(let x of a)break;42",
        "let a={next(){return {}},return:1};a[Symbol.iterator]=()=>a;try{for(let x of a)break}catch(e){e instanceof TypeError&&42}",
        "let n=0;let a={next(){return {}},return(){n++;return {}}};a[Symbol.iterator]=()=>a;let o={set x(v){throw 41}};try{for(o.x of a){}}catch(e){e+n}",
        "let n=0;let a={next(){return {}},return(){n++;return {}}};a[Symbol.iterator]=()=>a;try{for(const x of a){x=1}}catch(e){e instanceof TypeError&&41+n}",
        "let s='';let a={next(){return {}},return(){s+='r';return {}}};a[Symbol.iterator]=()=>a;try{for(let x of a)try{break}finally{s+='i'}}finally{s+='o'}s==='iro'&&42",
        "let n=0;let a={next(){return {}},return(){n++;return {}}};a[Symbol.iterator]=()=>a;for(let x of a){switch(x){default:break}if(++n===1)continue;break}n+39",
        "let n=0;let a={next(){return {}},return(){n++;return {}}};a[Symbol.iterator]=()=>a;function f(){for(let x of a)for(let y of a)return 40}f()+n",
        "let n=0;let a={next(){return {}},return(){n++;return {}}};a[Symbol.iterator]=()=>a;function f(){try{for(let x of a)try{return 39}finally{n++}}finally{n++}}f()+n",
        "let n=0;let a={next(){return {}},return(){n++;return {}}};a[Symbol.iterator]=()=>a;for(let x of a){try{if(++n===1)continue;break}finally{n+=2}}n+35",
    ] {
        check(src);
    }
}

#[test]
fn iterator_failures_before_binding() {
    for src in [
        "try{for(const x of null){}}catch(e){e instanceof TypeError&&42}",
        "try{for(const x of {}){}}catch(e){e instanceof TypeError&&42}",
        "let a={};a[Symbol.iterator]=()=>42;try{for(let x of a){}}catch(e){e instanceof TypeError&&42}",
        "let a={next(){return 42}};a[Symbol.iterator]=()=>a;try{for(let x of a){}}catch(e){e instanceof TypeError&&42}",
        "let n=0;let a={get next(){throw 42},return(){n++;return {}}};a[Symbol.iterator]=()=>a;try{for(let x of a){}}catch(e){e+n}",
        "let n=0;let a={next(){throw 42},return(){n++;return {}}};a[Symbol.iterator]=()=>a;try{for(let x of a){}}catch(e){e+n}",
        "let n=0;let a={next(){return {get done(){throw 42}}},return(){n++;return {}}};a[Symbol.iterator]=()=>a;try{for(let x of a){}}catch(e){e+n}",
        "let n=0;let a={next(){return {get value(){throw 42}}},return(){n++;return {}}};a[Symbol.iterator]=()=>a;try{for(let x of a){}}catch(e){e+n}",
    ] {
        check(src);
    }
}

#[test]
fn invalid_value_loop_heads_are_rejected() {
    for src in [
        "for(let a,b of []){}",
        "for(let a=1 of []){}",
        "for(var a=1 of []){}",
        "for(const a=1 of []){}",
        "for(let a of []){var a}",
        "'use strict';for(eval of []){}",
        "for(a of [],[]){}",
        "for(async of []){}",
        "for(let.x of []){}",
        "for(let of []){}",
        "for((1+2) of []){}",
    ] {
        assert!(ruvex_engine::compile_script(src).is_err(), "{src}");
    }
}

#[test]
fn sloppy_for_in_initializer_runs_once_before_the_source() {
    for source in [
        "for(var a=42 in {});a",
        "let n=0,v;for(var k=++n in (v=k,{a:0,b:1}))n++;n===3&&v===1&&k==='b'&&42",
        "let x;for(var k=42 in (x=()=>k,null));x()",
        "let n=0;try{for(var k=(()=>{throw 42})() in (++n,{}));}catch(e){n+=e};n",
        "let n=0;try{for(var k=42 in (()=>{throw 1})());}catch(e){n=k};n",
        "let o={k:0};with(o){for(var k=42 in {});}o.k===42&&k===undefined&&42",
        "function f(){for(var k=42 in null);return k};f()",
        "for(var k=function(){} in {});k.name==='k'&&42",
        "var n=0;for(var k=++n in {x:1,y:2}){if(k==='x')continue;n+=41};n",
    ] {
        check(source);
    }
}
