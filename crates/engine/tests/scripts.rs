use ruvex_engine::{Exception, Progress, Task, Value, compile_scripts};
const LIMIT: usize = 1 << 18;

fn check(parts: &[&str], expected: Progress<'_>, last: u16) {
    let p = compile_scripts(parts).unwrap_or_else(|e| panic!("{parts:?}: {e:?}"));
    let mut direct = Task::start(&p, LIMIT).unwrap();
    let mut fuel = 20000;
    assert_eq!(direct.resume(&mut fuel), expected, "{parts:?}");
    assert_eq!(direct.script_index(), last);
    let cost = 20000 - fuel;
    let mut paused = Task::start(&p, LIMIT).unwrap();
    paused.set_collection_interval(core::num::NonZeroU32::new(1));
    for n in 1..=cost {
        let before = paused.position();
        assert_eq!(paused.resume(&mut 0), Progress::Paused);
        assert_eq!(paused.position(), before);
        paused.collect().unwrap();
        let mut unit = 1;
        let r = paused.resume(&mut unit);
        assert_eq!(
            r,
            if n == cost {
                expected
            } else {
                Progress::Paused
            },
            "{parts:?} at {before}"
        );
        assert_eq!(unit, 0);
    }
    assert_eq!(paused.script_index(), last);
    paused.collect().unwrap();
    assert_eq!(paused.resume(&mut 0), expected);
}

#[test]
fn lexical_names_can_shadow_global_prototype_properties() {
    check(
        &[
            "function read(){return Array}",
            "let Array=42;typeof this.Array==='function'&&read()",
        ],
        Progress::Done(Value::Number(42.)),
        1,
    );
    check(
        &[
            "const Number=42;",
            "try{Number=0}catch(e){e instanceof TypeError&&Number}",
        ],
        Progress::Done(Value::Number(42.)),
        1,
    );
    check(
        &[
            "'use strict';toString=42;typeof Object.prototype.toString==='function'&&globalThis.toString",
        ],
        Progress::Done(Value::Number(42.)),
        0,
    );
    check(
        &["Object.prototype.extra=42;", "extra"],
        Progress::Done(Value::Number(42.)),
        1,
    );
    check(
        &["delete Object.prototype.toString;typeof toString==='undefined'&&42"],
        Progress::Done(Value::Number(42.)),
        0,
    );
    check(
        &["typeof toString==='function'&&42"],
        Progress::Done(Value::Number(42.)),
        0,
    );
    for name in [
        "toString",
        "toLocaleString",
        "valueOf",
        "constructor",
        "__proto__",
    ] {
        check(
            &[&format!("const {name}=42;"), &format!("(()=>{name})()")],
            Progress::Done(Value::Number(42.)),
            1,
        );
    }
    check(
        &["const toString=42;typeof globalThis.toString==='function'&&toString"],
        Progress::Done(Value::Number(42.)),
        0,
    );
}

#[test]
fn scripts_have_separate_declaration_phases_and_one_shared_realm() {
    let ok = Progress::Done(Value::Number(42.));
    for parts in [
        ["let x=39;function f(){return ++x}", "var y=f();", "f();f()"],
        [
            "function f(){return later()}",
            "function later(){return 42}",
            "f()",
        ],
        ["var x=42", "var x;", "x"],
        ["var x=41", "var x=x+1", "x"],
        ["let a=typeof x", "let x=1", "a==='undefined'&&x+41"],
        [
            "function f(){return typeof x}",
            "let a=f()",
            "let x=42;f()==='number'&&a==='undefined'&&x",
        ],
        [
            "function f(){return typeof x}",
            "let y=0",
            "try{f()}catch(e){y=42}let x;y",
        ],
        ["let x;", "x=42", "x"],
        ["var o={x:40};let f=()=>++o.x", "f()", "f()"],
        ["function f(){return '4'+'2'}", "let x=f()", "x==='42'&&42"],
        ["function f(){return 41n}", "let x=f()", "x+1n===42n&&42"],
        ["Array.prototype.x=42", "let a=[]", "a.x"],
        [
            "'use strict';function f(){return this}",
            "q=42;",
            "f()===undefined&&q",
        ],
        [
            "let a=[];for(let i=0;i<2;i++)a.push(()=>i)",
            "let b=[];for(let i=40;i<42;i++)b.push(()=>i)",
            "a[1]()+b[1]()",
        ],
        [
            "function f(){let n=40;return ()=>++n}",
            "const fn=f()",
            "fn();fn()",
        ],
        ["const add=x=>y=>x+y", "var f=add(40)", "f(2)"],
        ["var x=40//", "x++//", "++x"],
    ] {
        check(&parts, ok, 2)
    }
    check(&["42", ""], Progress::Done(Value::Undefined), 1);
    check(
        &["let x=0", "'use strict';y=42"],
        Progress::Thrown(Exception::ReferenceError),
        1,
    );
    check(
        &["const x=0", "x=42"],
        Progress::Thrown(Exception::TypeError),
        1,
    );
    check(
        &["let x", "var x"],
        Progress::Thrown(Exception::SyntaxError),
        1,
    );
    check(
        &["var x", "const x=42"],
        Progress::Thrown(Exception::SyntaxError),
        1,
    );
    check(&["throw 0", "42"], Progress::Raised(Value::Number(0.)), 0);
    check(
        &["function f(){throw 42}", "f()", "0"],
        Progress::Raised(Value::Number(42.)),
        1,
    );
}

#[test]
fn linked_tasks_do_not_share_mutations_or_closure_state() {
    let p = compile_scripts(&[
        "let a=[];var n=40;function next(){a.push(++n)}",
        "next();next();a[1]",
    ])
    .unwrap();
    let mut a = Task::start(&p, LIMIT).unwrap();
    let mut b = Task::start(&p, LIMIT).unwrap();
    assert_eq!(a.resume(&mut 10), Progress::Paused);
    assert_eq!(b.resume(&mut 1000), Progress::Done(Value::Number(42.)));
    assert_eq!(a.resume(&mut 1000), Progress::Done(Value::Number(42.)));
    assert!(compile_scripts(&[]).is_err());
    assert!(compile_scripts(&[""; 257]).is_err());
    assert!(compile_scripts(&["if(1){", "42}"]).is_err());
}

#[test]
fn each_script_publishes_only_its_current_global_properties() {
    check(
        &[
            "var z;let s='';for(let k in this)s+=k;var a;",
            "let hidden;for(let k in this)s+=k;var x;",
            "s==='zazax'&&42",
        ],
        Progress::Done(Value::Number(42.)),
        2,
    );
}

#[test]
fn identifiers_keep_local_source_coordinates_and_shared_spelling() {
    for parts in [
        [r"let \u03b1=40", r"α+=2", r"\u{3b1}"],
        [r"let 𐐀=42", r"function f(){return \u{10400}}", "f()"],
        [r"function \u0066(){return v}", r"let \u0076=42", "f()"],
        [
            r"class C{#\u0078=42;f(){return this.#x}}",
            r"let x=new \u0043()",
            r"x.\u0066()",
        ],
    ] {
        check(&parts, Progress::Done(Value::Number(42.)), 2);
    }
}

#[test]
fn array_factories_initialize_elements_and_box_array_like_inputs() {
    for source in [
        "Array.from([42])[0]",
        "Array.of(42)[0]",
        "Array.from([]).length+Array.of().length+42",
        "Array.from('ab').length+40",
        "Array.from('a\\uD83C\\uDF0Cb').length+39",
        "function* g(){yield 21;yield 20}let a=Array.from(g(),(x,i)=>x+i);a[0]+a[1]",
        "Array.from('x',function(v,i){return arguments.length+this.x+i},{x:40})[0]",
        "Array.from({length:2,0:2,1:40},(v,i)=>v+i)[1]+1",
        "let a=Array.from({length:1});0 in a && a[0]===undefined?42:0",
        "String.prototype[Symbol.iterator]=null;let a=Array.from('abc');a[2]==='c'?42:0",
        "let a=[42];a[Symbol.iterator]=null;Array.from(a)[0]",
    ] {
        check(&[source], Progress::Done(Value::Number(42.)), 0);
    }
}

#[test]
fn array_factory_construction_and_callback_order() {
    for source in [
        "let x=0;try{Array.from(null)}catch(e){x=e instanceof TypeError?42:0}x",
        "function C(){this.n=arguments.length}let a=Array.from.call(C,[42]);a[0]-a.n",
        "function C(n){this.n=n+arguments.length}let a=Array.from.call(C,{length:1,0:40});a[0]+a.n",
        "function C(n){this.n=n}let a=Array.of.call(C,40,1);a.n+a[0]",
        "class A extends Array{}let a=A.from([42]);a instanceof A?a[0]:0",
        "class A extends Array{}let a=A.of(42);a instanceof A?a[0]:0",
        "let x=Array.from.call(()=>1,[42]);Array.isArray(x)?x[0]:0",
        "function C(x){this.n=arguments.length+x}let a=Array.from.call(C.bind(null,1),[40]);a.n+a[0]",
        "let s='';let a={get [Symbol.iterator](){s+='a';return function*(){s+='c';yield 42}}};function C(){s+='b'}let v=Array.from.call(C,a);s==='abc'?v[0]:0",
        "let x=0;function* g(){try{yield 2}finally{x=40}}try{Array.from(g(),()=>{throw 2})}catch(e){x+=e}x",
        "let x=0;function* g(){try{yield 2}finally{x=40}}function C(){return Object.freeze({})}try{Array.from.call(C,g())}catch(e){x+=e instanceof TypeError?2:0}x",
        "let n=0;function C(){return {set length(v){n+=v}}}let o=Array.of.call(C,40,0);o[0]+n",
        "let x=0;let o={get length(){x++;return {valueOf(){x++;return 1}}},0:40};Array.from(o)[0]+x",
        "let a=[0,1,2,3,4,5,6];function C(){return a}Array.from.call(C,[41]);a[0]+a.length",
        "Array.of.call(()=>0,42)[0]",
        "function* G(){}let a=Array.of.call(G,42);Array.isArray(a)?a[0]:0",
    ] {
        check(&[source], Progress::Done(Value::Number(42.)), 0);
    }
}

#[test]
fn array_factory_iterator_capture_and_abrupt_closing() {
    for source in [
        "let x=42;let s={get [Symbol.iterator](){x=0}};try{Array.from(s,null)}catch(e){}x",
        "let x=42;let s={[Symbol.iterator](){x=0}};function C(){throw 0}try{Array.from.call(C,s)}catch(e){}x",
        "let s={*[Symbol.iterator](){yield 42}};function C(){s[Symbol.iterator]=null}Array.from.call(C,s)[0]",
        "let n=0;let s={[Symbol.iterator](){return this},get next(){n++;return function(){this.next=null;return n>1?{done:true}:(n++,{value:40})}}};Array.from(s)[0]+n",
        "let n=0;let s={length:2,get 0(){n++;return n},get 1(){return n}};Array.from(s,v=>(n+=20,v))[1]+21",
        "let n=0;let s={get length(){n++;return 1},get 0(){return 40}};function C(a){n+=a}Array.from.call(C,s)[0]+n",
        "let a={length:2,0:42,1:2};let b=Array.from(a,(v,i)=>{a.length=0;return v});b[0]+b[1]-b.length",
        "let a=[41,0];let b=Array.from(a,x=>{a.length=0;return x});b[0]+b.length",
        "let n=0;let a={[Symbol.iterator](){return this},next(){return {value:1}},return(){n=40;throw 9}};try{Array.from(a,()=>{throw 2})}catch(e){n+=e}n",
        "let n=0;let a={[Symbol.iterator](){return this},next(){return {value:1}},get return(){n=40;throw 9}};try{Array.from(a,()=>{throw 2})}catch(e){n+=e}n",
        "let n=0;let a={[Symbol.iterator](){return this},next(){throw 42},return(){n=2}};try{Array.from(a)}catch(e){n+=e}n",
        "let n=0;let a={[Symbol.iterator](){return this},next(){return {get value(){throw 42}}},return(){n=2}};try{Array.from(a)}catch(e){n+=e}n",
        "let n=0;let a={[Symbol.iterator](){return this},next(){return {get done(){throw 42}}},return(){n=2}};try{Array.from(a)}catch(e){n+=e}n",
        "let n=0;let a={[Symbol.iterator](){return this},next(){return {done:true}},return(){n=2}};function C(){return {set length(v){throw 42}}}try{Array.from.call(C,a)}catch(e){n+=e}n",
    ] {
        check(&[source], Progress::Done(Value::Number(42.)), 0);
    }
}

#[test]
fn array_factory_results_and_typed_conversions_survive_collection() {
    for source in [
        "let n=0;let a={get [Symbol.iterator](){n++;return undefined},get length(){return 1},get 0(){return 41}};Array.from(a)[0]+n",
        "let a={get [Symbol.iterator](){return null},length:1,0:42};Array.from(a)[0]",
        "let n=42;let a={[Symbol.iterator]:true,get length(){n=0}};try{Array.from(a)}catch(e){}n",
        "let n=0;function C(){return Object.defineProperty({},'length',{value:1})}try{Array.of.call(C,11)}catch(e){if(e instanceof TypeError)n=42}n",
        "let n=0;function C(){}C.prototype={set 0(v){n=1},set length(v){n+=v}};let a=Array.from.call(C,[41]);a[0]+n",
        "let n=0;function C(){return Object.freeze([])}try{Array.of.call(C)}catch(e){if(e instanceof TypeError)n=42}n",
        "let n=0;try{Array.from({length:Infinity})}catch(e){if(e instanceof RangeError)n=42}n",
        "let x=0;function* g(){try{yield 3}finally{x=42}}try{Array.from(g(),()=>{throw undefined})}catch(e){if(e!==undefined)x=0}x",
        "function* g(){yield 2}Array.from(g(),(v,i)=>Array.from(g(),q=>q+38)[0]+v)[0]",
        "let a=Array.of.call(class A extends Array{},42);a instanceof Array?a[0]:0",
        "let x=0;function C(n){x=n;throw 7}try{Array.from.call(C,{length:Infinity})}catch(e){}x===9007199254740991?42:0",
        "let x=0;function C(n){x=n+42}Array.from.call(C,{length:-2});x",
        "let s={length:2,0:20,1:22};function C(){return s}Array.from.call(C,s);s[0]+s[1]",
        "let u=new Uint8Array(1);function C(){return u}try{Array.from.call(C,[{valueOf(){return 42}}])}catch(e){}u[0]",
        "let n=0;function C(){return new Uint8Array(1)}function* g(){try{yield {valueOf(){throw 40}}}finally{n=2}}try{Array.from.call(C,g())}catch(e){n+=e}n",
        "function C(n){this.n=new.target===C?41:0}Array.of.call(C,0).n+1",
        "function* g(){yield 41;yield 1}Array.from(g().map(v=>v+1))[0]",
        "let n=0;function* g(){try{yield 1}finally{n=42}}try{Array.from(g(),()=>Symbol()+1)}catch(e){}n",
        "Number.prototype.length=1;Number.prototype[0]=42;Array.from(1)[0]",
        "let n=0;let o={get [Symbol.iterator](){throw 42}};try{Array.from(o)}catch(e){n=e}n",
        "function f(v,i){return this.x+v+i}Array.from([40],f.bind({x:2}))[0]",
        "let a=Array.of(42);let d=Object.getOwnPropertyDescriptor(a,'0');d.enumerable&&d.writable&&d.configurable?d.value:0",
    ] {
        check(&[source], Progress::Done(Value::Number(42.)), 0);
    }
}

#[test]
fn array_transforms_observe_live_inputs_and_species() {
    for source in [
        "[21].map(x=>x*2)[0]",
        "[21,42].filter(x=>x>30)[0]",
        "let a=[,40,].map((v,i)=>v+i);0 in a?0:a[1]+1",
        "let a=[,42,,].filter(()=>1);a.length===1?a[0]:0",
        "[41].map(function(x,i,a){return x+i+this.y+a.length-1},{y:1})[0]",
        "[41,42].filter(function(x,i,a){return this.y===i&&arguments.length===3&&a[1]===x},{y:1})[0]",
        "class A extends Array{}let a=new A(41,0);let b=a.map(x=>x+1);b instanceof A?b[0]:0",
        "class A extends Array{}let a=new A(42,0);let b=a.filter(x=>x);b instanceof A?b[0]:0",
        "class A extends Array{static get [Symbol.species](){return null}}let a=new A(42,0);let b=a.map(x=>x);b instanceof A?0:b[0]",
        "function R(n){this.size=n}let a=[40,2];a.constructor={[Symbol.species]:R};let b=a.map(x=>x);b instanceof R&&b.length===undefined?b[0]+b.size:0",
        "function R(n){this.size=n}let a=[42,2];a.constructor={[Symbol.species]:R};let b=a.filter(x=>x>2);b instanceof R&&b.length===undefined?b[0]-b.size:0",
        "let x=0;let a=[40];Object.defineProperty(a,'constructor',{get(){x++;return {get [Symbol.species](){x++;return Array}}}});a.map(v=>v+x)[0]",
        "let x=0;let a=[1];Object.defineProperty(a,'constructor',{get(){throw 42}});try{a.filter(v=>v)}catch(e){x=e}x",
        "let x=0;let a=[1];a.constructor={[Symbol.species]:()=>0};try{a.map(v=>v)}catch(e){if(e instanceof TypeError)x=42}x",
        "let n=42;let a=[1];Object.defineProperty(a,'constructor',{get(){n=1;return Array}});try{a.map(null)}catch(e){}n",
        "Array.prototype.map.call({get constructor(){throw 0},length:1,0:42},v=>v)[0]",
    ] {
        check(&[source], Progress::Done(Value::Number(42.)), 0);
    }
}

#[test]
fn array_transforms_retain_results_across_reentrant_calls() {
    for source in [
        "let a=[,,];let proto=Object.create(Array.prototype);proto[1]=42;Object.setPrototypeOf(a,proto);a.filter(x=>1)[0]",
        "let a=[42];let b=a.filter((x,i,o)=>{o[i]=0;return true});b[0]",
        "let a=[1,42,2];let b=a.map((v,i)=>{delete a[2];return v});b.length===3&&!(2 in b)?b[1]:0",
        "let a=[42];let b=a.filter((v,i)=>{a.push(1);return 1});b.length===1?b[0]:0",
        "let a=[1,,,];let b=a.map((v,i)=>{a[2]=42;return v});b[2]",
        "let a=[21];a.constructor={[Symbol.species]:Uint8Array};let b=a.map(x=>({valueOf(){return x*2}}));b[0]",
        "let a=[{valueOf(){return 42}}];function C(){return new Uint8Array(1)}a.constructor={[Symbol.species]:C};a.filter(x=>true)[0]",
        "function R(){return Object.freeze({})}let a=[1];a.constructor={[Symbol.species]:R};let x=0;try{a.map(v=>v)}catch(e){if(e instanceof TypeError)x=42}x",
        "Array.from([41]).map(v=>[v].filter(x=>x).map(x=>x+1)[0])[0]",
        "Array.prototype.map.call('42',x=>+x).reduce((a,v)=>a*10+v,0)",
        "let a=[41];function R(n){return a}a.constructor={[Symbol.species]:R};a.map(v=>v+1);a[0]",
        "let x=0;try{new Array.of()}catch(e){if(e instanceof TypeError)x=42}x",
        "let x=0;try{new Array.from([])}catch(e){if(e instanceof TypeError)x=42}x",
        "let a=[0];Object.defineProperty(a,'0',{get(){delete a[0];return 42}});a.filter(x=>x)[0]",
    ] {
        check(&[source], Progress::Done(Value::Number(42.)), 0);
    }
}

#[test]
fn built_in_function_metadata_is_created_in_declaration_order() {
    check(
        &[
            "let keys=Object.getOwnPropertyNames(Function.prototype);keys[0]==='length'&&keys[1]==='name'&&keys.indexOf('constructor')>1?42:0",
        ],
        Progress::Done(Value::Number(42.)),
        0,
    );
}

#[test]
fn array_search_observes_bounds_and_numeric_equality() {
    for source in [
        "[0,42,42].indexOf(42)+41",
        "[42,0,42].lastIndexOf(42)+40",
        "[NaN].includes(NaN)?42:0",
        "[NaN].indexOf(NaN)+43",
        "[0].lastIndexOf(-0)+42",
        "[,].includes(undefined)?42:0",
        "[,].indexOf(undefined)+43",
        "[0,42].at(-1)",
        "[42,0,42].indexOf(42,-2)+40",
        "let a=[42,42];a.lastIndexOf(42)+a.lastIndexOf(42,undefined)+41",
        "Array.prototype.indexOf.call('abc','b')+41",
        "let s=Symbol();[Symbol(),s].indexOf(s)+41",
        "let x={};[{},x].indexOf(x)+41",
        "let p=Object.create(Array.prototype);p[2]=42;let a=[,,,];Object.setPrototypeOf(a,p);a.indexOf(42)+40",
        "let a=[0,0];Object.defineProperty(a,0,{get(){a[1]=42;return 0}});a.indexOf(42)+41",
        "let x=42;[].includes(0,{valueOf(){x=0}});x",
        "let x=40;[].at({valueOf(){x+=2;return 0}});x",
        "[41,42].at(-1.9)",
        "let x=0;let a={get length(){x=40;return 1},get 0(){return x}};Array.prototype.at.call(a,{valueOf(){x+=2;return 0}})",
        "[42,0,42].lastIndexOf(42,Infinity)+40",
        "[42].lastIndexOf(42,-Infinity)+43",
        "Array.prototype.indexOf.call({length:4294967298,4294967296:42},42,4294967295)-4294967254",
        "Array.prototype.at.call({length:9007199254740991,9007199254740990:42},-1)",
        "let a=[42,0];Object.defineProperty(a,1,{get(){throw 1}});a.includes(42)?42:0",
    ] {
        check(&[source], Progress::Done(Value::Number(42.)), 0);
    }
}

#[test]
fn array_search_resumes_after_conversion_and_sparse_lookups() {
    for source in [
        "[,undefined].indexOf(undefined)+41",
        "[undefined,,].lastIndexOf(undefined)+42",
        "[42,0].at(-0.9)",
        "Array.prototype.at.call(new Uint8Array([42]),-1)",
        "let n=0;let a={get length(){n++;return {valueOf(){n++;return 1}}},0:40};Array.prototype.at.call(a,0)+n",
        "let a=[,1];Object.defineProperty(a,0,{get(){delete a[1];return 0}});a.indexOf(1)+43",
        "let a=[0,42];Object.defineProperty(a,0,{get(){throw 1}});a.lastIndexOf(42)+41",
        "let a=[1];Object.defineProperty(a,0,{get(){delete a[0];return 42}});a.at(0)",
        "[1n,2n].lastIndexOf(2n)+41",
        "let a={valueOf(){throw 1}};[a].includes(0)?0:42",
        "let a=[];a[4294967294]=42;a.indexOf(42)-4294967252",
        "let a=[];a[0]=42;a.length=4294967295;a.lastIndexOf(42)+42",
        "let a=[];a.length=4294967295;a.includes(0)?0:42",
        "Array.prototype.lastIndexOf.call({length:9007199254740991,9007199254740990:42},42)-9007199254740948",
        "[-0].lastIndexOf(+0)+42",
        "[NaN].lastIndexOf(NaN)+43",
        "[42].indexOf(42,NaN)+42",
        "let x=0;try{[1].indexOf(42,{valueOf(){throw 42}})}catch(e){x=e}x",
        "let a=[,];let p=Object.create(Array.prototype);Object.defineProperty(p,0,{get(){return this.x}});a.x=42;Object.setPrototypeOf(a,p);a.at(0)",
        "Array.prototype.at.call('42',0)*10+2",
        "[42].indexOf(\"42\")+43",
        "[42].at(Infinity)===undefined?42:0",
        "let n=0;try{[42].includes(42,Symbol())}catch(e){if(e instanceof TypeError)n=42}n",
        "let n=0;try{[42].at(0n)}catch(e){if(e instanceof TypeError)n=42}n",
        "[1,42,3].lastIndexOf(42,-2)+41",
        "let x=42;[].lastIndexOf(0,{valueOf(){x=0}});x",
        "Array.prototype.includes.call({0:42,length:1},42)?42:0",
        "let a=[0];a.indexOf(42,{valueOf(){a[0]=42;return 0}})+42",
        "let a=[42,0];a.includes(undefined,{valueOf(){a.length=1;return 1}})?42:0",
        "let x=0;try{new Array.prototype.at()}catch(e){if(e instanceof TypeError)x=42}x",
    ] {
        check(&[source], Progress::Done(Value::Number(42.)), 0);
    }
}

#[test]
fn generator_frames_survive_suspension_and_collection() {
    for source in [
        "function* g(){yield 42}g().next().value",
        "(function*(){return 42})().next().value",
        "let n=0;function* g(x=(n+=42)){n=0;yield x}let t=g();n",
        "function* g(){yield 42}g().next(1).value",
        "function* g(){return (yield 1)+2}let t=g();t.next();t.next(40).value",
        "function* g(i){yield i++;yield i}let a=g(20),b=g(21);a.next();a.next().value+b.next().value",
        "function* g(){return 42}let t=g(),a=t.next(),b=t.next();a.done&&b.done&&b.value===undefined?a.value:0",
        "let n=0;function* g(){n++;yield 1}let t=g();t.return(42).value-n",
        "let n=0;function* g(){n++;yield 1}let t=g();try{t.throw(42)}catch(e){n=e-n}n",
        "function* g(){try{yield 1}catch(e){yield e}}let t=g();t.next();t.throw(42).value",
        "function* g(){try{yield 1}finally{yield 2}}let t=g();t.next();t.return(40).value+t.next().value",
        "function* g(){try{t.next()}catch(e){if(e instanceof TypeError)yield 42}}let t=g();t.next().value",
        "function* g(){yield 42}let t=g();t[Symbol.iterator]()===t?t.next().value:0",
        "function* a(){yield 40;return 2}function* b(){return yield* a()}let t=b();t.next().value+t.next().value",
        "let n=0;function* g(){try{yield 40}finally{n+=2}}for(let v of g()){n+=v;break}n",
        "function* g(){let x=1;yield ()=>x;x=42}let t=g(),f=t.next().value;t.next();f()",
        "let d={v:42,*g(){yield this.v}};d.g().next().value",
        "function* g(d){return d?.[yield 1]??42}let t=g(null);let v=t.next();v.done?v.value:0",
        "class A{*g(){yield 40}}class B extends A{*g(){yield super.g().next().value+2}}new B().g().next().value",
        "function* g(){}let n=0;try{new g()}catch(e){if(e instanceof TypeError)n=42}n",
        "function* g(){let x={v:40};x.v += yield 0;return x.v}let t=g();t.next();t.next(2).value",
        "function* g({x}={x:40}){yield ()=>x+2}g().next().value()",
        "let n=0;function* g(){try{try{yield 1}finally{n+=2}}finally{n+=40}}let t=g();t.next();t.return();n",
        "let f=function*(){yield 42};f.name==='f'?f().next().value:0",
        "function* g(){yield\n42;return 42}let t=g();t.next().value===undefined?t.next().value:0",
        "function* g(){yield 1;throw 42}let t=g(),x=0;t.next();try{t.next()}catch(e){x=e}t.next().done?x:0",
        "function* g(){yield 1}let t=g();t.next();t.return(2);t.return(42).value",
        "function* g(){}let t=g(),x=0;t.next();try{t.throw(42)}catch(e){x=e}x",
        "function* g(){try{yield 1}finally{return 42}}let t=g();t.next();t.throw(3).value",
        "function* g(){try{yield 0}finally{yield 1}}let t=g();t.next();t.return(2);t.return(42).value",
        "function* g(){try{yield 0}finally{yield 1}}let t=g(),n=0;t.next();t.throw(42);try{t.next()}catch(e){n=e}n",
        "function* g(){yield* [40,2]}let t=g();t.next().value+t.next().value",
        "function* i(){try{yield 1}finally{return 42}}function* g(){return yield* i()}let t=g();t.next();t.return(0).value",
        "function* i(){try{yield 1}catch(e){yield e}}function* g(){yield* i()}let t=g();t.next();t.throw(42).value",
        "function* g(){yield* [1];return 0}let t=g();t.next();t.return(42).value",
        "function* g(){try{yield* [1]}catch(e){return e instanceof TypeError?42:0}}let t=g();t.next();t.throw(1).value",
        "let r={value:42,done:false},o={[Symbol.iterator](){return this},next(){return r}};function* g(){yield* o}g().next()===r?42:0",
        "let n=0;let o={[Symbol.iterator](){return this},next(){return {value:0,done:false}},return(){n=42;return {}}};function* g(){try{yield* o}catch(e){return n}}let t=g();t.next();t.throw(1).value",
        "function* g(){return yield* i()}function* i(){return yield 0}let t=g();t.next();t.next(42).value",
        "class A{#x=42;*g(){yield this.#x}}new A().g().next().value",
        "class A{static *#g(){yield 42}static f(){return this.#g()}}A.f().next().value",
        "let o={v:40,*g(){let a=()=>this.v+2;yield 0;return a()}};let t=o.g();t.next();t.next().value",
        "function* g(x){yield arguments[0];return arguments.length}let t=g(40,0);t.next().value+t.next().value",
        "function* g(x){yield 0;x=42;return arguments[0]}let t=g(0);t.next();t.next().value",
        "function* g(){yield this.x}let t=g.bind({x:42})();t.next.bind(t)().value",
        "function* g(){yield 42}let t=g();t.next.call(t).value",
        "function* g(){yield 40;yield 2}g().reduce((a,b)=>a+b,0)",
        "function* g(){yield 42}let t=g();let r=t.next();Object.keys(r).join(',')==='value,done'?r.value:0",
        "function* g(){yield 42}Object.getPrototypeOf(g())===g.prototype?42:0",
        "function* g(){}let p={};g.prototype=p;Object.getPrototypeOf(g())===p?42:0",
        "function* g(){}let n=0;try{g().next.call({})}catch(e){if(e instanceof TypeError)n=42}n",
        "function* g(x=bad()){yield 0}function bad(){throw 42}let v=0;try{g()}catch(e){v=e}v",
        "function* g(x=1){let v=2;yield x;yield v;return x+v}let t=g(19);t.next().value+t.next().value+t.next().value",
        "function* g(){yield 40;yield 2}let n=0;for(let v of g())n+=v;n",
        "let n=0;function* a(){try{yield 40}finally{n+=2}}function* b(){for(let x of a()){yield x}}let it=b();n=it.next().value;it.return();n",
        "let k='x';let a={*[k](){yield 42}};a.x().next().value",
        "function* g(){let n=0;while(n<42){n=yield n}return n}let t=g();t.next();t.next(28);t.next(42).value",
        "class A{ #x=41; *g(){yield ()=>++this.#x}}let it=new A().g();let fn=it.next().value;it.return();fn()",
        "function* g(){let [x,y]=yield 0;return x+y}let t=g();t.next();t.next([40,2]).value",
        "function* g(){yield 40;yield 2}let [x,y]=g();x+y",
        "function* g(){yield 1}Object.prototype.toString.call(g())==='[object Generator]'?42:0",
        "function* g(){let x=yield;return x}let t=g();t.next(7);t.next(42).value",
        "let r={done:false,value:0};let o={[Symbol.iterator](){return this},next(){return r},return(){return r}};function* g(){yield* o}let t=g();t.next();t.return(1)===r?42:0",
        "let n=0;let o={[Symbol.iterator](){return this},next(x){this.next=undefined;return {done:++n===2,value:x}}};function* g(){return yield* o}let t=g();t.next();t.next(42).value",
        "function* g(){let a={x:40};a.x+=yield ()=>a.x=100;return a.x}let t=g();t.next().value();t.next(2).value",
        "let n=0;let o={[Symbol.iterator](){return this},next(){return {}},return(){n=2;return {}}};function* g(){let v;[v=yield 1]=o}let t=g();t.next();t.return(40).value+n",
        "let o={[Symbol.iterator](){return this},next(){return {}},return(){throw 42}};function* g(){let v;try{[v=yield 1]=o}catch(e){return e}}let t=g();t.next();t.return(0).value",
        "let n=0;function* i(){try{yield undefined}finally{n+=1}}function* o(){try{yield i()}finally{n+=2}}function* g(){let v;[[v=yield 1]]=o()}let t=g();t.next();t.return(39).value+n",
        "function* g(){yield 40}g().flatMap(x=>[x+2]).next().value",
        "function* g(){yield 40;yield 2}let a=[1,...g()];a[1]+a[2]",
        "function* g(){yield 40;yield 2}function f(a,b){return a+b}f(...g())",
        "function* g(){throw 42}let n=0;try{[...g()]}catch(e){n=e}n",
        "let d=0;function* g(){yield 1}let it=g();it[Symbol.iterator]=function(){d=42;return this};[...it];d",
        "function* g(){yield* {[Symbol.iterator](){return this},next(){return 42}}}let n=0;try{g().next()}catch(e){n=e instanceof TypeError?42:0}n",
        "function* g(){}Object.getPrototypeOf(Object.getPrototypeOf(g).constructor)===Function?42:0",
        "let s=0;function* a(){try{yield 1}finally{s=40}}function* b(){try{yield* a()}finally{s+=2}}let t=b();t.next();t.return();s",
        "function* g(){try{yield* t}catch(e){yield e instanceof TypeError?42:0}}let t=g();t.next().value",
        "function* g(a=0){yield a;return arguments[0]}let t=g(42);t.next();t.next().value",
        "let n=0;function* g(x=(n+=2)){n+=10}let t=g();try{t.throw(40)}catch(e){n+=e}n",
        "function* g(){}Object.prototype.toString.call(g)==='[object GeneratorFunction]'?42:0",
        "let d={*m(){yield this.m.name}};d.m().next().value==='m'?42:0",
        "function* g(){yield;return 42}let t=g();t.next();t.next().value",
        "function* g(){yield 42}let it=g();let o={};Object.defineProperty(o,'x',{get:it.next.bind(it)});o.x.value",
        "function* g(){return (yield null)??42}let t=g();t.next();t.next().value",
        "function* g(){yield 40;yield 2}g().map(x=>x).toArray().reduce((a,b)=>a+b,0)",
    ] {
        check(&[source], Progress::Done(Value::Number(42.)), 0);
    }
}

#[test]
fn short_circuit_references_survive_suspension_and_collection() {
    let answer = Progress::Done(Value::Number(42.));
    for source in [
        "let x=0; null?.[x++].f(x++); undefined?.(x++); 42-x",
        "let x=0; try{(null?.m)(x=42)}catch(e){} x",
        "let o={x:42,f(){return this.x}}; (o?.f)()",
        "let o={x:42,f(){return this.x}}; (o?.f)?.()",
        "let f=()=>function(){'use strict';return this===undefined?42:0}; f?.()()",
        "let n=0; let a={get m(){n++;return null}}; a?.m?.[n++]; 41+n",
        "let a={m(v){return {x:v,f(){return this.x}}}}; a?.m(...[42])?.f?.()",
        "let a={x:42}; a?.[null?.m ?? 'x']",
        "let a={x:1}; delete a?.x && delete null?.[missing] && !('x' in a) ? 42 : 0",
        "let n=0; delete ({f(){n=42}})?.f(); n",
        "class A{m(){return this.x}}class B extends A{x=42;f(){return super.m?.()}}new B().f()",
        "class C{#a; f(o){this.#a??=42;return o?.#a}}let c=new C();c.f(c)",
        "class C{#m(){return 42} f(o){return o?.#m?.()}}let c=new C();c.f(c)",
        "function F(x){this.x=x}new ({F}?.F)(42).x",
        "let o=null;try{(o?.a).x}catch(e){o=42}o",
    ] {
        check(&[source], answer, 0);
    }
}

#[test]
fn branch_polarity_preserves_effects_across_fuel_cuts() {
    for source in [
        "let n=0; if (!(++n)) throw 1; else n+=41; n",
        "let n=0; if (!!n) throw 1; else if (!!!n) n=42; n",
        "let n=0; !(n++ || n++) ? missing : n+40",
        "let a={valueOf(){throw 1}}; !(a || missing) ? 0 : 42",
        "let n=0; let o={get p(){n++;return 41},set p(x){throw x}}; (o.p ||= missing)+n",
        "let n=0; try {if (!x) n=1; let x} catch(e){n=e instanceof ReferenceError?42:0} n",
    ] {
        check(&[source], Progress::Done(Value::Number(42.)), 0);
    }
}

#[test]
fn logical_writes_only_commit_after_rhs_completion() {
    let answer = Progress::Done(Value::Number(42.));
    for source in [
        "const v=42;v||=missing;v??=missing;v",
        "let x=0;let y=1; x||=y&&=42; x===y?x:0",
        "let x=1;let o={get p(){return 0},set p(v){x+=v}};o.p||=41;x",
        "let x=1;let o={get p(){x++;return 0},set p(v){x+=v}};o.p??=41;x+40",
        "let x=0;let o={set p(v){x=v}};try{o.p??=missing}catch(e){x+=42}x",
        "let n=0;let k={toString(){n++;return 'p'}};let o={p:null};o[k]??=41;n+o.p",
        "let x=0;let a={valueOf(){x++;return 0}};(a??42)===a?42-x:0",
        "let x; x??=function(){};x.name==='x'?42:0",
        "let x; x||=class {}; x.name==='x'?42:0",
        "let x; (x)??=function(){}; x.name===''?42:0",
        "(1n??0n)===1n && (false??true)===false && (0??1)===0 ?42:0",
        "let a; function f(){return a??=42}f()+f()-42",
    ] {
        check(&[source], answer, 0);
    }
}

#[test]
fn multiline_members_and_arrow_statement_boundaries() {
    for source in [
        "let o={ f(){return 40} /*c*/ , get x(){return 2}\n}; o?.f()+o.x",
        "const f=(a,b)=>{return a+b}\nf?.(40,2)",
        "let f=[x=>{return x}\n, y=>{return y+1}\n]; f[1]?.(41)",
        "let o={valueOf(){throw 0}\n}; (o??null)===o?42:0",
        "let n=0;let obj={get v(){n++;return undefined}\n};for(;n<1;obj?.v?.[n++]){}n+41",
    ] {
        check(&[source], Progress::Done(Value::Number(42.)), 0);
    }
}

#[test]
fn name_updates_preserve_lexical_and_object_boundaries() {
    for source in [
        "item={n:41};item.n+this.item",
        "'use strict';item={n:41};item.n+this.item",
        "function f(){eval('var item=7');item={n:40};return item.n}f()+item.n+this.item",
        "let n=0;try{fixed=42}catch(e){if(e instanceof TypeError)n=40}n+fixed+this.item",
        "let n=0;try{pending=42}catch(e){if(e instanceof ReferenceError)n=40}let pending=1;n+pending+this.item",
    ] {
        check(
            &["this.item=1;let item={n:1};const fixed=1", source],
            Progress::Done(Value::Number(42.)),
            1,
        );
    }
}

#[test]
fn mixed_script_reference_modes() {
    let setup = "let n=0;Object.setPrototypeOf(this,new Proxy({x:1},{has(){return ++n%2===1},get(){throw 1}}))";
    let strict = "'use strict';try{x;throw 2}catch(e){if(!(e instanceof ReferenceError))throw e}42";
    let loose = "if(x!==undefined)throw 3;42";
    for parts in [[setup, strict, loose], [setup, loose, strict]] {
        check(&parts, Progress::Done(Value::Number(42.)), 2);
    }
    check(
        &[
            setup,
            "'use strict';function readStrict(){return x}",
            "try{readStrict();throw 2}catch(e){if(!(e instanceof ReferenceError))throw e}42",
        ],
        Progress::Done(Value::Number(42.)),
        2,
    );
    check(
        &[
            setup,
            "function readLoose(){return x}",
            "'use strict';if(readLoose()!==undefined)throw 3;42",
        ],
        Progress::Done(Value::Number(42.)),
        2,
    );
}

#[test]
fn auto_accessors_keep_per_class_brands_and_single_key_evaluation() {
    for source in [
        "let calls=0;class C{accessor [++calls]=1}let a=new C,b=new C;a[1]=40;calls+a[1]+b[1]",
        "class C{accessor x=42}let d=Object.getOwnPropertyDescriptor(C.prototype,'x');d.configurable&&!d.enumerable&&d.get.length===0&&d.set.length===1&&d.get.name==='get x'&&d.set.name==='set x'&&d.get.call(new C)",
        "class C{accessor x=1}let d=Object.getOwnPropertyDescriptor(C.prototype,'x');try{d.set.call({},3)}catch(e){e instanceof TypeError&&42}",
        "class A{accessor x=40} class B extends A{accessor x=2;f(){return super.x+this.x}}new B().f()",
        "class C{accessor #x=41; inc(){return ++this.#x}}new C().inc()",
        "class C{static accessor #x=40;static f(){return this.#x+=2}}C.f()",
        "class C{static accessor x=42} class D extends C{} try{D.x}catch(e){e instanceof TypeError&&C.x}",
        "class C{accessor x=()=>0; accessor #f=function(){}; f(){return this.x.name==='x'&&this.#f.name==='#f'&&42}}new C().f()",
        "class C{accessor get\n accessor set\n accessor async}let c=new C;c.get=40;c.set=c.async=1;c.get+c.set+c.async",
        "class C{has=#x in this;accessor #x=42;read(){return this.has&&this.#x}}new C().read()",
        "function make(){return class {accessor x=42}}let A=make(),B=make();try{Object.getOwnPropertyDescriptor(A.prototype,'x').get.call(new B)}catch(e){e instanceof TypeError&&42}",
        "class C{accessor=40;get(){return this.accessor+2}}new C().get()",
        "class C{accessor\nx=42}let c=new C;Object.hasOwn(c,'accessor')&&Object.hasOwn(c,'x')&&c.x",
    ] {
        check(&[source], Progress::Done(Value::Number(42.)), 0);
    }
}

#[test]
fn auto_accessors_share_the_packed_class_key_table() {
    let mut source = String::from("class C{");
    for i in 0..132 {
        source.push_str(&format!("accessor x{i}={i};"));
    }
    source
        .push_str("accessor #v=1; read(){return this.#v+this.x131}}let c=new C;c.x131=41;c.read()");
    let program = compile_scripts(&[&source]).unwrap();
    let mut task = Task::start(&program, 1 << 22).unwrap();
    let mut fuel = 30_000;
    assert_eq!(task.resume(&mut fuel), Progress::Done(Value::Number(42.)));
}
