#[path = "support/stepped.rs"]
mod stepped;
use stepped::check;

#[test]
fn ordinary_bindings_attributes_and_replacement() {
    for s in [
        "typeof Math==='object'&&Object.getPrototypeOf(Math)===Object.prototype&&Object.keys(Math).length===0&&42",
        "let d=Object.getOwnPropertyDescriptor(Math,'PI');!d.writable&&!d.enumerable&&!d.configurable&&d.value===3.141592653589793&&42",
        "let d=Object.getOwnPropertyDescriptor(Math,'max');d.writable&&d.configurable&&!d.enumerable&&d.value===Math.max&&d.value.name==='max'&&d.value.length===2&&42",
        "let old=Math; Math=0; old.max(42,41)===42&&Math===0&&Object.prototype.toString.call(old)==='[object Math]'&&42",
        "let o=Object.create(Math);Object.prototype.toString.call(o)==='[object Math]'&&o.min(42,99)",
        "Object.prototype.toString.call(JSON)==='[object JSON]'&&42",
        "let f=Math.max;delete Math.max;Math.max===undefined&&f(41,42)",
        "Object.defineProperty(Math,'min',{get(){return ()=>42}});Math.min()",
        "let Math={a:42};Math.a",
        "function f(Math){return Math};f(42)",
        "try{new Math.max(1)}catch(e){e instanceof TypeError&&42}",
        "try{new Math()}catch(e){e instanceof TypeError&&42}",
        "'use strict';try{Math.PI=4}catch(e){e instanceof TypeError&&42}",
        "let f=Math.max.bind(0,-1,42);f.apply(false,[2,3])",
        "let f=Math.min; f.call(undefined,50,42,43)",
    ] {
        check(s)
    }
}

#[test]
fn conversions_in_order_even_after_nan_or_infinity() {
    for s in [
        "Math.min()===Infinity&&Math.max()===-Infinity&&1/Math.hypot()===Infinity&&42",
        "1/Math.min(0,-0)===-Infinity&&1/Math.max(0,-0)===Infinity&&1/Math.max(-0)===-Infinity&&42",
        "Object.is(Math.min(-0,0),-0)&&Object.is(Math.max(-0,0),0)&&42",
        "isNaN(Math.max(1,undefined,2))&&isNaN(Math.min('x',2))&&42",
        "let n=0;let a={get valueOf(){n++;return function(){n++;return {}}},toString(){n++;return '39'}};Math.max(false,a,2)+n",
        "let n=0;let a={valueOf(){n++;return 0}};isNaN(Math.max(NaN,a,a))&&n===2&&42",
        "let i=0;let a={valueOf(){i=i*10+1;return 1}},b={valueOf(){i=i*10+2;return 2}};Math.min(b,a,b,a);i===2121&&42",
        "let k=42;try{Math.min(NaN,{valueOf(){throw k}},{valueOf(){k=0}})}catch(e){e===k&&k}",
        "let k=42;try{Math.hypot(Infinity,{get valueOf(){throw k}})}catch(e){e===k&&k}",
        "try{Math.max(NaN,1n)}catch(e){e instanceof TypeError&&42}",
        "try{Math.min({valueOf(){return 4n}})}catch(e){e instanceof TypeError&&42}",
        "Math.max(...[false,[41],{valueOf(){return Math.max(41,42)}}])",
        "let a={get valueOf(){delete this.valueOf;return function(){return 42}}};Math.min(a,43)",
        "let x={};Object.defineProperty(x,'v',{get:Math.min});x.v===Infinity&&42",
        "isFinite(null)&&isFinite('1')&&!Number.isFinite('1')&&isNaN({})&&!Number.isNaN({})&&42",
        "try{isNaN(2n)}catch(e){e instanceof TypeError&&42}",
    ] {
        check(s)
    }
}

#[test]
fn arithmetic_at_boundaries() {
    for s in [
        "Math.abs(-42)",
        "Math.sign(-Infinity)===-1&&Object.is(Math.sign(-0),-0)&&42",
        "Object.is(Math.round(-0.5),-0)&&Math.round(0.49999999999999994)===0&&Math.round(-1.5)===-1&&42",
        "Math.ceil(-1.5)===-1&&Object.is(Math.ceil(-0.2),-0)&&Math.floor(-0.1)===-1&&Math.trunc('42.9')",
        "Math.fround(16777217)===16777216&&Math.f16round(65520)===Infinity&&Math.f16round(1.0004882812500002)===1.0009765625&&42",
        "Math.clz32(-1)===0&&Math.clz32(0)===32&&Math.clz32(0x100000002)===30&&42",
        "Math.imul(0xffffffff,-42)",
        "Math.imul(0x7fffffff,2)===-2&&Math.imul(2)===0&&42",
        "let i=0;Math.imul({valueOf(){return ++i}},{valueOf(){return ++i}})===2&&i===2&&42",
        "let i=0;Math.abs(-42,{valueOf(){i++;return 0}})-i",
        "Math.sqrt(1764)",
        "Object.is(Math.sqrt(-0),-0)&&isNaN(Math.sqrt(-1))&&42",
        "Math.hypot(3,4)===5&&Math.hypot(Infinity,NaN)===Infinity&&Math.hypot(NaN,-Infinity)===Infinity&&42",
        "Math.hypot(1e308,1e308)<Infinity&&Math.hypot(1e-300,1e-300)>1e-300&&42",
        "Math.hypot({valueOf(){return 30}},0,40)===50&&Math.hypot(-42)",
    ] {
        check(s)
    }
}

#[test]
fn logarithms_powers_and_angles() {
    for s in [
        "let a=0;Math.pow({valueOf(){a=a*10+2;return 3}},{valueOf(){a=a*10+3;return 2}})===9&&a===23&&42",
        "try{Math.pow(NaN,{valueOf(){throw 42}})}catch(e){e}",
        "Math.pow(-0,-3)===-Infinity&&Math.pow(NaN,0)===1&&isNaN(Math.pow(-1,Infinity))&&42",
        "Math.log2(8)===3&&Math.log10(1000)===3&&Math.log(1)===0&&Math.log1p(-1)===-Infinity&&42",
        "Math.exp(1)===Math.E&&Object.is(Math.expm1(-0),-0)&&Math.cbrt(-74088)===-42&&42",
        "Object.is(Math.atan2(-0,Infinity),-0)&&Math.atan2(-0,-0)===-Math.PI&&Math.atan2(Infinity,-Infinity)===3*Math.PI/4&&42",
        "Math.acos(-1)===Math.PI&&Math.asin(1)===Math.PI/2&&Math.atan(-Infinity)===-Math.PI/2&&42",
        "Math.atan2({valueOf(){return 1}},{valueOf(){return 1}})===Math.PI/4&&42",
        "Math.sin(Math.PI/2)===1&&Math.cos(Math.PI)===-1&&Object.is(Math.tan(-0),-0)&&42",
        "Math.asinh(-Infinity)===-Infinity&&Math.sinh(-Infinity)===-Infinity&&Math.cosh(Infinity)===Infinity&&Math.tanh(-Infinity)===-1&&42",
        "Math.atanh(-1)===-Infinity&&Object.is(Math.acosh(1),0)&&isNaN(Math.acosh(0))&&42",
        "let o={get valueOf(){return function(){return Math.max(40,42)}}};Math.log2(Math.pow(2,o))",
    ] {
        check(s)
    }
}

#[test]
fn exact_sums_check_every_value_and_live_array_length() {
    for s in [
        "Object.is(Math.sumPrecise([]),-0)&&Object.is(Math.sumPrecise([-0,-0]),-0)&&Object.is(Math.sumPrecise([0,-0]),0)&&42",
        "Object.is(Math.sumPrecise(''),-0)&&Object.is(Math.sumPrecise(Object('')),-0)&&42",
        "Math.sumPrecise([1e300,42,-1e300])",
        "Math.sumPrecise([Number.MAX_VALUE,Number.MAX_VALUE,-Number.MAX_VALUE])===Number.MAX_VALUE&&42",
        "Math.sumPrecise([1,Number.MIN_VALUE,-1])===Number.MIN_VALUE&&42",
        "Math.sumPrecise([-Infinity,0])===-Infinity&&isNaN(Math.sumPrecise([Infinity,-Infinity]))&&42",
        "let a=[0];Object.defineProperty(a,0,{get(){a.push(2);return 40}});Math.sumPrecise(a)",
        "let a=[0,3];Object.defineProperty(a,0,{get(){a.length=1;return 42}});Math.sumPrecise(a)",
        "function f(){return Math.sumPrecise(arguments)}f(1,41)",
        "let n=0;let a=Object.create(Array.prototype);Object.defineProperty(a,'length',{get(){n++;return {valueOf(){return 1}}}});a[0]=40;Math.sumPrecise(a)+n",
        "let n=0;try{Math.sumPrecise([NaN,{valueOf(){n++;return 1}}])}catch(e){n===0&&e instanceof TypeError&&42}",
        "let a=[NaN,0];Object.defineProperty(a,1,{get(){throw 42}});try{Math.sumPrecise(a)}catch(e){e}",
        "try{Math.sumPrecise([,1])}catch(e){e instanceof TypeError&&42}",
        "try{Math.sumPrecise([Infinity,1n])}catch(e){e instanceof TypeError&&42}",
        "try{Math.sumPrecise({0:1,length:1})}catch(e){e instanceof TypeError&&42}",
        "let a=[0,2];Object.defineProperty(a,0,{get(){return Math.sumPrecise([37,3])}});Math.sumPrecise(a)",
    ] {
        check(s)
    }
}

#[test]
fn distinct_random_streams_and_preserved_aliases() {
    use ruvex_engine::{Progress, Task, Value, compile_script};
    check("let f=Math.random; Math=0; let a=f(),b=f();a>=0&&a<1&&b>=0&&b<1&&a!==b&&42");
    let p = compile_script("Math.random()").unwrap();
    let run = || {
        let mut t = Task::start(&p, 1 << 18).unwrap();
        let Progress::Done(Value::Number(x)) = t.resume(&mut 1000) else {
            panic!()
        };
        x
    };
    assert_ne!(run(), run());
}

#[test]
fn numeric_calls_follow_identity_and_preserve_observable_conversions() {
    for source in [
        "let f=Math.abs;Math.abs=x=>x+1;f(-40)+Math.abs(1)",
        "let f=new Proxy(Math.abs,{apply(){return 42}});f(-1)",
        "let f=Math.abs,n=0;f({valueOf(){n++;return -41}})+n",
        "let f=Math.abs;try{new f(1)}catch(e){e instanceof TypeError&&42}",
        "let f=Math.floor;Object.is(f(-0),-0)&&isNaN(f(NaN))&&f(42.8)",
        "let f=Math.sqrt;f.call(null,1764)",
    ] {
        check(source);
    }
}
