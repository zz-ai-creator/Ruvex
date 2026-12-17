#[path = "support/stepped.rs"]
mod stepped;
use stepped::check;

#[test]
fn conversion_and_guest_exceptions() {
    for s in [
        "BigInt(42)===42n&&BigInt(true)===1n&&BigInt(false)===0n&&42",
        "BigInt(0n)===0n&&BigInt(-0)===0n&&BigInt(-42n)===-42n&&42",
        "BigInt(1e100)===10000000000000000159028911097599180468360808563945281389781327557747838772170381060813469985856815104n&&42",
        r#"BigInt('\uFEFF +42\u2028')===42n&&BigInt('')===0n&&BigInt('  ')===0n&&42"#,
        "BigInt('0x2A')===BigInt('0B101010')&&BigInt('0o52')===42n&&42",
        "let n=0;let a={get valueOf(){n++;return function(){n++;return {}}},toString(){n++;return '39'}};Number(BigInt(a))+n",
        "try{BigInt('-0x2a')}catch(e){e instanceof SyntaxError&&42}",
        "try{BigInt('1_2')}catch(e){e instanceof SyntaxError&&42}",
        "try{BigInt('1.2')}catch(e){e instanceof SyntaxError&&42}",
        "try{BigInt('1n')}catch(e){e instanceof SyntaxError&&42}",
        "try{BigInt(1.5)}catch(e){e instanceof RangeError&&42}",
        "try{BigInt(Infinity)}catch(e){e instanceof RangeError&&42}",
        "try{BigInt(null)}catch(e){e instanceof TypeError&&42}",
        "try{BigInt()}catch(e){e instanceof TypeError&&42}",
        "let k=42;try{new BigInt({valueOf(){k++;return 1}})}catch(e){e instanceof TypeError&&k}",
        "let f=BigInt.bind(null,'42');Number(f())",
        "function f(BigInt){return BigInt(40)}f(x=>x+2)",
    ] {
        check(s)
    }
}

#[test]
fn finite_width_conversions_are_ordered_and_bounded() {
    for s in [
        "BigInt.asIntN(8,214n)===-42n&&BigInt.asUintN(8,-214n)===42n&&42",
        "BigInt.asIntN(2.9,'3')===-1n&&BigInt.asUintN(8,true)===1n&&42",
        "BigInt.asUintN(-0.9,42n)===0n&&BigInt.asIntN(NaN,-1n)===0n&&42",
        "BigInt.asIntN(65,1n<<64n)===-(1n<<64n)&&BigInt.asUintN(64,-1n)===18446744073709551615n&&42",
        "BigInt.asUintN(9007199254740991,42n)===42n&&BigInt.asIntN(9007199254740991,-42n)===-42n&&42",
        "let n='';let a={valueOf(){n+='a';return 8}};let b={valueOf(){n+='b';return 298n}};BigInt.asIntN(a,b)===42n&&n==='ab'&&42",
        "let k=41;BigInt.asIntN(0,{valueOf(){k++;return 42n}});k",
        "let k=42;try{BigInt.asUintN(-1,{valueOf(){k++;return 1n}})}catch(e){e instanceof RangeError&&k}",
        "try{BigInt.asUintN(9007199254740992,1n)}catch(e){e instanceof RangeError&&42}",
        "try{BigInt.asIntN(0,1)}catch(e){e instanceof TypeError&&42}",
        "try{BigInt.asIntN(0n,1n)}catch(e){e instanceof TypeError&&42}",
    ] {
        check(s)
    }
    use ruvex_engine::{Progress, Task, compile_script};
    let program = compile_script("BigInt.asUintN(9007199254740991,-1n)").unwrap();
    let mut task = Task::with_limits(&program, 1 << 16, 1 << 18).unwrap();
    assert_eq!(
        task.resume(&mut 100),
        Progress::Failed(ruvex_heap::StorageError::Limit)
    );
}

#[test]
fn boxes_prototypes_and_radices() {
    for s in [
        "let a=Object(42n);a instanceof BigInt&&typeof a==='object'&&a.valueOf()===42n&&42",
        "let a=Object(BigInt('42'));a+1n===43n&&a==42n&&a!==42n&&42",
        "Object.getPrototypeOf(42n)===BigInt.prototype&&Object.getPrototypeOf(BigInt.prototype)===Object.prototype&&42",
        "Object.prototype.toString.call(BigInt.prototype)==='[object BigInt]'&&Object.prototype.toString.call(Object.create(BigInt.prototype))==='[object BigInt]'&&42",
        "let b=Object(-42n);Object.setPrototypeOf(b,null);Object.prototype.toString.call(b)==='[object Object]'&&BigInt.prototype.valueOf.call(b)===-42n&&42",
        "try{BigInt.prototype.valueOf()}catch(e){e instanceof TypeError&&42}",
        "try{Object.create(BigInt.prototype).valueOf()}catch(e){e instanceof TypeError&&42}",
        "function f(){return this instanceof BigInt&&this===this&&Number(this.valueOf())}f.call(42n)",
        "function f(){'use strict';return this===42n&&42}f.call(42n)",
        "(-42n).toString(2)==='-101010'&&(42n).toString(16)==='2a'&&(42n).toString(36)==='16'&&42",
        "let x=0xffffffffffffffffn;x.toString()==='18446744073709551615'&&x.toString(16)==='ffffffffffffffff'&&42",
        "let a=Object(BigInt('42'));let k=41;a.toString({valueOf(){k++;return 16.7}})==='2a'&&k",
        "let k=42;try{BigInt.prototype.toString.call(1,{valueOf(){k++;return 10}})}catch(e){e instanceof TypeError&&k}",
        "try{(1n).toString(37)}catch(e){e instanceof RangeError&&42}",
        "try{JSON.stringify(Object(42n))}catch(e){e instanceof TypeError&&42}",
        "let b=BigInt.prototype;BigInt=null;Object.getPrototypeOf(42n)===b&&(42n).toString()==='42'&&42",
    ] {
        check(s)
    }
}

#[test]
fn root_json_transformations_keep_results_and_receiver() {
    for s in [
        r#"BigInt.prototype.toJSON=function(){return this.toString()};JSON.stringify(42n)==='"42"'&&42"#,
        "let n=0;BigInt.prototype.toJSON=function(k){'use strict';n++;return this===42n&&k===''&&arguments.length===1?41:0};+JSON.stringify(42n)+n",
        "let x=Object(42n);x.toJSON=function(k){return this===x&&k===''?42:0};+JSON.stringify(x)",
        "let x={toJSON(k){return k===''?42:0}};+JSON.stringify(x)",
        "let n=0;let x={get toJSON(){n++;delete this.toJSON;return function(k){n++;return k===''?40:0}}};+JSON.stringify(x)+n",
        "let k=0;Object.defineProperty(BigInt.prototype,'toJSON',{get:function(){'use strict';k++;return this===1n?()=>41:()=>0}});+JSON.stringify(1n)+k",
        "let f=function(v,k){return k===''&&arguments.length===2?v:0};BigInt.prototype.toJSON=f.bind(null,42);+JSON.stringify(7n)",
        "BigInt.prototype.toJSON=Number;JSON.stringify(42n)==='0'&&42",
        "let n=0;let b={toJSON(){n++;return new Number({valueOf(){n++;return 40}})}};+JSON.stringify(b)+n",
        "BigInt.prototype.toJSON=function(){throw 42};try{JSON.stringify(2n)}catch(e){e}",
        "let n=41;BigInt.prototype.toJSON=function(){n++;return 42n};try{JSON.stringify(1n)}catch(e){e instanceof TypeError&&n}",
        "let n=0;let a={set x(v){n=v;return 99}};a.x=42;n",
    ] {
        check(s)
    }
}
