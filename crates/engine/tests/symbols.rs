#[path = "support/stepped.rs"]
mod stepped;
use stepped::check;

#[test]
fn identity_and_descriptions_survive_collection() {
    for s in [
        "let a=Symbol('a'),b=Symbol('a');a!==b&&a!=b&&Object.is(a,a)&&!Object.is(a,b)&&typeof a==='symbol'&&!!a&&42",
        "Symbol().description===undefined&&Symbol(undefined).description===undefined&&Symbol('').description===''&&42",
        "Symbol(null).description==='null'&&Symbol(42).description==='42'&&String(Symbol('ok'))==='Symbol(ok)'&&42",
        r"let s=Symbol.for('\uD800\u0000');s.description==='\uD800\u0000'&&Symbol.keyFor(s)===s.description&&42",
        "let a=Symbol.for(1);let b=Symbol('1'); a===Symbol.for('1')&&a!==b&&Symbol.keyFor(b)===undefined&&42",
        "let a=Symbol.for('__proto__');let f=Symbol.keyFor;Symbol=1;f(a)==='__proto__'&&42",
        "let a=Symbol.iterator;a.description==='Symbol.iterator'&&a!==Symbol.for(a.description)&&Symbol.keyFor(a)===undefined&&42",
        "let s=Symbol('x');let x=Object(s);x==s&&x!==s&&x.valueOf()===s&&x.description==='x'&&x instanceof Symbol&&42",
        "let a=Symbol(); let x=a;let f=()=>x;x=null;x=a;f()===a&&42",
        "let a=Symbol(); a!==0&&a!=false&&a!=''&&a!=1n&&a!=null&&JSON.stringify(a)===undefined&&42",
    ] {
        check(s)
    }
}
#[test]
fn property_order_prototypes_and_accessor_pairs() {
    for s in [
        "let a=Symbol('x'),b=Symbol('x');let o={[a]:20,x:1,[b]:21};let l=Object.getOwnPropertySymbols(o);l[0]===a&&l[1]===b&&o.x+o[a]+o[b]",
        "let a=Symbol('x'),b=Symbol('x');let o={[a]:0,[b]:21};delete o[a];o[a]=21;let k=Object.getOwnPropertySymbols(o);k[0]===b&&k[1]===a&&o[k[0]]+o[k[1]]",
        "let k=Symbol('0'),a=[];a[k]=2;a[0]=40;let n=Object.getOwnPropertyNames(a);n.length===2&&a.length===1&&a[k]+a[0]",
        "let k=Symbol('a'),o={};o[k]=41;o.y=1;let n='';for(let key in o)n+=key;n==='y'&&Object.keys(o).length===1&&o.y+o[k]",
        "let k=Symbol();let p={get [k](){return this.a},set [k](v){this.a=v}};let x=Object.create(p);x[k]=42;(k in x)&&!Object.hasOwn(x,k)&&x[k]",
        "let s=Symbol('yes');let o={[s](){return 42}};o[s].name==='[yes]'&&o[s]()",
        "let s=Symbol('key');let o={get [s](){return 42}};Object.getOwnPropertyDescriptor(o,s).get.name==='get [key]'&&o[s]",
        "let s=Symbol('n'),o={[s]:41};let box=Object(s);o[box]++;o[s]",
        "let o={[Symbol('only')]:42};let k=Object.getOwnPropertySymbols(o)[0];k.description==='only'&&o[k]",
        "let k=Symbol();let o={[k]:42};Object.freeze(o);o[k]=0;Object.isFrozen(o)&&!delete o[k]&&o[k]",
        "let s=Symbol('0');let a=new Uint8Array(2);a[s]=42;a[0]===0&&a[s]",
    ] {
        check(s)
    }
}
#[test]
fn observable_key_conversion_and_hints() {
    for s in [
        "let key=Symbol();let n=0;let k={get [Symbol.toPrimitive](){n++;return function(h){if(h==='string')n++;return key}}};let o={[key]:40};o[k]+n",
        "let k={toString(){return {}},valueOf(){return 'x'}};let o={x:42};o[k]",
        "let k=Symbol();let q={[Symbol.toPrimitive]:function(h){return k}.bind(null)};let o={[k]:42};o[q]",
        "let n=0;let q={[Symbol.toPrimitive](h){n++;return 'x'}};let o={get x(){return 41}};o[q]+n",
        "let o={[Symbol.toPrimitive](h){return h==='default'?40:h==='number'?2:0}};(o+0)+Number(o)",
        "let s=Symbol();let n=0;let o={[Symbol.toPrimitive](h){n++;return s}};let a={[o]:41};n+a[s]",
        "let x={[Symbol.toPrimitive]:null,toString(){return '42'}};+x",
        "let s=Symbol();let a={[s]:42};let k={[Symbol.toPrimitive](){return s}};k in a&&a[k]",
        "let s=Symbol();let a={};let k={[Symbol.toPrimitive](){return s}};a[k]=42;Object.hasOwn(a,k)&&a[k]",
    ] {
        check(s)
    }
}
#[test]
fn descriptors_keep_keys_across_reentry() {
    for s in [
        "let s=Symbol();let x={};Object.defineProperty(x,s,{value:42});x.hasOwnProperty(s)&&!x.propertyIsEnumerable(s)&&Object.getOwnPropertyDescriptor(x,s).value",
        "let s=Symbol();let x=Object.create(null,{[s]:{value:42}});Object.getOwnPropertyDescriptors(x)[s].value",
        "let s=Symbol();let x={};Object.defineProperties(x,{get [s](){return {get value(){return 42}}}});x[s]",
        "let s=Symbol();let x={[s]:42};let d=Object.getOwnPropertyDescriptors(x);Object.defineProperties({},d)[s]",
        "let s=Symbol();let p={get x(){delete p[s];return 42},[s]:1};let x={...p};!(s in x)&&x.x",
        "let s=Symbol();let n=0;let p={get [s](){n++;return 41}};let x={...p};x[s]+n",
        "let s=Symbol(),o={};Object.defineProperty(o,s,{value:NaN});Object.defineProperty(o,s,{value:NaN});!delete o[s]&&42",
        "let s=Symbol();let k={[Symbol.toPrimitive](){return s}};let o={};Object.defineProperty(o,k,{get value(){return 42}});Object.getOwnPropertyDescriptor(o,k).value",
    ] {
        check(s)
    }
}
#[test]
fn incorrect_receivers_conversions_and_redefinitions_throw() {
    for op in [
        "new Symbol()",
        "Symbol(Symbol())",
        "Symbol.for(Symbol())",
        "Symbol.keyFor(Object(Symbol()))",
        "String(Object(Symbol()))",
        "new String(Symbol())",
        "Symbol.prototype.valueOf()",
        "Symbol.prototype.toString.call({})",
        "Symbol.prototype.description",
        "1n<Symbol()",
        "Symbol()+''",
        "+Symbol()",
        "BigInt(Symbol())",
        "Number(Symbol())",
        "Object.defineProperty(Object.freeze({}),Symbol(),{value:1})",
        "let o={[Symbol.toPrimitive]:1};+o",
        "let o={[Symbol.toPrimitive](){return {}}};String(o)",
        "let s=Symbol(),o={};Object.defineProperty(o,s,{value:1});Object.defineProperty(o,s,{get(){return 1}})",
    ] {
        check(&format!(
            "try{{{op};0}}catch(e){{e instanceof TypeError&&42}}"
        ))
    }
}

#[test]
fn iterators_observe_mutation_and_keep_private_state() {
    for s in [
        "let a=[10];let i=a.values();i.next();a.push(42);let x=i.next().value;i.next();a.push(1);i.next().done&&x",
        "let a=[,42];let i=a.entries();i.next().value[1]===undefined&&i.next().value[1]",
        "let a=[4,2];let i=a.keys();i.next().value===0&&i.next().value===1&&i.next().done&&42",
        "let i=[42].values();i[Symbol.iterator]()===i&&i.next().value",
        "let i=[42].values();Object.freeze(i);i.next().value",
        "let i=Array.prototype.values.call({get length(){return 1},get 0(){return 42}});i.next().value",
        "let i=Array.prototype.values.call({length:1,get 0(){return i.next().done&&42}});i.next().value",
        "let s='\\ud83c\\udf31\\ud800!';let i=s[Symbol.iterator]();i.next().value.length===2&&i.next().value==='\\ud800'&&i.next().value==='!'&&i.next().done&&42",
        "let v=new Uint8Array(2);v[0]=42;v[Symbol.iterator]().next().value",
        "function f(){return arguments[Symbol.iterator]().next().value}f(42)",
        "Array.prototype.values===Array.prototype[Symbol.iterator]&&42",
    ] {
        check(s)
    }
}

#[test]
fn iterator_protocol_resumes_getters_and_calls() {
    for s in [
        "let n=0;let v={[Symbol.iterator](){return {next(){return {done:n++>0,value:42}}}}};[...v][0]",
        "let n=0;let v={get [Symbol.iterator](){n++;return function(){return {get next(){n++;return function(){return {get done(){return n++>2},get value(){return 40}}}}}}}};let a=[...v];n===4&&a[0]+2",
        "let a=[1];a[Symbol.iterator]=function(){return [40,2].values()};function sum(x,y){return x+y}sum(...a)",
        "let i=[1,42].values();i.next();[...i][0]",
        "let v={[Symbol.iterator](){return {next(){return {get done(){throw 42}}}}}};try{[...v]}catch(x){x}",
        "let a=[];a[Symbol.iterator]=null;try{[...a]}catch(e){e instanceof TypeError&&42}",
        "let i=[1].values();try{i.next.call({})}catch(e){e instanceof TypeError&&42}",
        "let a={[Symbol.iterator](){return 1}};try{[...a]}catch(e){e instanceof TypeError&&42}",
    ] {
        check(s)
    }
}

#[test]
fn well_known_protocols_order_and_receivers() {
    for s in [
        "let x={[Symbol.hasInstance](v){return this.n===v},n:42};42 instanceof x&&42",
        "let x={get [Symbol.hasInstance](){return function(v){return v===3}}};3 instanceof x&&42",
        "let s={[Symbol.split](x,n){return x==='abc'&&this===s&&n}};'abc'.split(s,42)",
        "Object.defineProperty(Boolean.prototype,Symbol.split,{get(){throw 3}});'atrueb'.split(true)[1]==='b'&&42",
        "let x={get [Symbol.toStringTag](){return 'ok'}};Object.prototype.toString.call(x)==='[object ok]'&&42",
        "let r;let a={};a[Symbol.toPrimitive]=function(){r=arguments};a+0;r[0]==='default'&&42",
        "let x=42;try{Symbol()-{valueOf(){x=0}}}catch(e){e instanceof TypeError&&x}",
        "let x=0;try{Symbol()+{valueOf(){x=42}}}catch(e){e instanceof TypeError&&x}",
        "let x=0;try{Symbol()<{valueOf(){x=42}}}catch(e){e instanceof TypeError&&x}",
        "let o={toString(){throw 3}};try{null[o]++}catch(e){e instanceof TypeError&&42}",
        "Array[Symbol.species]===Array&&ArrayBuffer[Symbol.species]===ArrayBuffer&&42",
    ] {
        check(s)
    }
}

#[test]
fn species_construction_resumes_including_bound_constructors() {
    for s in [
        "let b=new ArrayBuffer(1),r;new Uint8Array(b)[0]=42;b.constructor={[Symbol.species]:function(n){return r=new ArrayBuffer(n+1)}};b.slice()===r&&r.byteLength===2&&new Uint8Array(r)[0]",
        "let b=new ArrayBuffer(4),x=0;b.constructor={get [Symbol.species](){x++;return function(n){x++;return new ArrayBuffer(n)}}};b.slice(1,3).byteLength===2&&40+x",
        "let b=new ArrayBuffer(42);b.constructor={[Symbol.species]:ArrayBuffer.bind(null)};b.slice().byteLength",
        "let b=new ArrayBuffer(42);b.constructor={[Symbol.species]:null};b.slice().byteLength",
        "let b=new ArrayBuffer(42);function F(n){return new ArrayBuffer(arguments.length===1&&this instanceof F?n:0)}b.constructor={[Symbol.species]:F.bind(null)};b.slice().byteLength",
        "let b=new ArrayBuffer(1);b.constructor={[Symbol.species]:function(){throw 42}};try{b.slice()}catch(e){e}",
        "let b=new ArrayBuffer(1);b.constructor={[Symbol.species]:1};try{b.slice();0}catch(e){e instanceof TypeError&&42}",
        "let b=new ArrayBuffer(1);b.constructor={[Symbol.species]:{}};try{b.slice();0}catch(e){e instanceof TypeError&&42}",
        "let b=new ArrayBuffer(1);b.constructor={[Symbol.species]:()=>new ArrayBuffer(1)};try{b.slice();0}catch(e){e instanceof TypeError&&42}",
        "let b=new ArrayBuffer(1);b.constructor={[Symbol.species]:function(){return b}};try{b.slice();0}catch(e){e instanceof TypeError&&42}",
        "let b=new ArrayBuffer(1);b.constructor={[Symbol.species]:function(){return new ArrayBuffer(0)}};try{b.slice();0}catch(e){e instanceof TypeError&&42}",
        "let b=new ArrayBuffer(1);b.constructor={[Symbol.species]:Symbol};try{b.slice();0}catch(e){e instanceof TypeError&&42}",
        "let b=new ArrayBuffer(1);b.constructor={[Symbol.species]:function(){return {}}};try{b.slice();0}catch(e){e instanceof TypeError&&42}",
    ] {
        check(s)
    }
}

#[test]
fn lazy_installation_respects_prior_observations_and_integrity() {
    for s in [
        "let a=Array.prototype,f=a.values;delete a.values;a[Symbol.iterator]===f&&42",
        "let a=Array;Array=null;a[Symbol.species]===a&&42",
        "let j=JSON;JSON=null;j[Symbol.toStringTag]==='JSON'&&42",
        "let a=Object.freeze(Array.prototype);a[Symbol.iterator]===a.values&&Object.isFrozen(a)&&42",
        "let v=Object.getOwnPropertySymbols(Array.prototype);v[0]===Symbol.iterator&&v[1]===Symbol.unscopables&&42",
        "let v=Object.getOwnPropertyDescriptors(Array.prototype);v[Symbol.iterator].value===Array.prototype.values&&42",
        "function f(){Object.freeze(arguments);return arguments[Symbol.iterator]().next().value}f(42)",
        "function f(){let x=Object.getOwnPropertyDescriptors(arguments);return x[Symbol.iterator].value===Array.prototype.values&&42}f()",
        "function f(){return arguments[Symbol.iterator]() .next().value}Array.prototype.values=null;f(42)",
        "let i=Array.prototype.values.call({get length(){if(!k++){i.next();return 1}return 0},0:42}),k=0;i.next().value",
    ] {
        check(s)
    }
}
