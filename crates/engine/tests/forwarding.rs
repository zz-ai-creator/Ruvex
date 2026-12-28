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
fn assignment_preserves_descriptors_and_reentry_at_each_boundary() {
    for source in [
        "let o={a:1,set x(v){delete this.a;delete this.x;this.b=v}};o.x=41;o.x=1;o.b+o.x",
        "let p={set x(v){this.y=v}};let o=Object.create(p);o.x=42;o.y",
        "let a={x:0};Object.seal(a);a.x=42;Object.getOwnPropertyDescriptor(a,'x').configurable?0:a.x",
        "let o={};Object.defineProperty(o,'x',{value:42});o.x=0;o.x",
        "let o=Object.create(Object.freeze({x:42}));o.x=1;Object.hasOwn(o,'x')?0:o.x",
        "function f(x){arguments[0]=41;delete arguments[0];arguments[0]=1;return x+arguments[0]}f(0)",
        "let a=[1,,3];Object.preventExtensions(a);a[0]=42;a[1]=2;1 in a?0:a[0]",
        "let a={x:0};let b=Object.create(a);b.x=42;b.x-a.x",
        "let o={};Object.defineProperty(o,'x',{get(){return 42}});o.x=0;o.x",
    ] {
        check(source);
    }
}

#[test]
fn numeric_forwarding_preserves_every_budget_boundary() {
    for source in [
        "Math.max.apply(null,[1,2,3,4,5,6,7,42])",
        "Object.is(Math.min.apply(null,[3,0,4,8,-0,0,5,1]),-0)&&42",
        "Object.is(Math.max.apply(null,[-3,-0,-4,-8,0,-0,-5,-1]),0)&&42",
        "Math.hypot.apply(null,[0,0,3,0,0,4,0,0])+37",
        "Math.hypot.apply(null,[3,NaN,4,0,0,Infinity,0,0])===Infinity&&42",
        "let n=0;let v={valueOf(){n++;return -1}};isNaN(Math.min.apply(null,[1,NaN,2,v,3,v,4,5]))&&40+n",
        "Reflect.apply(String.fromCodePoint,null,[1,2,3,4,5,6,7,42]).charCodeAt(7)",
        "let a=[1,2,3,4,5,6,{valueOf(){a[7]=0;return 0}},42];Math.max.apply(null,a)",
        "let a=[1,2,3,4,5,6,7,8];Object.defineProperty(a,6,{get(){a[7]=42;return 7}});Reflect.apply(Math.max,null,a)",
    ] {
        let program = compile_script(source).unwrap();
        let mut fuel = 10_000;
        let done = Progress::Done(Value::Number(42.));
        let mut full = Task::start(&program, 1 << 18).unwrap();
        assert_eq!(full.resume(&mut fuel), done);
        let total = 10_000 - fuel;
        for split in 1..total {
            let mut task = Task::start(&program, 1 << 18).unwrap();
            let mut before = split;
            assert_eq!(task.resume(&mut before), Progress::Paused);
            assert_eq!(before, 0);
            task.collect().unwrap();
            let mut after = total - split;
            assert_eq!(task.resume(&mut after), done, "{source} at {split}");
            assert_eq!(after, 0);
        }
    }
}

#[test]
fn list_reads_keep_snapshots_and_conversion_order() {
    for s in [
        "let a=[{valueOf(){a[1]=0;return 41}},42];String.fromCodePoint.apply(null,a).charCodeAt(1)",
        "let a=[0,42];Object.defineProperty(a,0,{get(){a[1]=41;return 1}});Reflect.apply((x,y)=>x+y,null,a)",
        "let a=[1,,0];Object.setPrototypeOf(a,{1:41});Reflect.apply((x,y)=>x+y,null,a)",
        "let a=[21,21];function f(x,y){a[1]=0;return x+arguments[1]}f.apply(null,a)",
        "function f(a,b,c){return a+b+c}f.bind(null,10).apply(null,[20,12])",
        "let a=String.fromCharCode(55296);let s=(''+a)+'';s.charCodeAt(0)===55296?42:0",
        "let o={valueOf(){return 42}};Number(''+o)",
    ] {
        check(s)
    }
}

#[test]
fn append_respects_inherited_index_descriptors() {
    for s in [
        "let n=0;Object.defineProperty(Array.prototype,'0',{set(v){n=v}});let a=[];a[0]=42;n+a.length",
        "Object.defineProperty(Object.prototype,'1',{value:42,writable:false});let a=[0];a[1]=0;a.length===1?a[1]:0",
        "let a=[];Object.setPrototypeOf(a,{set 0(v){this.result=v}});a[0]=42;a.result",
        "let a=[];Object.preventExtensions(a);a[0]=3;a.length===0?42:0",
        "let a=[];Object.defineProperty(a,'length',{writable:false});a[0]=3;a.length===0?42:0",
        "let a=[];a.tag=1;a[0]=42;Object.keys(a).join(',')==='0,tag'?a[0]:0",
        "let a=[];a[0]={x:42};let b=a[0];a.length=0;b.x",
    ] {
        check(s)
    }
}

#[test]
fn property_stores_preserve_operands_across_callbacks() {
    for s in [
        "function f(){let a=[],i=0;a[i]=i;return a[0]+42}f()",
        "function f(){let a=[],b=a,i=0;a[(a=[],i)]=42;return b[i]}f()",
        "function f(){let a=[],i=0;a[i]=(i=42);return a[0]}f()",
        "function f(){let a=[],b=a,i=0;a[i]=(a=[],42);return b[i]}f()",
        "function f(){let x=41,a={set k(v){x++}};let n=a.k=x;return n+x-41}f()",
        "function f(){let a={},k={toString(){return 'v'}},v=21;a[k]=v;return a.v+(a[k]=v)}f()",
        "function f(){let a=new Proxy({},{set(t,k,v){t[k]=v;return true}}),i=0,v=42;a[i]=v;return a[i]}f()",
        "function f(){'use strict';let a=Object.freeze({}),i=0;try{a[i]=i}catch(e){return e instanceof TypeError?42:0}}f()",
        "function f(){let a=[],i=0;for(;i<6;i++)a[i]=i;return a[5]+37}f()",
    ] {
        check(s)
    }
}

#[test]
fn array_mutations_box_primitive_receivers_once() {
    for s in [
        "let n=0;let a={get length(){n++;return {valueOf(){n++;return 1}}},set length(v){n+=v}};Array.prototype.push.call(a,38);a[1]+n",
        "let a={0:42,length:{valueOf(){return {}},toString(){return '1'}}};Array.prototype.pop.call(a)",
        "let a={length:{valueOf(){throw 42}}};try{Array.prototype.push.call(a,0)}catch(e){0 in a?0:e}",
        "Array.prototype.push.call(false,1,2)+40",
        "Array.prototype.pop.call(3)===undefined?42:0",
        "try{Array.prototype.push.call('abc',4)}catch(e){e instanceof TypeError?42:0}",
        "try{Array.prototype.pop.call('abc')}catch(e){e instanceof TypeError?42:0}",
        "let box;Object.defineProperty(Boolean.prototype,'length',{get(){box=this;return 0},set(n){if(this===box)this.sum=this[0]+n}});Array.prototype.push.call(true,41);box.sum",
    ] {
        check(s)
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

#[test]
fn dense_argument_runs_stop_before_observable_reads() {
    for src in [
        "let a=[1,2,3,4,5,27];((...v)=>v.reduce((x,y)=>x+y)).apply(null,a)",
        "let a=[1,2,3,0],n=0;Object.defineProperty(a,2,{get(){n++;a[3]=42;return 0}});String.fromCodePoint.apply(null,a).charCodeAt(3)*n",
        "let a=[1,2,,4];Object.setPrototypeOf(a,{2:42});Reflect.apply((a,b,c)=>c,null,a)",
        "let a=[1,2,3,4];Object.defineProperty(a,2,{get(){throw 42}});try{Math.max.apply(null,a)}catch(e){e}",
        "let a=[1,2,3,42];function F(a,b,c,d){this.v=d}Reflect.construct(F,a).v",
        "let a=[1,2,3,42];let n=0;let p=new Proxy(a,{get(t,k){n++;return t[k]}});Math.max.apply(null,p)===42&&n===5?42:0",
    ] {
        check(src);
    }
}

#[test]
fn dense_snapshot_pauses_match_single_steps() {
    let p = compile_script("let a=[];for(let i=0;i<43;i++)a[i]=i;Reflect.apply(Math.max,null,a)")
        .unwrap();
    for slice in [2, 3, 5, 17, 64] {
        let mut reference = Task::start(&p, 1 << 18).unwrap();
        let mut batched = Task::start(&p, 1 << 18).unwrap();
        for turn in 0..4096 {
            let mut spent = 0;
            let mut finished = false;
            for _ in 0..slice {
                spent += 1;
                match reference.resume(&mut 1) {
                    Progress::Paused => {}
                    Progress::Done(Value::Number(42.)) => {
                        finished = true;
                        break;
                    }
                    other => panic!("{other:?}"),
                }
            }
            let mut budget = slice;
            let actual = batched.resume(&mut budget);
            assert_eq!(
                actual,
                if finished {
                    Progress::Done(Value::Number(42.))
                } else {
                    Progress::Paused
                }
            );
            assert_eq!(budget, slice - spent);
            assert_eq!(batched.position(), reference.position());
            assert_eq!(
                batched.heap_stats().live_bytes,
                reference.heap_stats().live_bytes
            );
            if finished {
                break;
            }
            if turn % 3 == 0 {
                batched.collect().unwrap();
                reference.collect().unwrap();
            }
            assert!(turn < 4095);
        }
    }
}

#[test]
fn numeric_list_borrow_preserves_snapshots_and_coercion_order() {
    for src in [
        "let a=[42,2,0];Object.defineProperty(a,2,{get(){a[0]=0;return 3}});Math.max.apply(null,a)",
        "let a=[42,2,0];Object.defineProperty(a,2,{get(){a.length=0;return 3}});Reflect.apply(String.fromCharCode,null,a).charCodeAt(0)",
        "let a=[1,2,{valueOf(){a[3]=1;return 0}},42];Math.max.apply(null,a)",
        "let a=[1,2,{valueOf(){a[3]=1;return 0}},42];String.fromCodePoint.apply(null,a).charCodeAt(3)",
        "let a=[-1,2,3];Object.defineProperty(a,2,{get(){throw 42}});try{String.fromCodePoint.apply(null,a)}catch(e){e}",
        "let a=[1,2,,3];Object.setPrototypeOf(a,{2:42});Math.max.apply(null,a)",
        "let a=[1,2,3];let f=new Proxy(Math.max,{apply(t,b,v){a[0]=0;return v[0]+41}});f.apply(null,a)",
        "let a=[1,2,3];function f(x){a[0]=0;return x+41}Reflect.apply(f,null,a)",
        "let a=[0,-0];Object.is(Math.min.apply(null,a),-0)?42:0",
        "let a=[3,4];Math.hypot.apply(null,a)+37",
        "let a=[0x1f600,42];String.fromCodePoint.apply(null,a).charCodeAt(2)",
    ] {
        check(src);
    }
}

#[test]
fn numeric_reductions_keep_order_after_batch_boundaries() {
    for src in [
        "Math.max.apply(null,[1,3,20,42,9])",
        "Math.min.apply(null,[90,53,80,42,99])",
        "Object.is(Math.min.apply(null,[1,0,-0,0,2]),-0)?42:0",
        "Object.is(Math.max.apply(null,[-1,-0,0,-0]),0)?42:0",
        "let n=0;Math.max.apply(null,[1,2,NaN,{valueOf(){n++;return 0}},4]);n*42",
        "let n=0;try{Math.min.apply(null,[1,NaN,3,{valueOf(){throw 42}},5])}catch(e){n=e}n",
        "Math.hypot.apply(null,[0,0,3,4,0])+37",
        "Math.max.apply(null,Array(42).fill(42))",
    ] {
        check(src);
    }
}

#[test]
fn restricted_function_properties_and_strict_arguments_share_the_thrower() {
    for source in [
        "let d=Object.getOwnPropertyDescriptor(Function.prototype,'caller');d.get===d.set&&d.configurable&&!d.enumerable&&42",
        "let d=Object.getOwnPropertyDescriptor(Function.prototype,'caller');let f=function(){'use strict';return arguments};let a=Object.getOwnPropertyDescriptor(f(),'callee');a.get===d.get&&a.set===d.set&&42",
        "let f=function(){'use strict'};let ok=false;try{f.caller}catch(e){ok=e instanceof TypeError}ok&&42",
        "let f=function(){};let ok=false;try{f.caller}catch(e){ok=e instanceof TypeError}ok&&42",
        "let f=function(){'use strict';return arguments};let a=f();let ok=false;try{a.callee=1}catch(e){ok=e instanceof TypeError}ok&&42",
        "for(let k of ['caller','arguments']){let d=Object.getOwnPropertyDescriptor(Function.prototype,k);if(!d.configurable||d.enumerable||d.get!==d.set||Object.isExtensible(d.get))throw 1;for(let f of [function(){'use strict'},()=>1,(function(){}).bind(null),class X{},function*(){},async function(){}]){try{f[k];throw 1}catch(e){if(!(e instanceof TypeError))throw e}try{f[k]=1;throw 1}catch(e){if(!(e instanceof TypeError))throw e}}}42",
        "function f(){'use strict';let d=Object.getOwnPropertyDescriptor(arguments,'callee');if(d.configurable||d.enumerable||d.get!==d.set||d.get!==Object.getOwnPropertyDescriptor(Function.prototype,'caller').get)throw 1}f();42",
        "function f(){'use strict';if(Object.hasOwn(arguments,'caller'))throw 1;try{arguments.callee;throw 1}catch(e){if(!(e instanceof TypeError))throw e}}f();42",
    ] {
        check(source);
    }
}

#[test]
fn strict_shorthand_preserves_reference_identity_in_literals_and_targets() {
    check(
        "(function(){'use strict';let a={eval,arguments};return a.eval===eval&&a.arguments===arguments&&a.arguments[0]})(42)",
    );
    check(
        "(function(){'use strict';[{eval}.x]=[];[...{arguments}.x]=[];({a:{arguments}.x}={});({...{eval}.x}={});return 42})()",
    );
}

#[test]
fn binding_callable_proxies_observes_prototype_then_own_length_then_name() {
    for source in [
        "let log='',proto={},p=new Proxy(function(){},{getPrototypeOf(){log+='p';return proto},getOwnPropertyDescriptor(t,k){log+='d';return {value:3,configurable:true}},get(t,k){log+=k==='length'?'l':'n';return k==='length'?3:'test'}});let b=Function.prototype.bind.call(p,null,1);log==='pdln'&&b.length===2&&b.name==='bound test'&&Object.getPrototypeOf(b)===proto&&42",
        "let log='',p=new Proxy(function(){},{getPrototypeOf(){log+='p';return null},getOwnPropertyDescriptor(){log+='d'},get(t,k){log+=k;return 'ok'}});let b=Function.prototype.bind.call(p);log==='pdname'&&b.length===0&&b.name==='bound ok'&&Object.getPrototypeOf(b)===null&&42",
        "let p=new Proxy(function(){},{getPrototypeOf(){throw 42},getOwnPropertyDescriptor(){throw 1}});try{Function.prototype.bind.call(p);throw 1}catch(e){e}",
        "let p=new Proxy(function(){},{getOwnPropertyDescriptor(){throw 42},get(){throw 1}});try{Function.prototype.bind.call(p);throw 1}catch(e){e}",
    ] {
        check(source);
    }
}

#[test]
fn nested_snapshot_inputs_survive_callbacks_tail_replacement_and_unwind() {
    for src in [
        "function outer(){let n=[{x:2}].map(function(){return arguments[0].x})[0];return arguments[1].x+n}outer.call(null,0,{x:40})",
        "function fail(){throw arguments[1]}function outer(){try{fail.call(null,1,{x:2})}catch(e){return arguments[0].x+e.x}}outer.call(null,{x:40})",
        "'use strict';function last(){return arguments[0].x}function middle(){return last.call(null,arguments[2])}function first(){return middle(1,2,arguments[0])}first.call(null,{x:42})",
        "'use strict';function g(){return arguments[1].x}function f(){return g(...[0,arguments[0]])}f.call(null,{x:42})",
        "function pick(){return arguments[0].x+arguments[1]}function outer(){return [3].reduce(function(){return pick.call(null,arguments[0],arguments[1])},{x:39})}outer()",
    ] {
        check(src);
    }
}

#[test]
fn shifted_snapshot_preserves_arguments_and_rest() {
    check(
        "let a=[9];function f(){return arguments[0]===0&&arguments[1]===a&&arguments.length===2?42:0}a.map(Function.prototype.call,f)[0]",
    );
    check(
        "let a=[9];function f(i,...r){return i===0&&r[0]===a&&r.length===1?42:0}a.map(Function.prototype.call,f)[0]",
    );
    check(
        "function f(){return arguments.length===2&&arguments[0]===20&&arguments[1]===22?42:0}Function.prototype.call.bind(f,9,20)(22)",
    );
}

#[test]
fn callback_snapshots_end_after_the_last_reader() {
    check("let a=[41];let b=a.map(Function.prototype.call,Number);a[0]+b[0]+1");
    check("let o={valueOf(){return [42].map(Number)[0]}};[o].map(Number)[0]");
    check(
        "let a=[42];let v=a.map(Function.prototype.call,function(){return arguments})[0];v[1][v[0]]",
    );
    check(
        "let a=[42];try{[Symbol()].map(Number)}catch(e){if(!(e instanceof TypeError))throw e}a.map(Number)[0]",
    );
}

#[test]
fn completed_native_visits_do_not_retain_input_buffers() {
    let p = compile_script("new Array(256).fill(1).forEach(Boolean);42").unwrap();
    let mut task = Task::start(&p, 1 << 18).unwrap();
    let mut fuel = 100_000;
    assert_eq!(task.resume(&mut fuel), Progress::Done(Value::Number(42.)));
    let end = task.heap_stats();
    let retained = task.collect().unwrap();
    assert!(end.live_entries - retained.live_entries < 16);
}

#[test]
fn callback_frames_preserve_receivers_and_argument_widths() {
    check(
        "let a=[40];a.map(function(x,i,src,extra){return this.n+x+(i===0&&a===src&&extra===undefined&&arguments.length===3?1:0)},{n:1})[0]",
    );
    check("let a=[42];a.map(function(){return arguments[2][arguments[1]]})[0]");
    check(
        "let a=[40];a.reduce(function(sum,v,i,src,extra){return extra===undefined&&src===a&&arguments.length===4?sum+v+i:0},2)",
    );
    check("let a=[41];a.map(function(x){return [1].map(function(y){return x+y})[0]})[0]");
    check("let a=[42];a.map(function(x,i,src){return src[i]===x?x:0},null)[0]");
}

#[test]
fn temporary_name_storage_survives_reentry_and_throw() {
    check(
        "let n=0,o={get first(){n++;return this.second},second:41};let k={toString(){return 'first'}};o[k]+n",
    );
    check("let o={get x(){throw 1},y:41};let n=0;try{o['x']}catch(e){n=e}o['y']+n");
    check(
        "let a='a'.repeat(80),b='b'.repeat(80),o={[a]:40,[b]:2};let x=o[a];delete o[a];!(a in o)&&b in o?x+o[b]:0",
    );
    check("let k='k'.repeat(80),obj={[k]:42};let p=new Proxy(obj,{get(t,n){return t[n]}});p[k]");
}

#[test]
fn string_wrapper_survives_alias_changes_and_collection() {
    for src in [
        r"let s='a'+'\uD800';let w=Object(s);s+='b';let d=Object.getOwnPropertyDescriptor(w,'1');!d.writable&&!d.configurable&&d.enumerable&&d.value.charCodeAt(0)===55296&&w.length===2&&42",
        "let s='ab'+'cd';let a=Object(s),b=Object(s);s='';a!==b&&a.valueOf()===b.valueOf()&&b[3]==='d'&&42",
        "let s='abcd'.slice(1,1);let w=Object(s);w.length===0&&!(0 in w)&&42",
    ] {
        check(src);
    }
}

#[test]
fn wrapper_backing_charge_tracks_retained_copies() {
    fn used(name: &str) -> usize {
        // Keep both inputs live in both trials so only the wrapper changes.
        let src = format!(
            "let x='{}'+'b',y='{}'+'b';let w=Object({name});w.length===({name}).length&&x.length+y.length===1538&&42",
            "a".repeat(512),
            "a".repeat(1024)
        );
        let program = compile_script(&src).unwrap();
        let mut task = Task::start(&program, 1 << 18).unwrap();
        task.set_collection_interval(None);
        assert_eq!(
            task.resume(&mut 100_000),
            Progress::Done(Value::Number(42.))
        );
        task.dynamic_text_bytes()
    }
    let copies = usize::from(cfg!(feature = "disable-wrapper-sharing"));
    assert_eq!(used("y") - used("x"), copies * 512 * size_of::<u16>());
}

#[test]
fn wrapper_exhaustion_is_terminal_and_does_not_double_charge() {
    let src = format!(
        "let s='{}'+'b';let w=Object(s);w.length===s.length&&42",
        "a".repeat(65536)
    );
    let program = compile_script(&src).unwrap();
    let mut full = Task::start(&program, 1 << 18).unwrap();
    assert_eq!(
        full.resume(&mut 100_000),
        Progress::Done(Value::Number(42.))
    );
    let peak = full.heap_stats().peak_bytes;
    let mut small = Task::with_limits(&program, 1 << 18, peak - 65536).unwrap();
    let mut fuel = 100_000;
    let failure = Progress::Failed(ruvex_heap::StorageError::Limit);
    assert_eq!(small.resume(&mut fuel), failure);
    let checkpoint = (fuel, small.dynamic_text_bytes());
    assert_eq!(small.resume(&mut fuel), failure);
    assert_eq!((fuel, small.dynamic_text_bytes()), checkpoint);
}

#[test]
fn inherited_global_bindings_survive_collection_and_shadowing() {
    for src in [
        "var shared=42;let o=Object.create(globalThis);o.shared",
        "var shared=42;let o=Object.create(globalThis);o.shared=7;delete o.shared;o.shared",
        "let o=Object.create(globalThis);o.Object===Object&&('Number' in o)&&42",
    ] {
        check(src);
    }
}
