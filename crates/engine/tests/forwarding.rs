use ruvex_engine::{Progress, Task, Value, compile_script};

fn check(src: &str) {
    let p = compile_script(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
    let mut full = Task::start(&p, 1 << 18).unwrap();
    let mut fuel = 100_000;
    assert_eq!(
        full.resume(&mut fuel),
        Progress::Done(Value::Number(42.)),
        "{src}"
    );
    let mut task = Task::start(&p, 1 << 18).unwrap();
    task.set_collection_interval(core::num::NonZeroU32::new(1));
    for i in 1..=100_000 - fuel {
        let before = (task.position(), task.call_depth(), task.frame_bytes());
        assert_eq!(task.resume(&mut 0), Progress::Paused);
        assert_eq!(
            before,
            (task.position(), task.call_depth(), task.frame_bytes())
        );
        task.collect().unwrap();
        let mut tick = 1;
        let step = task.resume(&mut tick);
        assert_eq!(tick, 0);
        let want = if i == 100_000 - fuel {
            Progress::Done(Value::Number(42.))
        } else {
            Progress::Paused
        };
        assert_eq!(step, want, "{src} at {i}");
    }
}

#[test]
fn call_uses_actuals_and_the_original_receiver() {
    for s in [
        "function f(x){return this.v+x}f.call({v:40},2)",
        "function f(){'use strict';return this}f.call(42)",
        "function f(){'use strict';return this===undefined?42:0}f.call()",
        "function f(){return this}f.call(null)===this?42:0",
        "function f(a){arguments[0]=40;return a+arguments[2]}f.call(null,0,1,2)",
        "function f(a=41,...xs){return a+xs[1]}f.call(...[null,undefined,0,1])",
        "let g={v:42,m(){return ()=>this.v}};g.m().call({v:1})",
        "function f(x){return this.y+x}Function.prototype.call.call(f,{y:39},3)",
        "function f(){return arguments.length+arguments[1]}f.call.call.call(f,null,1,40)",
        "let a=[];Array.prototype.push.call(a,1,41);a[0]+a[1]",
        "let c=Function.prototype.call;c.length+c.apply.length+(c.name==='call'?39:0)",
        "function f(){return 0}f.call=()=>42;f.call()",
        "let c=Function.prototype.call;delete Function.prototype.call;typeof c.call==='undefined'?42:0",
        "let c=Function.prototype.call;try{c(42)}catch(e){e instanceof TypeError?42:0}",
        "try{new Function.prototype.call()}catch(e){e instanceof TypeError?42:0}",
    ] {
        check(s)
    }
}

#[test]
fn apply_gets_array_like_values_in_order() {
    for s in [
        "function f(x,y){return this.n+x+y}f.apply({n:40},[1,1])",
        "function f(){return arguments.length+42}f.apply(null,null)",
        "function f(){return arguments.length+42}f.apply(null)",
        "function f(){return arguments.length+arguments[1]}f.apply(null,{length:'2.8',1:40})",
        "function f(x,y){return x+y}f.apply(null,{__proto__:{0:22},length:2,1:20})",
        "function f(a=40,b){return a+b}f.apply(null,[,2])",
        "function f(x){return x+arguments[1]}f.apply.call(f,null,[20,22])",
        "function f(a,...r){return a+r[0]}f.call.apply(f,[null,40,2])",
        "function f(a,...r){return a+r[0]}f.apply.apply(f,[null,[40,2]])",
        "let a=[];Array.prototype.push.apply(a,[40,2]);a[0]+a[1]",
        "let i=0;function f(x,y){return i+x+y}f.apply(null,{get length(){i++;return 2},get 0(){i++;this[1]=20;return 20}})",
        "function f(x){return x}f.apply(null,{length:{valueOf(){return 1}},0:42})",
        "function f(x){return x}f.apply(null,{get length(){return {get valueOf(){return function(){return 1}}}},0:42})",
        "function f(x){return x}f.apply(null,{length:{valueOf(){return {}},toString(){return '1'}},0:42})",
        "function f(x){return x}f.apply(null,{length:1,get 0(){return arguments.length+42}})",
        "function f(x){return x.v}f.apply(null,{length:1,get 0(){return {v:42}}})",
        "function f(){return arguments.length+42}f.apply(null,{length:-1})",
        "let a=0;function f(){}try{f.apply(null,{length:2,get 0(){a++;throw 41},get 1(){a++}})}catch(e){a+e}",
        "let x=42;try{Function.prototype.apply.call(1,null,{get length(){x=0}})}catch(e){x}",
        "function f(){}try{f.apply(null,'x')}catch(e){e instanceof TypeError?42:0}",
    ] {
        check(s)
    }
}

#[test]
fn suspended_native_methods_keep_each_call_site_separate() {
    for src in [
        "let n=0;let a={length:0,set 0(x){n=arguments.length+arguments[0]}};Array.prototype.push.call(a,41);n",
        "let n=0;let a={length:0,set 0(x){n=arguments.length+arguments[0].v}};Array.prototype.push.apply(a,[{v:41}]);n",
        "let n=0;let a={get length(){n=arguments.length;return 0},set length(v){}};Array.prototype.pop.apply(a,[]);n+42",
        "let a={get length(){throw 40}};let n=0;try{Array.prototype.pop.call(a)}catch(e){n=e}function f(x){return x+n}f.call(null,2)",
        "function g(x){return this.v+x}function f(x){return x}f.apply(null,{length:1,get 0(){return g.apply({v:41},[1])}})",
        "function f(x){return x}f.apply.call(f,null,{length:1,get 0(){return f.call(null,42)}})",
        "let x=0;function g(){throw 41}function f(){x=40}try{f.apply(null,{get length(){x++;return {valueOf(){return g.call(null)}}}})}catch(e){x+e}",
        "let a={length:2,get 0(){this.length=0;return 40},get 1(){return 2}};function f(x,y){return x+y}f.apply(null,a)",
        "function g(x){return x}function f(){'use strict';return g.call(null,this.v)}function F(){this.v=42;return f.call(this)}(new F()).v",
        "function f(){'use strict';return this.x}function g(){'use strict';return f.call(this)}g.apply({x:42},[])",
        "let f=Function.prototype.call;let a={get length(){delete Function.prototype.call;return 3},0:function(x){return x},1:null,2:42};f.apply(f,a)",
    ] {
        check(src)
    }
}

#[test]
fn tail_forwarding_does_not_grow_the_window_chain() {
    for src in [
        "'use strict';function f(x){return x?f.call(null,x-1):42}f(3000)",
        "'use strict';function f(x){return x?f.apply(null,[x-1]):42}f(3000)",
        "'use strict';function f(x){return x?f.call(...[null,x-1,42]):arguments[1]}f(2000)",
        "'use strict';function f(x,...xs){return x?f.call.apply(f,[null,x-1,42]):xs[0]}f(2000)",
        "'use strict';function f(n){if(n)return f.apply(null,[n-1]);throw 42}try{f(2500)}catch(e){e}",
    ] {
        let p = compile_script(src).unwrap();
        let mut task = Task::start(&p, 4096).unwrap();
        for i in 0..10000 {
            let step = task.resume(&mut 53);
            if step == Progress::Done(Value::Number(42.)) {
                break;
            }
            assert_eq!(step, Progress::Paused, "{src}");
            assert!(
                task.call_depth() <= 1 && task.frame_bytes() <= 4096 && i < 9999,
                "{src}"
            );
            task.collect().unwrap();
        }
    }
}

#[test]
fn descriptor_inspection_preserves_identity_and_does_not_get() {
    for src in [
        "let a={v:42};let d=Object.getOwnPropertyDescriptor(a,'v');d.enumerable&&d.configurable&&d.writable&&d.value",
        "let o={get x(){throw 1}};let d=Object.getOwnPropertyDescriptor(o,'x');typeof d.get==='function'&&d.set===undefined&&!('value' in d)&&42",
        "let o={x:42};let r=Object.getOwnPropertyDescriptors(o);r.x.value=3;o.x",
        "let o={v:42};let d=Object.getOwnPropertyDescriptor(o,{toString(){return 'v'}});d.value",
        "let o={};Object.defineProperty(o,'__proto__',{value:42});Object.getOwnPropertyDescriptors(o).__proto__.value",
        "let a=[42,,];let d=Object.getOwnPropertyDescriptors(a);d[0].value===42&&!('1' in d)&&d.length.value+40",
        "function f(x){x=42;return Object.getOwnPropertyDescriptor(arguments,0).value}f(1)",
        "let d=Object.getOwnPropertyDescriptor('42',0);!d.writable&&!d.configurable&&d.enumerable&&+d.value+38",
        "let d=Object.getOwnPropertyDescriptors('42');d.length.value+40",
        "let d=Object.getOwnPropertyDescriptor(Function.prototype,'call');d.writable&&d.configurable&&!d.enumerable&&d.value===Function.prototype.call&&42",
        "let d=Object.getOwnPropertyDescriptor(Function.prototype,'caller');let g=d.get;d.set===g&&g.length===0&&g.name===''&&42",
        "let g=Object.getOwnPropertyDescriptor(Function.prototype,'caller').get;try{g()}catch(e){e instanceof TypeError?42:0}",
        "let g=Object.getOwnPropertyDescriptor(Function.prototype,'arguments').get;function f(){'use strict';return Object.getOwnPropertyDescriptor(arguments,'callee').get===g?42:0}f()",
        "let a={get v(){throw 1}};a.hasOwnProperty('v')&&a.propertyIsEnumerable('v')&&42",
        "let a={__proto__:null,x:42};Object.prototype.hasOwnProperty.call(a,'x')&&a.x",
        "Object.prototype.propertyIsEnumerable.call('abc',1)&&!Object.prototype.propertyIsEnumerable.call('x','length')&&42",
        "try{Object.prototype.hasOwnProperty.call(null,{toString(){throw 42}})}catch(e){e}",
        "try{Object.getOwnPropertyDescriptor(null,{toString(){throw 0}})}catch(e){e instanceof TypeError?42:0}",
        "let x=0;let o={get v(){x++;return 0}};Object.getOwnPropertyDescriptors(o);x+42",
        "let a={};Object.freeze(a);Object.getOwnPropertyDescriptor(a,'v')===undefined?42:0",
    ] {
        check(src)
    }
}

#[test]
fn prototype_and_metadata_are_ordinary_properties() {
    for src in [
        "let d=Object.getOwnPropertyDescriptor(Object.prototype,'__proto__');let a={};d.set.call(a,{x:42});d.get.call(a).x",
        "let p={x:42};let a=Object.create(p);p.isPrototypeOf(a)&&a.x",
        "let a=Object.create(null);Object.setPrototypeOf(a,{v:42});a.v",
        "let a={x:42};try{Object.setPrototypeOf(a,a)}catch(e){e instanceof TypeError&&a.x}",
        "let a=Object.freeze({});try{Object.setPrototypeOf(a,{})}catch(e){e instanceof TypeError&&42}",
        "let a={};Object.getPrototypeOf(a);a.__proto__={x:42};a.x",
        "let a={};delete Object.prototype.__proto__;a.__proto__=42;a.__proto__",
        "let a={};delete Object.prototype.hasOwnProperty;typeof a.hasOwnProperty==='undefined'&&42",
        "let a={};Object.prototype.valueOf.call(a)===a&&42",
        "Object.prototype.toString.call([])==='[object Array]'&&42",
        "let x=Object.getOwnPropertyDescriptor(Array.prototype,'map');x.value.name==='map'&&x.value.length===1&&!x.enumerable&&42",
        "let a=Array.prototype;delete a.map;typeof a.map==='undefined'&&42",
        "let o={};Object.defineProperty(o,'x',{get:Object.prototype.valueOf});o.x===o&&42",
        "let g=Object.getOwnPropertyDescriptor(Function.prototype,'caller').get;let o={};Object.defineProperty(o,'x',{get:g});try{o.x}catch(e){e instanceof TypeError&&42}",
        "let d=Object.getOwnPropertyDescriptor(Function.prototype,'arguments');Object.freeze(Function.prototype);d.get===Object.getOwnPropertyDescriptor(Function.prototype,'arguments').get&&42",
        "let v={};let s=Object.prototype.toString.call(v);s==='[object Object]'&&42",
    ] {
        check(src)
    }
}

#[test]
fn unobserved_slots_preserve_shape_and_writes() {
    for src in [
        "Object.freeze(Array.prototype);let d=Object.getOwnPropertyDescriptor(Array.prototype,'push');!d.writable&&!d.configurable&&d.value===Array.prototype.push&&42",
        "let a=Array.prototype;let n=Object.getOwnPropertyNames(a).length;let m=a.map;let p=a.push;Object.getOwnPropertyNames(a).length===n&&m===a.map&&p===a.push&&42",
        "Object.defineProperty(Array.prototype,'map',{value:42});[].map",
        "let x=String.prototype;let f=x.trimLeft;delete x.trimLeft;x.trimStart===f&&42",
        "let o=Object.getOwnPropertyDescriptors(Object);o.is.value===Object.is&&o.is.value(1,1)&&42",
        "let a=Array.prototype;let x=Object.getOwnPropertyDescriptor(a,'map');delete a.map;a.map=x.value;a.map===x.value&&42",
        "Object.defineProperty(Function.prototype,'call',{writable:false});Function.prototype.call.name==='call'&&42",
        "function g(){'use strict';return this}let f=g.call;f.apply(g,[42])",
    ] {
        check(src)
    }
}
