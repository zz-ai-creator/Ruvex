#[path = "support/stepped.rs"]
mod stepped;
use stepped::check;

#[test]
fn bound_arguments_and_receivers() {
    for src in [
        "function f(a,b,c){return this.x+a*10+b+c}f.bind({x:6},3).bind({x:90},5).call({},1)",
        "function f(a,b,...rest){return this.x+a+b+rest[0]+arguments.length}f.bind({x:33},1).apply(null,[2,3])",
        "function f(a,b){arguments[0]=40;return a+b}f.bind(null,2)(...[2])",
        "function f(){'use strict';return this}f.bind(42).bind(10)()",
        "function f(){return (()=>this.x).bind({x:1})()}f.call({x:42})",
        "function f(){return arguments[0].v+arguments.length}let b=f.bind(null,{v:41});b()",
        "function f(a,b){return a+b}let g=Function.prototype.bind.call(f,null,20);Function.prototype.apply.call(g,null,[22])",
        "Object.hasOwn.bind(null,{x:1})('x')?42:0",
        "try{Function.prototype.bind.call(4,null)}catch(e){e instanceof TypeError?42:0}",
    ] {
        check(src)
    }
}
#[test]
fn bound_metadata_order_and_identity() {
    for src in [
        "function f(a,b){}let g=f.bind(null,0);let h=g.bind();g!==h&&h.name==='bound bound f'&&h.length===1&&!Object.hasOwn(g,'prototype')?42:0",
        "let f=()=>0;let g=f.bind();let d=Object.getOwnPropertyDescriptor(g,'length');!d.enumerable&&!d.writable&&d.configurable&&delete g.name?42:0",
        "let f=()=>0;Object.defineProperty(f,'length',{value:43.9});f.bind(null,1).length",
        "let f=()=>0;Object.defineProperty(f,'length',{value:Infinity});f.bind(null,1).length===Infinity?42:0",
        "let f=()=>0;Object.defineProperty(f,'length',{value:'50'});Object.defineProperty(f,'name',{value:1});let g=f.bind(1);g.name==='bound '&&g.length===0?42:0",
        "let f=()=>0;Object.defineProperty(f,'name',{value:'\\uD800'});f.bind().name==='bound \\uD800'?42:0",
        "function f(){}let log=0;Object.defineProperty(f,'length',{get(){delete f.length;log++;return 3}});Object.defineProperty(f,'name',{get(){log*=40;return 'x'}});let g=f.bind(0,0);g.name==='bound x'?g.length+log:0",
        "function f(){}Object.defineProperty(f,'length',{get(){throw 42}});Object.defineProperty(f,'name',{get(){throw 0}});try{f.bind()}catch(e){e}",
        "function f(){}delete f.length;delete f.name;let proto={get length(){throw 0},name:'parent'};Object.setPrototypeOf(f,proto);let g=Function.prototype.bind.call(f);g.length===0&&g.name==='bound parent'&&Object.getPrototypeOf(g)===proto?42:0",
        "function f(){}Object.defineProperty(f,'length',{get(){Object.setPrototypeOf(f,null);return 42}});let b=f.bind();Object.getPrototypeOf(b)===Function.prototype?b.length:0",
    ] {
        check(src)
    }
}
#[test]
fn construction_and_instance_tests() {
    for src in [
        "function C(x,y){this.v=x+y}let ignored={v:0};let B=C.bind(ignored,40).bind(null,2);let a=new B();a instanceof C&&a instanceof B?a.v+ignored.v:0",
        "function C(x,y){this.v=x+y}let B=C.bind(null,2);B.prototype={};C.prototype={};let a=new B(...[40]);Object.getPrototypeOf(a)===C.prototype&&a instanceof B?a.v:0",
        "function C(v){return {v:v}}let B=C.bind(null,42);new B().v",
        "let B=Array.bind(null,20);let a=new B(22);a instanceof B?a[0]+a[1]:0",
        "let B=(()=>1).bind();try{new B()}catch(e){e instanceof TypeError?42:0}",
        "let B=(()=>1).bind();try{({}) instanceof B}catch(e){e instanceof TypeError?42:0}",
        "function C(){}let B=C.bind();C.prototype=null;try{({}) instanceof B}catch(e){e instanceof TypeError?42:0}",
    ] {
        check(src)
    }
}
#[test]
fn interrupted_calls_keep_their_own_state() {
    for src in [
        "let a={};function get(x){return this.v+x}Object.defineProperty(a,'x',{get:get.bind({v:39},3)});a.x",
        "let a={},b={};function put(x,y){this.v=x+y}Object.defineProperty(a,'x',{set:put.bind(b,3)});a.x=39;b.v",
        "let o={valueOf:(x=>x).bind(null,40)};o+2",
        "let a={length:2,0:2};Object.defineProperty(a,'1',{get:(x=>x).bind(null,40)});function f(x,y){return x+y}f.apply(null,a)",
        "let a={};function f(x){return this.v+x}Object.defineProperty(a,'x',{get:f.apply.bind(f,{v:40},[2])});a.x",
        "let a={},b={length:1};Object.defineProperty(b,'0',{get:(x=>x).bind(null,42)});function f(x){return x}Object.defineProperty(a,'x',{get:f.apply.bind(f,null,b)});a.x",
        "let a={};function fail(x){throw x}Object.defineProperty(a,'x',{get:fail.bind(null,41)});try{a.x}catch(e){(x=>x+1).bind(null,e)()}",
        "function f(){}Object.defineProperty(f,'length',{get:(x=>x).bind(null,42)});f.bind().length",
    ] {
        check(src)
    }
}

#[test]
fn non_extensible_targets_and_fresh_bound_properties() {
    for src in [
        "function f(a){return a}Object.freeze(f);let b=f.bind(null,42);Object.isExtensible(b)&&b()",
        "function f(){return 42}let b=Object.seal(f.bind());Object.isSealed(b)&&Object.isFrozen(b)&&b()",
        "function f(){return this.x}let o={x:0};let b=Object.freeze(f.bind(o));o.x=42;Object.isFrozen(b)&&b()",
        "function f(){}let b=f.bind();Object.preventExtensions(b);!Object.isExtensible(b)&&!Object.isSealed(b)&&delete b.length&&42",
        "function f(){}Object.defineProperty(f,'name',{get(){throw 42}});try{f.bind()}catch(e){e}",
    ] {
        check(src)
    }
}

#[test]
fn interleaved_callbacks_restore_the_correct_native_frame() {
    for src in [
        "let a={},b={length:1},c={};function f(x){return x+1}Object.defineProperty(c,'v',{get:f.bind(null,39)});Object.defineProperty(b,'0',{get:(()=>c.v+1).bind(null)});Object.defineProperty(a,'v',{get:f.apply.bind(f,null,b)});a.v",
        "let a={},b={length:1};function f(x){return x}Object.defineProperty(b,'0',{get:(()=>{throw 40}).bind(null)});Object.defineProperty(a,'x',{get:f.apply.bind(f,null,b)});try{a.x}catch(e){f.bind(null,e+2)()}",
        "let a={},b={length:1};function f(x){return x}Object.defineProperty(b,'0',{get:(()=>{try{throw 41}catch(e){return e+1}}).bind(null)});Object.defineProperty(a,'x',{get:f.apply.bind(f,null,b)});a.x",
        "let d={};Object.defineProperty(d,'value',{get:(x=>x).bind(null,42)});let obj={};Object.defineProperties(obj,{a:d});obj.a",
        "let a={},b={};function f(x){return x}Object.defineProperty(b,'length',{get:(()=>0).bind(null)});Object.defineProperty(a,'x',{get:f.apply.bind(f,null,b)});a.x===undefined?42:0",
    ] {
        check(src)
    }
}

#[test]
fn deeply_bound_targets_do_not_consume_guest_frames() {
    use ruvex_engine::{Progress, Task, Value, compile_script};
    let program=compile_script("function C(x){this.x=x}let b=C;for(let i=0;i<1100;i++)b=b.bind(null);let a=new b(42);a instanceof b&&a.x").unwrap();
    let mut task = Task::with_limits(&program, 4096, 16 << 20).unwrap();
    for _ in 0..2048 {
        let mut fuel = 61;
        assert!(task.call_depth() <= 1);
        match task.resume(&mut fuel) {
            Progress::Paused => {}
            Progress::Done(Value::Number(42.)) => return,
            other => panic!("{other:?}"),
        }
    }
    panic!("wrapper chain exceeded its work budget")
}

#[test]
fn merged_arguments_survive_suspension() {
    for src in [
        "function f(a,b,c){return a.x+b.y+arguments[2].z}f.bind(null,{x:10}).bind(null,{y:12})({z:20})",
        "Math.max.bind(null,1,42)(2,3)",
        "let x=0;function n(v){return {valueOf(){x=x*10+v;return v}}}Math.max.bind(null,0,n(4))(n(2));x",
        "let n={valueOf(){return 50}};String.fromCharCode.bind(null,52)(n)-0",
        "String.fromCharCode.bind(null,52)(50)-0",
        "function f(){return arguments.length+arguments[259]}f.bind(null,1)(...Array(259).fill(-218))",
    ] {
        check(src);
    }
}
