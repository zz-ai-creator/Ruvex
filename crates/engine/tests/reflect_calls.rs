#[path = "support/stepped.rs"]
mod stepped;
use stepped::check;

#[test]
fn constructors_and_new_target() {
    for source in [
        "function F(a,b){this.x=a+b}Reflect.construct(F,[40,2]).x",
        "function F(){this.t=new.target}Reflect.construct(F,[]).t===F?42:0",
        "function F(){this.t=new.target}function G(){}Reflect.construct(F,[],G).t===G?42:0",
        "function F(){}function G(){}G.prototype.x=42;Reflect.construct(F,[],G).x",
        "function F(){return {v:42}}Reflect.construct(F,[],Object).v",
        "function F(){this.x=42;return 0}Reflect.construct(F,[]).x",
        "function F(a,b){this.x=a+b}Reflect.construct(F,{length:2,0:40,get 1(){return 2}}).x",
        "function F(a,b){this.x=a+b}let B=F.bind(null,41);Reflect.construct(B,[1]).x",
        "function F(){this.x=new.target}let B=F.bind(null);Reflect.construct(B,[]).x===F?42:0",
        "function F(){this.x=new.target}let B=F.bind(null);function G(){}Reflect.construct(B,[],G).x===G?42:0",
        "class A{constructor(a){this.x=a}}Reflect.construct(A,[42]).x",
        "class A{constructor(a){this.x=a}}class B extends A{}function C(){}let r=Reflect.construct(B,[42],C);r instanceof C?r.x:0",
        "function F(){}let a=Reflect.construct(Array,[42,1],F);a instanceof F&&Array.isArray(a)?a[0]:0",
        "function F(){}F.prototype.x=42;Reflect.construct(Object,[{}],F).x",
    ] {
        check(source);
    }
}

#[test]
fn observable_validation_and_lists() {
    for source in [
        "let r=0;try{Reflect.construct(()=>0,[])}catch(e){if(e instanceof TypeError)r=42}r",
        "let r=0;try{Reflect.construct(function(){},[],[].map)}catch(e){if(e instanceof TypeError)r=42}r",
        "let r=0;try{Reflect.construct(Object,[],undefined)}catch(e){if(e instanceof TypeError)r=42}r",
        "let n=0;try{Reflect.construct(1,{get length(){n=1;return 0}})}catch(e){if(e instanceof TypeError)n+=42}n",
        "let n=0;try{Reflect.construct(Object,'42')}catch(e){if(e instanceof TypeError)n=42}n",
        "function F(x){this.x=x}function G(){}let a=Reflect.construct(F,{get 0(){G.prototype={y:2};return 40},length:1},G);a.x+a.y",
        "function F(){throw 42}let r=0;try{Reflect.construct(F,[])}catch(e){if(e===42)r=e}r",
        "function ok(f){try{Reflect.construct(function(){},[],f);return true}catch(e){return false}}ok(Array)&&!ok([].splice)&&!ok(()=>0)?42:0",
    ] {
        check(source);
    }
}

#[test]
fn reflect_methods() {
    for source in [
        "Reflect.construct.length===2&&Reflect.apply.length===3?42:0",
        "function f(){'use strict';return this}Reflect.apply(f,42,[])",
        "let x={n:40};Reflect.apply(function(y){return this.n+y},x,[2])",
        "Reflect.apply(Math.max,null,{0:20,get 1(){return 42},length:2})",
        "let r=0;try{Reflect.apply(Math.max,null,null)}catch(e){if(e instanceof TypeError)r=42}r",
        "let n=0;try{Reflect.apply({},null,{get length(){n=1;return 0}})}catch(e){if(e instanceof TypeError)n+=42}n",
    ] {
        check(source);
    }
}

#[test]
fn forwarded_calls_and_prototypes() {
    for source in [
        "function X(){this.x=42;return 2}function f(){'use strict';return Reflect.construct(X,[])}f().x",
        "function A(){this.t=new.target}class B extends A{constructor(){super()}}function F(){}let x=Reflect.construct(B,[],F);x instanceof F&&x.t===F?42:0",
        "class A extends Object{}function F(){}F.prototype.x=42;Reflect.construct(A,[{}],F).x",
        "let a={};Reflect.construct(Object,[a],Object)===a?42:0",
        "function A(){this.y=2}let n=0;let B=A.bind(null);Object.defineProperty(B,'prototype',{get(){n++;return {x:39}}});let r=Reflect.construct(A,[],B);r.x+r.y+n",
        "let n=0;let B=Object.bind(null);Object.defineProperty(B,'prototype',{get(){n++;return {x:41}}});let r=Reflect.construct(Array,[],B);Array.isArray(r)?r.x+n:0",
        "let n=0;function F(){n++}let B=Object.bind(null);Object.defineProperty(B,'prototype',{get(){throw 42}});try{Reflect.construct(F,[],B)}catch(e){n+=e}n",
        "class F extends Object{constructor(){return {x:42}}}let B=Object.bind(null);Object.defineProperty(B,'prototype',{get(){throw 0}});Reflect.construct(F,[],B).x",
    ] {
        check(source);
    }
}

#[test]
fn nested_forwarding_and_coercion() {
    for source in [
        "function F(x){this.x=x}Reflect.apply(Reflect.construct,null,[F,[42]]).x",
        "function F(x){this.x=x}let f=Reflect.construct.bind(null,F);f([42]).x",
        "function F(){this.x=()=>new.target}function G(){}Reflect.construct(F,[],G).x()===G?42:0",
        "function A(){}function F(){}F.prototype=null;Object.getPrototypeOf(Reflect.construct(A,[],F))===Object.prototype?42:0",
        "function F(){}F.prototype=1;Object.getPrototypeOf(Reflect.construct(Array,[],F))===Array.prototype?42:0",
        "let B=Object.bind(null),n=0;Object.defineProperty(B,'prototype',{get(){n=n*10+2;return {}}});Reflect.construct(Number,[{valueOf(){n=4;return 1}}],B);n",
        "let B=Object.bind(null),n=0;Object.defineProperty(B,'prototype',{get(){n=4;return {}}});Reflect.construct(Error,[{toString(){n=n*10+2;return 'x'}}],B);n",
        "Object.prototype.toString.call(Reflect)==='[object Reflect]'?42:0",
        "let d=Object.getOwnPropertyDescriptor(Reflect,'construct');d.writable&&!d.enumerable&&d.configurable&&d.value.name==='construct'?42:0",
        "function* f(x){yield x}Reflect.apply(f,null,[42]).next().value",
        "function F(x){this.x=x}let n=0;let a=Reflect.construct(F,{get length(){n++;return {valueOf(){n++;return 1}}},get 0(){return 40}});a.x+n",
    ] {
        check(source);
    }
}

#[test]
fn access_and_assignment() {
    for source in [
        "let x={get p(){return this.n}};Reflect.get(x,'p',{n:42})",
        "let o={get x(){'use strict';return this}};Reflect.get(o,'x',undefined)===undefined?42:0",
        "let n=0;let o={get p(){n++;return 40}};let r=Reflect.get(o,{toString(){n++;return 'p'}});r+n",
        "let o=Object.create({get a(){throw 1}});Reflect.has(o,'a')&&!Reflect.has(o,'b')?42:0",
        "let a={x:1},b={};Reflect.set(a,'x',41,b)&&a.x+b.x",
        "let a={set x(v){this.y=v;return false}},b={};Reflect.set(a,'x',42,b)?b.y:0",
        "let a=Object.freeze({x:1});!Reflect.set(a,'x',2)&&!Reflect.deleteProperty(a,'x')?42:0",
        "let key=Symbol(),p={};let ok=Reflect.set(p,key,42);ok&&Reflect.get(p,key)",
        "let a={x:2},b={set x(v){throw 0}};!Reflect.set(a,'x',1,b)?42:0",
        "let a={set x(v){throw v}},n=0;try{Reflect.set(a,'x',42)}catch(e){n=e}n",
    ] {
        check(source);
    }
}

#[test]
fn descriptors_and_integrity() {
    for source in [
        "let x={};Reflect.defineProperty(x,'p',{value:42})&&!Reflect.defineProperty(x,'p',{value:41})?Reflect.getOwnPropertyDescriptor(x,'p').value:0",
        "let n=0;try{Reflect.defineProperty({},'p',{get value(){throw 42}})}catch(e){n=e}n",
        "let x={};Reflect.defineProperty(x,'p',{get(){return this.v}})?Reflect.get(x,'p',{v:42}):0",
        "let key=Symbol(),o={b:1,2:false,[key]:42};let a=Reflect.ownKeys(o);a[0]==='2'&&a[1]==='b'&&a[2]===key?o[a[2]]:0",
        "let a={},b={};Reflect.setPrototypeOf(a,b)&&!Reflect.setPrototypeOf(b,a)&&Reflect.getPrototypeOf(a)===b?42:0",
        "let a={};Reflect.isExtensible(a)&&Reflect.preventExtensions(a)&&!Reflect.isExtensible(a)&&!Reflect.set(a,'x',1)&&!Reflect.defineProperty(a,'x',{})?42:0",
        "let n=0;try{Reflect.get(0,{toString(){n++}})}catch(e){if(e instanceof TypeError)n+=42}n",
    ] {
        check(source);
    }
}

#[test]
fn array_and_buffer_callbacks() {
    for source in [
        "let a=[41,2,3];Reflect.set(a,'length',1)?a[0]+a.length:0",
        "let a=[1,2,3];Object.defineProperty(a,1,{configurable:false});!Reflect.defineProperty(a,'length',{value:0})?a.length+40:0",
        "let a=[0,0,0],n=0;Reflect.set(a,'length',{valueOf(){n++;return 1}})?n+40:0",
        "let a=new Uint8Array(2);Reflect.set(a,1,{valueOf(){return 42}})?a[1]:0",
        "let B=Object.bind(null),n=0;Object.defineProperty(B,'prototype',{get(){n=4;return {}}});let r=Reflect.construct(Uint8Array,[{get length(){n=n*10+2;return 1}}],B);n",
        "let B=Object.bind(null),b=new ArrayBuffer(2,{maxByteLength:4});Object.defineProperty(B,'prototype',{get(){b.resize(0);return {}}});let n=0;try{Reflect.construct(DataView,[b,1],B)}catch(e){if(e instanceof RangeError)n=42}n",
        "let B=Object.bind(null),n=0;Object.defineProperty(B,'prototype',{get(){n=n*10+2;return {}}});Reflect.construct(ArrayBuffer,[0,{maxByteLength:{valueOf(){n=4;return 1}}}],B);n",
    ] {
        check(source);
    }
}

#[test]
fn bound_super() {
    for source in [
        "function F(){this.x=new.target}let P=F.bind(null);P.prototype={};class C extends P{}Reflect.construct(C,[],P).x===F?42:0",
        "function F(){this.x=new.target}let P=F.bind(null);let G=P.bind(null);G.prototype={};class C extends G{}Reflect.construct(C,[],P).x===F?42:0",
    ] {
        check(source);
    }
}

#[test]
fn array_length_reentrancy() {
    for source in [
        "let a=[1,2,3],n=0;let v={valueOf(){n++;Object.defineProperty(a,'length',{writable:false});return 0}};let r=Reflect.set(a,'length',v);!r&&a.length===3?n+40:0",
        "'use strict';let a=[1,2,3],n=0;let v={valueOf(){n++;Object.defineProperty(a,'length',{writable:false});return 0}};try{a.length=v}catch(e){if(e instanceof TypeError)n+=40}n",
    ] {
        check(source);
    }
}

#[test]
fn revoked_new_target_is_checked_only_when_a_fallback_is_needed() {
    for constructor in [
        "Object",
        "Function",
        "Boolean",
        "Error",
        "EvalError",
        "RangeError",
        "ReferenceError",
        "SyntaxError",
        "TypeError",
        "URIError",
        "Number",
        "Date",
        "String",
        "RegExp",
        "Array",
        "Int8Array",
        "Map",
        "Set",
        "WeakMap",
        "WeakSet",
        "ArrayBuffer",
        "SharedArrayBuffer",
        "DataView",
        "Promise",
        "(function*(){}).constructor",
        "(async function*(){}).constructor",
        "(async function(){}).constructor",
        "function(){}",
        "class A{}",
        "class A extends Array{}",
    ] {
        let args = match constructor {
            "Date" => "[0]",
            "DataView" => "[new ArrayBuffer(0)]",
            "Promise" => "[()=>{}]",
            _ => "[]",
        };
        check(&format!(
            "let hits=0,{{proxy,revoke}}=Proxy.revocable(function(){{}},{{get(){{hits++;revoke();return undefined}}}});try{{Reflect.construct({constructor},{args},proxy);throw 1}}catch(e){{if(!(e instanceof TypeError)||hits!==1)throw 2}}42"
        ));
    }
    for source in [
        "let proto={},r=Proxy.revocable(function(){},{get(){r.revoke();return proto}});Object.getPrototypeOf(Reflect.construct(Array,[],r.proxy))===proto&&42",
        "let n=0,r=Proxy.revocable(function(){},{get(){r.revoke();return 1}});try{Reflect.construct(Error,[{toString(){n++;return 'x'}}],r.proxy);throw 1}catch(e){e instanceof TypeError&&n===0&&42}",
        "let r=Proxy.revocable(function(){},{get(){return null}});Reflect.construct(Error,[{toString(){r.revoke();return 'x'}}],r.proxy).message==='x'&&42",
        "let r=Proxy.revocable(function(){},{}),b=r.proxy.bind(null);Object.defineProperty(b,'prototype',{get(){r.revoke();return undefined}});try{Reflect.construct(Map,[],b);throw 1}catch(e){e instanceof TypeError&&42}",
    ] {
        check(source);
    }
}

#[test]
fn reflected_lookup_preserves_receiver_and_index_boundaries() {
    for source in [
        "let v=new Uint8Array(1);Object.setPrototypeOf(v,{'-0':1,2:2,'02':42});!Reflect.has(v,'2')&&Reflect.get(v,'-0')===undefined?Reflect.get(v,'02'):0",
        "let v=new DataView(new ArrayBuffer(42));Reflect.get(Object.create(v),'byteLength',v)",
        "let k=Symbol(),p={[k]:42},o=Object.create(p);Reflect.has(o,k)?Reflect.get(o,k):0",
        "let r={x:40},p={get y(){return this.x+2}};Reflect.get(Object.create(p),'y',r)",
        "let v=new Uint8Array(1),r={};Reflect.set(v,'0',42,r)&&v[0]===0?r[0]:0",
        "let p=new Proxy({},{get(t,k,r){return r.x+2}});Reflect.get(Object.create(p),'a',{x:40})",
    ] {
        check(source);
    }
}
