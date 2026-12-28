#[path = "support/stepped.rs"]
mod stepped;
#[test]
fn script_global_object() {
    for src in [
        "let i=Reflect.ownKeys(this).indexOf('Date');Object.defineProperty(this,'Date',{writable:false});Reflect.ownKeys(this).indexOf('Date')===i&&42",
        "Object.defineProperty(this,'Date',{writable:false});delete this.Date;this.Date=42;Object.getOwnPropertyNames(this).at(-1)==='Date'&&Date",
        "'use strict';Object.defineProperty(this,'Date',{writable:false});try{Date=0}catch(e){e instanceof TypeError&&42}",
        "Object.defineProperty(this,'Math',{get(){return 42}});Math",
        "Object.defineProperty(this,'Date',{value:42,writable:false});Date=0;this.Date",
        "Object.defineProperty(this,'Math',{enumerable:true});Object.keys(this).includes('Math')&&42",
        "Object.preventExtensions(this);Object.defineProperty(this,'Math',{get(){return 42}});!Reflect.defineProperty(this,'newName',{value:1})&&Math",
        "Object.defineProperty(this,'Math',{get(){return 42}});delete this.Math;typeof Math==='undefined'&&42",
        "let original=Date;Object.defineProperty(this,'Date',{configurable:false});Date===original&&!delete this.Date&&42",
        "let saved=0;Object.defineProperty(this,'Math',{set(v){saved=v}});Math=42;saved",
        "this===globalThis&&this.globalThis===this&&42",
        "var abc=40;globalThis.abc+=2;abc",
        "var a=40;function f(){a+=2;return globalThis.a}f()",
        "let x=2;const y=1;globalThis.x=40;!('y' in globalThis)&&x+globalThis.x",
        "globalThis.zz=40;zz+=2;this.zz",
        "globalThis.zz=42;delete globalThis.zz;typeof zz==='undefined'&&42",
        "var x=42;let d=Object.getOwnPropertyDescriptor(this,'x');d.enumerable&&!d.configurable&&d.writable&&d.value",
        "let d=Object.getOwnPropertyDescriptor(this,'DisposableStack');!d.enumerable&&d.configurable&&d.writable&&this.DisposableStack===DisposableStack&&42",
        "this.Promise===Promise&&this.Math===Math&&Object.hasOwn(globalThis,'JSON')&&42",
        "let g=globalThis;g.globalThis=42;globalThis",
        "let n=0;try{(function(){'use strict';globalThis.Infinity=0})()}catch(e){if(e instanceof TypeError)n=42}n",
        "var x=42;!(delete this.x)&&this.x",
        "let hidden=42;!Object.hasOwn(this,'hidden')&&hidden",
        "this.Array=42;Array",
        "let x=globalThis; x.hasOwnProperty('NaN')&&!x.propertyIsEnumerable('undefined')&&42",
    ] {
        stepped::check(src)
    }
}

#[test]
fn uri_conversions() {
    for src in [
        "decodeURI('%2f%3F')==='%2f%3F'&&decodeURIComponent('%2f%3F')==='/?'&&42",
        "escape('\\uD800')==='%uD800'&&unescape('%uD800')==='\\uD800'&&42",
        "let n=0;for(let s of ['%','%C0%80','%ED%A0%80','%F0%90']){try{decodeURI(s)}catch(e){if(e instanceof URIError)n++}}n===4&&42",
        "let n=0;try{encodeURIComponent('\\uDC00')}catch(e){if(e instanceof URIError)n=42}n",
        "let n=0;encodeURI({toString(){n++;return '\\uD83D\\uDE00/'}})==='%F0%9F%98%80/'&&n===1&&42",
    ] {
        stepped::check(src)
    }
}

#[test]
fn strict_assignment_reference_order() {
    for src in [
        "'use strict';let n=0;try{missing=(this.missing=42)}catch(e){if(e instanceof ReferenceError)n=this.missing}n",
        "'use strict';let n=0;try{missing=(()=>{throw 42})()}catch(e){n=e}n",
        "'use strict';this.present=undefined;present=42;present",
        "'use strict';let n=0;try{later=(n=42)}catch(e){if(!(e instanceof ReferenceError))n=0}let later;n",
        "'use strict';var x; x=function(){};x.name==='x'&&42",
    ] {
        stepped::check(src)
    }
}

#[test]
fn delete_lazy_bindings() {
    for src in [
        "let f=encodeURI;delete this.encodeURI;typeof encodeURI==='undefined'&&!('encodeURI' in this)&&f('a')==='a'&&42",
        "delete this.decodeURI;decodeURI=42;this.propertyIsEnumerable('decodeURI')&&this.decodeURI",
        "'use strict';delete this.Array;let n=0;try{Array=(this.Array=42)}catch(e){if(e instanceof ReferenceError)n=Array}n",
        "let g=globalThis;delete g.globalThis;g.globalThis=42;globalThis",
        "delete this.Math;let n=0;try{Math}catch(e){if(e instanceof ReferenceError)n=42}n",
        "let g=this;delete g.escape;g.escape=42;delete g.escape;!Object.hasOwn(g,'escape')&&42",
    ] {
        stepped::check(src)
    }
}

#[test]
fn numeric_prefixes() {
    for src in [
        "parseFloat===Number.parseFloat&&parseInt===Number.parseInt&&42",
        "let f=parseInt;parseInt=1;Number.parseInt===f&&f('0x2a')",
        "let f=Number.parseFloat;delete Number.parseFloat;f===parseFloat&&parseFloat('42.0e+foo')",
        "Object.is(parseInt('-0x0'),-0)&&Object.is(parseFloat('-.0'),-0)&&42",
        "parseInt('  +101010zz',4294967298)",
        "parseInt('16',36)",
        "Number.isNaN(parseInt('0x'))&&Number.isNaN(parseInt('42',37))&&Number.isNaN(parseFloat('.e1'))&&42",
        "parseFloat('4.2e+1foo')",
        "parseFloat('Infinity!')===Infinity&&parseFloat('0xff')===0&&42",
        "let a='';let n=parseInt({toString(){a+='s';return '52'}},{valueOf(){a+='r';return 8}});a==='sr'&&n",
        "let n=0;try{parseInt(Symbol(),{valueOf(){n=1;return 2}})}catch(e){if(e instanceof TypeError&&n===0)n=42}n",
        "parseInt('20000000000003',16)===9007199254740996&&parseInt('9007199254740993')===9007199254740992&&42",
        "parseInt('1'+'0'.repeat(1024),2)===Infinity&&parseFloat('0'.repeat(100)+'42.0!')",
    ] {
        stepped::check(src)
    }
}

#[test]
fn absent_optional_namespace_uses_ordinary_identifier_resolution() {
    for src in [
        "typeof Intl==='undefined' && !('Intl' in globalThis) && globalThis.Intl===undefined && 42",
        "try { Intl } catch(e) { e instanceof ReferenceError && 42 }",
        "try { new Function('return Intl.NumberFormat')() } catch(e) { e instanceof ReferenceError && 42 }",
        "let Intl=42; Intl",
        "globalThis.Intl=42; let n=Intl; delete globalThis.Intl && typeof Intl==='undefined' && n",
        "function f(){eval('var Intl=42');return Intl} f()",
        "typeof Temporal==='object' && typeof Temporal.Instant==='function' && 42",
    ] {
        stepped::check(src);
    }
}

#[test]
fn global_accessors_share_receivers_with_identifier_references() {
    for src in [
        "Object.defineProperty(this,'score',{get(){return 1}});function f(){eval('var score=41');return score}f()+score",
        "Object.defineProperty(this,'score',{get(){return 1}});function f(){eval('function score(){return 41}');return score()}f()+score",
        "delete globalThis.Math; Object.defineProperty(this,'Math',{get(){return 42}}); Math",
        "delete this.Math;Object.defineProperty(this,'Math',{value:21,configurable:true});let a=Math;delete this.Math;typeof Math==='undefined'&&a*2",
        "let n=0;Object.defineProperty(this,'Date',{configurable:true,get(){n++;Object.defineProperty(this,'Date',{value:41});return 1}});let x=Date+Date;n===1&&x",
        "let before=globalThis;globalThis=21;let v=globalThis;before.globalThis=before;globalThis===before&&v*2",
        "let n=0;Object.defineProperty(this,'score',{set(v){n=v}});score=42;typeof score==='undefined'&&n",
        "Object.defineProperty(this,'score',{get(){return 1},configurable:true});Object.defineProperty(this,'score',{value:42});score",
        "Object.defineProperty(this,'score',{get(){return 42}});eval('var score');score",
        "Object.defineProperty(this,'score',{get(){return 42},configurable:true});eval('function score(){return 42}');score()",
        "let n=0;Object.defineProperty(this,'score',{get(){n++;return this===globalThis?21:0}});score+globalThis.score===42&&n===2&&42",
        "let n=0;Object.defineProperty(this,'score',{set(v){if(this===globalThis)n+=v}});score=20;this.score=22;n",
        "Object.defineProperty(this,'score',{get(){throw 42}});try{typeof score}catch(e){e}",
        "Object.defineProperty(this,'score',{get(){throw 1},enumerable:true,configurable:true});Object.hasOwn(this,'score')&&this.propertyIsEnumerable('score')&&typeof Object.getOwnPropertyDescriptor(this,'score').get==='function'&&delete score&&42",
        "Object.defineProperty(this,'score',{get(){return 42}});function f(){'use strict';score=1}try{f()}catch(e){e instanceof TypeError&&score}",
        "let score=42;Object.defineProperty(this,'score',{get(){return 1}});this.score===1&&score",
        "Object.defineProperty(this,'score',{get(){delete this.score;return 42},configurable:true});score",
    ] {
        stepped::check(src);
    }
}

#[test]
fn global_integrity_covers_lazy_names_and_excludes_lexical_bindings() {
    for src in [
        "var a=41;let b=0;Object.freeze(this);a=0;b++;a+b",
        "let g=this;Object.freeze(g);let d=Object.getOwnPropertyDescriptor(g,'Math');!d.configurable&&!d.writable&&d.value===Math&&42",
        "let g=this;Object.freeze(g);Math=null;g.Date=null;typeof Math==='object'&&typeof Date==='function'&&42",
        "var a=1;Object.seal(this);a=42;!delete this.a&&this.a",
        "Object.seal(this);Math=42;!delete this.Math&&Math",
        "Object.preventExtensions(this);!Object.isSealed(this)&&!Object.isFrozen(this)&&42",
        "Object.freeze(this);Object.seal(this);Object.isFrozen(this)&&Object.isSealed(this)&&42",
        "Object.freeze(this);newName=1;!Object.hasOwn(this,'newName')&&42",
        "let g=this;delete g.Math;Object.freeze(g);typeof Math==='undefined'&&!Object.hasOwn(g,'Math')&&42",
        "'use strict';Object.freeze(this);try{Date=1}catch(e){e instanceof TypeError&&42}",
        "var v=0;Object.freeze(this);try{(function(){'use strict';v=1})()}catch(e){e instanceof TypeError&&v===0&&42}",
    ] {
        stepped::check(src);
    }
}

#[test]
fn reflection_observes_virtual_global_integrity() {
    for src in [
        "let g=this;Object.seal(g);Object.defineProperty(g,'Date',{value:42,writable:false});Date=0;!Reflect.set(g,'Date',1)&&Date",
        "var n=1;Object.defineProperty(this,'n',{value:42,writable:false});n=2;!Reflect.defineProperty(this,'n',{writable:true})&&n",
        "let g=this;Object.freeze(g);try{Object.defineProperty(g,'Math',{value:null})}catch(e){e instanceof TypeError&&typeof Math==='object'&&42}",
        "var item=1;let secret=1,s=Symbol();this[s]=2;delete this.Math;Object.freeze(this);let keys=Reflect.ownKeys(this);keys.includes('item')&&!keys.includes('secret')&&keys.includes('Date')&&!keys.includes('Math')&&keys.at(-1)===s&&42",
        "let g=this;Object.freeze(g);!Reflect.isExtensible(g)&&Reflect.has(g,'Math')&&Reflect.get(g,'Math')===Math&&!Reflect.set(g,'Math',1)&&!Reflect.deleteProperty(g,'Math')&&42",
        "let g=this;Object.freeze(g);Reflect.defineProperty(g,'Date',{value:Date})&&!Reflect.defineProperty(g,'Date',{value:0})&&42",
        "var v=1;Object.seal(this);Reflect.set(this,'v',42)&&!Reflect.deleteProperty(this,'v')&&v",
        "let g=this;Reflect.deleteProperty(g,'Math')&&!Reflect.has(g,'Math')&&typeof Math==='undefined'&&42",
        "let g=this;Object.seal(g);Object.defineProperty(g,'Date',{value:42});Date",
        "var x=0;let o={};Reflect.set(this,'x',42,o)&&x===0&&o.x",
    ] {
        stepped::check(src);
    }
}

#[test]
fn global_descriptors_and_prototypes() {
    for source in [
        "let d=Object.getOwnPropertyDescriptors(this);d.Math.value===Math&&!d.Math.enumerable&&42",
        "var visible=42;let hidden=1;let d=Object.getOwnPropertyDescriptors(this);!d.hidden&&d.visible.value",
        "let s=Symbol();this[s]=42;Object.defineProperty(this,'Math',{get(){throw 1}});let d=Object.getOwnPropertyDescriptors(this);typeof d.Math.get==='function'&&d[s].value",
        "let p={inherited:42};Object.setPrototypeOf(this,p);Object.getPrototypeOf(this)===p&&inherited",
        "Object.setPrototypeOf(this,null);Object.getPrototypeOf(this)===null&&Math===this.Math&&42",
        "Object.preventExtensions(this);try{Object.setPrototypeOf(this,null)}catch(e){e instanceof TypeError&&42}",
        "try{Object.setPrototypeOf(this,this)}catch(e){e instanceof TypeError&&42}",
        "let g=this;Reflect.setPrototypeOf(g,{get answer(){return this===g?42:0}});answer",
        "let g=this,n=0;Object.setPrototypeOf(g,{set answer(v){if(this===g)n=v}});answer=42;n",
        "Object.setPrototypeOf(this,{get answer(){return 42}});answer=0;!Object.hasOwn(this,'answer')&&answer",
        "'use strict';Object.setPrototypeOf(this,{get answer(){return 1}});try{answer=0}catch(e){e instanceof TypeError&&42}",
        "let answer=42;Object.setPrototypeOf(this,{get answer(){throw 1}});answer",
        "Object.setPrototypeOf(this,{set answer(v){throw 1}});typeof answer==='undefined'&&42",
    ] {
        stepped::check(source);
    }
}

#[test]
fn inherited_script_bindings() {
    for src in [
        "var xyz=42;let p=Object.create(globalThis);p.xyz",
        "var xyz=42;let p=Object.create(globalThis);'xyz' in p&&42",
        "var xyz=42;let p=Object.create(globalThis);let n=0;for(let k in p)if(k==='xyz')n+=xyz;n",
        "var xyz=42;let p=Object.create(globalThis);Reflect.get(p,'xyz')",
        "var xyz=42;let p=Object.create(globalThis);Reflect.has(p,'xyz')&&42",
        "var xyz=42;let p=Object.create(globalThis);Object.defineProperty(globalThis,'xyz',{writable:false});p.xyz=1;p.xyz",
        "let p=Object.create(Object.create(globalThis));p.Array===Array&&42",
        "var xyz=2;let p=Object.create(globalThis);p.xyz=40;p.xyz+xyz",
        "let xyz=1;let p=Object.create(globalThis);!('xyz' in p)&&42",
        "let p=Object.create(globalThis);Object.defineProperty(this,'xyz',{get(){return this===p?42:0}});p.xyz",
        "'use strict';var xyz=42;let p=Object.create(globalThis);Object.defineProperty(this,'xyz',{writable:false});let n=0;try{p.xyz=1}catch(e){if(e instanceof TypeError)n=42};n",
        "var xyz=42;let p=Object.create(globalThis);delete p.xyz&&p.xyz",
        "var xyz=42;let p=Object.create(globalThis);!Object.hasOwn(p,'xyz')&&42",
        "var xyz=42;let p=Object.create(globalThis);p.xyz++;p.xyz===43&&xyz",
        "var xyz=42;let p=Object.create(globalThis);Object.freeze(globalThis);p.xyz=1;p.xyz",
        "let p=Object.create(globalThis);Object.defineProperty(this,'xyz',{set(v){this.y=v}});p.xyz=42;p.y",
        "var xyz=42;let p=Object.create(globalThis);let q=new Proxy(p,{});q.xyz",
        "var xyz=42;let p=Object.create(globalThis);let q=new Proxy(p,{});'xyz' in q&&42",
        "var xyz=42;let p=Object.create(globalThis);let q=new Proxy(p,{});q.xyz=1;q.xyz===1&&xyz",
        "var xyz=42;let p=Object.create(globalThis);with(p){xyz=1};p.xyz===1&&xyz",
        "var xyz=42;let p=Object.create(globalThis);let f=()=>{with(p){return xyz}};f()",
        "var xyz=42;let p=Object.create(globalThis);let a={__proto__:p,f(){return super.xyz}};a.f()",
        "var xyz=42;let p=Object.create(globalThis);p.hasOwnProperty('xyz')===false&&42",
        "var xyz=42;let p=Object.create(globalThis);Object.keys(p).length===0&&42",
        "var xyz=42;let p=Object.create(globalThis);Object.getOwnPropertyDescriptor(p,'xyz')===undefined&&42",
        "var xyz=42;let p=new Proxy(globalThis,{});Object.defineProperty(p,'xyz',{value:1});xyz===1&&42",
        "Object.setPrototypeOf(globalThis,{xyz:42});(()=>xyz)()",
        "let p=Object.create(this);p.undefined=42;Object.is(p.undefined,undefined)&&42",
    ] {
        let program = ruvex_engine::compile_scripts(&[src]).unwrap();
        stepped::check_program(src, &program);
    }
}

#[test]
fn super_writes_observe_exotic_receivers() {
    for src in [
        "let log='',p={__proto__:{},f(){'use strict';super.x=42}},q=new Proxy({},{getOwnPropertyDescriptor(){log+='g'},defineProperty(t,k,d){log+=d.value===42?'d':'?';return true}});try{p.f.call(q)}catch(e){if(e instanceof TypeError)log+='t'};log==='gd'&&42",
        "let log='',p={__proto__:{},f(){'use strict';super.x=42}},q=new Proxy({},{getOwnPropertyDescriptor(){log+='g'},defineProperty(t,k,d){log+=d.value===42?'d':'?';return false}});try{p.f.call(q)}catch(e){if(e instanceof TypeError)log+='t'};log==='gdt'&&42",
        "let log='',p={__proto__:{x:1},f(){'use strict';super.x=42}},q=new Proxy({},{getOwnPropertyDescriptor(){log+='g'},defineProperty(t,k,d){log+=d.value===42?'d':'?';return true}});try{p.f.call(q)}catch(e){if(e instanceof TypeError)log+='t'};log==='gd'&&42",
        "let log='',p={__proto__:{x:1},f(){'use strict';super.x=42}},q=new Proxy({},{getOwnPropertyDescriptor(){log+='g'},defineProperty(t,k,d){log+=d.value===42?'d':'?';return false}});try{p.f.call(q)}catch(e){if(e instanceof TypeError)log+='t'};log==='gdt'&&42",
        "let log='',p={__proto__:Object.defineProperty({},'x',{value:0}),f(){'use strict';super.x=42}},q=new Proxy({},{getOwnPropertyDescriptor(){log+='g'},defineProperty(t,k,d){log+=d.value===42?'d':'?';return true}});try{p.f.call(q)}catch(e){if(e instanceof TypeError)log+='t'};log==='t'&&42",
        "let log='',p={__proto__:Object.defineProperty({},'x',{value:0}),f(){'use strict';super.x=42}},q=new Proxy({},{getOwnPropertyDescriptor(){log+='g'},defineProperty(t,k,d){log+=d.value===42?'d':'?';return false}});try{p.f.call(q)}catch(e){if(e instanceof TypeError)log+='t'};log==='t'&&42",
        "let log='',p={__proto__:{set x(v){log+='s'}},f(){'use strict';super.x=42}},q=new Proxy({},{getOwnPropertyDescriptor(){log+='g'},defineProperty(t,k,d){log+=d.value===42?'d':'?';return true}});try{p.f.call(q)}catch(e){if(e instanceof TypeError)log+='t'};log==='s'&&42",
        "let log='',p={__proto__:{set x(v){log+='s'}},f(){'use strict';super.x=42}},q=new Proxy({},{getOwnPropertyDescriptor(){log+='g'},defineProperty(t,k,d){log+=d.value===42?'d':'?';return false}});try{p.f.call(q)}catch(e){if(e instanceof TypeError)log+='t'};log==='s'&&42",
        "let p={f(){super.x=42}};p.f.call(globalThis);globalThis.x",
        "var x=1;let p={f(){super.x=42}};p.f.call(globalThis);x",
        "let p={f(){super.x=42}},t={},q=new Proxy(t,{});p.f.call(q);t.x",
        "let log='',p={f(){super.x=42}},q=new Proxy({x:1},{getOwnPropertyDescriptor(t,k){log+='g';return Reflect.getOwnPropertyDescriptor(t,k)},defineProperty(t,k,d){log+=Object.keys(d).join();return true}});p.f.call(q);log==='gvalue'&&42",
        "let p={f(){super.x=42}},log='',q=new Proxy({},{defineProperty(t,k,d){log=String(d.writable&&d.configurable&&d.enumerable);return true}});p.f.call(q);log==='true'&&42",
        "let k=Symbol(),p={f(){super[k]=42}},t={},q=new Proxy(t,{});p.f.call(q);t[k]",
        "let n=0,k={toString(){n++;return 'x'}},p={f(){super[k]=42}},t={},q=new Proxy(t,{});p.f.call(q);n===1&&t.x",
        "let n=0,p={f(){super.x=42}},a=Proxy.revocable({},{});a.revoke();try{p.f.call(a.proxy)}catch(e){if(e instanceof TypeError)n=42};n",
        "let n=0,p={__proto__:{set x(v){n=v}},f(){super.x=42}},a=Proxy.revocable({},{});a.revoke();p.f.call(a.proxy);n",
        "let p={f(){super.x=42}},n=0,q=new Proxy({},{getOwnPropertyDescriptor(){n++;throw 1},defineProperty(){n+=10}});try{p.f.call(q)}catch(e){if(e===1)n+=41};n",
        "let p={f(){super.x=42}},t={x:42},q=new Proxy(t,{defineProperty(){return false}});p.f.call(q);t.x",
        "let p={__proto__:new Uint8Array(1),f(){super[-1]=42}},q=Proxy.revocable({},{});q.revoke();p.f.call(q.proxy);42",
        "let p={f(){super.x=42}},t={},q=new Proxy(t,{});Reflect.set=()=>false;p.f.call(q);t.x",
    ] {
        let program = ruvex_engine::compile_scripts(&[src]).unwrap();
        stepped::check_program(src, &program);
    }
}
