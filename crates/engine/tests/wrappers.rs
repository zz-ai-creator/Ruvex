#[path = "support/stepped.rs"]
mod stepped;
use stepped::check;

#[test]
fn decimal_rounding_and_notation() {
    for src in [
        "(1.25).toFixed(1)==='1.3'&&(-1.25).toFixed(1)==='-1.3'&&42",
        "(2.55).toFixed(1)==='2.5'&&(-0.0001).toFixed(2)==='-0.00'&&42",
        "(0.5).toFixed(0)==='1'&&(-0).toFixed(2)==='0.00'&&42",
        "(99.5).toPrecision(2)==='1.0e+2'&&(0.000001).toPrecision(2)==='0.0000010'&&42",
        "(1e-7).toPrecision(3)==='1.00e-7'&&Number.MIN_VALUE.toExponential(2)==='4.94e-324'&&42",
        "(1000).toExponential()==='1e+3'&&(0.0123).toExponential()==='1.23e-2'&&42",
        "(1e21).toFixed(2)==='1e+21'&&(1).toFixed(100).length===102&&42",
        "let n=0;new Number(1.25).toPrecision({valueOf(){n++;return 2}})==='1.3'&&n===1&&42",
        "try{(1).toPrecision(0)}catch(e){e instanceof RangeError&&42}",
    ] {
        check(src)
    }
}

#[test]
fn values_and_brands() {
    for src in [
        "Number()===0&&Number.isNaN(Number(undefined))&&Number(42n)",
        "Number(-9007199254740995n)===-9007199254740996&&Number(9007199254740993n)===9007199254740992&&42",
        "try{+42n}catch(e){e instanceof TypeError&&42}",
        "Boolean(new Boolean(false))&&!new Boolean().valueOf()&&42",
        "new Number(42) instanceof Number&&Object(42)==42&&42",
        "let x=Object(-0);Object.is(x.valueOf(),-0)&&x!==Object(x.valueOf())&&Object(x)===x&&42",
        "Number.prototype.valueOf()===0&&Boolean.prototype.valueOf()===false&&42",
        "let x=Object(42);Object.setPrototypeOf(x,null);Object.prototype.toString.call(x)==='[object Number]'&&Number.prototype.valueOf.call(x)",
        "try{Boolean.prototype.toString.call(Object.create(Boolean.prototype))}catch(e){e instanceof TypeError&&42}",
        "let f=Number.prototype.valueOf;try{f.call(Object(true))}catch(e){e instanceof TypeError&&42}",
        "Object.getPrototypeOf(false)===Boolean.prototype&&Object.getPrototypeOf(2)===Number.prototype&&42",
        "let x=Object(42);let N=Number;Number=1;Object(42) instanceof N&&x.constructor===N&&x.valueOf()",
        "let f=Number.bind(undefined,42);let n=new f();n instanceof f&&n instanceof Number&&n.valueOf()",
        "Number.isFinite(1)&&!Number.isFinite('2')&&Number.isInteger(-0)&&!Number.isInteger(1.25)&&!Number.isNaN(Object(NaN))&&42",
        "Number.isSafeInteger(Number.MAX_SAFE_INTEGER)&&!Number.isSafeInteger(Number.MIN_SAFE_INTEGER-1)&&!Number.isInteger(Infinity)&&42",
        "let d=Object.getOwnPropertyDescriptor(Number,'EPSILON');!d.writable&&!d.configurable&&!d.enumerable&&d.value>0&&42",
    ] {
        check(src);
    }
}

#[test]
fn conversion_can_suspend() {
    for src in [
        "let k=0;let n=new Number({get valueOf(){k++;return function(){k++;return 40n}}});n.valueOf()+k",
        "let k=0;let n=new Number({valueOf(){k++;return {}},toString(){k++;return '40'}});n+k",
        "let k=0;let f=Number.bind(null,{valueOf(){k++;return 41}});let n=new f();n.valueOf()+k",
        "let k=0;try{new Number({valueOf(){k++;throw 41}})}catch(e){k+e}",
        "let k=0;let b=new Boolean({valueOf(){k++;return 0}});b.valueOf()&&k+42",
        "let n=Object(1);n.valueOf=()=>42;JSON.stringify(n)==='42'&&42",
        "let b=Object(false);b.valueOf=()=>true;JSON.stringify(b)==='false'&&42",
        "let k=0;let a=(41).toString({valueOf(){k++;return 10}});k+(+a)",
        "try{(1).toString(NaN)}catch(e){e instanceof RangeError&&42}",
        "(-42).toString(16)==='-2a'&&(42).toString(2)==='101010'&&(42).toString(36)==='16'&&42",
        "(0.125).toString(2)==='0.001'&&Number.MIN_VALUE.toString(2).length===1076&&Number.MAX_VALUE.toString(2).length===1024&&42",
    ] {
        check(src);
    }
}

#[test]
fn primitive_receivers() {
    for src in [
        "function a(){return this===this&&this instanceof Number&&this.valueOf()}a.call(42)",
        "function a(){'use strict';return typeof this==='number'&&this}a.call(42)",
        "Object.defineProperty(Number.prototype,'a',{get:function(){'use strict';return this===42&&42}});(42).a",
        "let k=0;Object.defineProperty(Boolean.prototype,'a',{set:function(v){'use strict';if(this===false)k=v}});false.a=42;k",
        "Object.defineProperty(Number.prototype,'a',{get:function(){return this instanceof Number&&this.valueOf()}});(42).a",
        "Number.prototype.a=40;(42).a=1;(1).a+2",
        "'use strict';try{true.x=1}catch(e){e instanceof TypeError&&42}",
        "let get=Object.getOwnPropertyDescriptor(Object.prototype,'__proto__').get;get.call(1)===Number.prototype&&42",
    ] {
        check(src);
    }
}
