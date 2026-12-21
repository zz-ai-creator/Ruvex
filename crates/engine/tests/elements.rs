#[path = "support/stepped.rs"]
mod stepped;
use stepped::check;
#[test]
fn clamp() {
    check(
        r#"let a=new Uint8ClampedArray([-1,2.5,3.5,255.9,NaN]);a[0]===0&&a[1]===2&&a[2]===4&&a[3]===255&&a[4]===0?42:0"#,
    );
}

#[test]
fn signed() {
    check(r#"let a=new Int8Array([255,130,256,-214.8]);a[0]===-1&&a[1]===-126&&a[2]===0?a[3]:0"#);
}

#[test]
fn roundoff() {
    check(
        r#"let x=new Float32Array([1.0000000001,-0,NaN,Infinity]);x[0]===1&&Object.is(x[1],-0)&&x[2]!==x[2]&&x[3]===Infinity?42:0"#,
    );
}

#[test]
fn half() {
    check(
        r#"let x=new Float16Array([65520,1+1/2048,1+3/2048,-0]);x[0]===Infinity&&x[1]===1&&x[2]===1+1/512&&Object.is(x[3],-0)?42:0"#,
    );
}

#[test]
fn precision() {
    check(
        r#"let b=new BigUint64Array([18446744073709551615n]);let n=b[0];b[0]=0n;n===18446744073709551615n&&b[0]===0n?42:0"#,
    );
}

#[test]
fn sign_bit() {
    check(
        r#"let a=new BigInt64Array([9223372036854775808n, -1n]);a[0]===-9223372036854775808n&&a[1]===-1n?42:0"#,
    );
}

#[test]
fn big_conversion() {
    check(
        r#"let x=new BigUint64Array(3);x.set(['42',true,18446744073709551618n]);x[1]+x[2]===3n?Number(x[0]):0"#,
    );
}

#[test]
fn big_object() {
    check(r#"let a=new BigInt64Array([42n]);let b=Object(a[0]);a[0]=-1n;Number(b.valueOf())"#);
}

#[test]
fn big_property() {
    check(
        r#"let a=new BigInt64Array(2);Object.defineProperty(a,'0',{value:{valueOf(){return 21n}}});Reflect.set(a,1,'21');Number(a[0]+a[1])"#,
    );
}

#[test]
fn big_search() {
    check(r#"let a=new BigInt64Array([2n,42n]);a.indexOf(42)===-1&&a.lastIndexOf(42n)===1?42:0"#);
}

#[test]
fn invalid_big() {
    check(
        r#"let x=new BigInt64Array(0);let n=0;try{x[-1]=0}catch(e){if(e instanceof TypeError)n+=40}try{x[1]='1x'}catch(e){if(e instanceof SyntaxError)n+=2}n"#,
    );
}

#[test]
fn mismatch() {
    check(
        r#"let n=0;try{new BigUint64Array(new Float64Array(0))}catch(e){n+=40}try{new Int8Array(2).set(new BigInt64Array(0))}catch(e){n+=2}n"#,
    );
}

#[test]
fn prototype() {
    check(
        r#"let a=Object.getPrototypeOf(Int8Array);a===Object.getPrototypeOf(Float32Array)&&a.prototype===Object.getPrototypeOf(BigInt64Array.prototype)&&Int32Array.prototype.set===Uint8Array.prototype.set?42:0"#,
    );
}

#[test]
fn byte_info() {
    check(
        r#"let b=new Uint32Array(new ArrayBuffer(24),4,4);b.length===4&&b.byteLength===16&&b.byteOffset===4&&b.BYTES_PER_ELEMENT===4?42:0"#,
    );
}

#[test]
fn endian() {
    check(r#"let a=new Int32Array(1);new DataView(a.buffer).setUint32(0,4294967254,true);-a[0]"#);
}

#[test]
fn misaligned() {
    check(
        r#"let n=0;try{new Float64Array(new ArrayBuffer(16),1,{valueOf(){n=1}})}catch(e){if(e instanceof RangeError)n+=42}n"#,
    );
}

#[test]
fn omitted() {
    check(
        r#"let n=0;try{new Uint32Array(new ArrayBuffer(7))}catch(e){n+=40}n+new Uint16Array(new ArrayBuffer(5),0,2).length"#,
    );
}

#[test]
fn tracking() {
    check(
        r#"let b=new ArrayBuffer(15,{maxByteLength:32});let a=new Uint32Array(b,4),v=a.subarray(1);b.resize(16);v[1]=42;a.length===3&&v.length===2?a[2]:0"#,
    );
}

#[test]
fn resize() {
    check(
        r#"let b=new ArrayBuffer(20,{maxByteLength:40});let a=new Float32Array(b,4,4);b.resize(7);let ok=a.length===0&&a.byteOffset===0;b.resize(20);ok&&a.length===4&&a[0]===0?42:0"#,
    );
}

#[test]
fn alias() {
    check(
        r#"let b=new ArrayBuffer(16);let a=new Uint8Array(b);a.set([1,2,3,42]);let t=new Uint32Array(b);t.set(a.subarray(0,4));t[0]===1&&t[1]===2&&t[2]===3?t[3]:0"#,
    );
}

#[test]
fn shrink_alias() {
    check(r#"let a=new Int32Array([1,2,42,4]);let b=new Uint8Array(a.buffer,8,4);b.set(a);b[2]"#);
}

#[test]
fn overlap() {
    check(
        r#"let x=new Float32Array([42,2,3,4]);x.set(x.subarray(0,3),1);x[3]===3&&x[2]===2?x[1]:0"#,
    );
}

#[test]
fn raw_bits() {
    check(
        r#"let a=new Uint32Array([0x7fa00042,0]);let b=new Float32Array(a.buffer);b.copyWithin(1,0,1);let t=new Float32Array(b);new Uint32Array(t.buffer)[1]===0x7fa00042?42:0"#,
    );
}

#[test]
fn values() {
    check(
        r#"let x=new Int16Array([1,42]);let it=x.values();it.next();let z=it.next().value;it.next().done?z:0"#,
    );
}

#[test]
fn read_big() {
    check(r#"let x=new BigInt64Array([40n,2n]);let [a,b]=x;Number(a+b)"#);
}

#[test]
fn fill_big() {
    check(
        r#"let count=0;let x=new BigInt64Array(3).fill({valueOf(){count++;return -42n}},1);count===1&&x[0]===0n&&x[2]===-42n?42:0"#,
    );
}

#[test]
fn fill_resize() {
    check(
        r#"let b=new ArrayBuffer(16,{maxByteLength:32});let x=new Uint32Array(b);x.fill(42,-3,{valueOf(){b.resize(11);return 4}});x.length===2?x[1]:0"#,
    );
}

#[test]
fn tag_name() {
    check(
        r#"let x=new Uint8ClampedArray(2);Object.prototype.toString.call(x)==='[object Uint8ClampedArray]'&&x[Symbol.toStringTag]==='Uint8ClampedArray'?42:0"#,
    );
}

#[test]
fn codec_brand() {
    check(
        r#"try{Uint8Array.prototype.toHex.call(new Int8Array([42]))}catch(e){e instanceof TypeError?42:0}"#,
    );
}

#[test]
fn copy_converted() {
    check(
        r#"let x=new Float64Array([-1.1,42.8]);let t=new Uint16Array(x);x[1]=0;t[0]===65535?t[1]:0"#,
    );
}

#[test]
fn rebind() {
    check(r#"let C=Float32Array;Float32Array=null;let a=new C([0,42]);a.subarray(1)[0]"#);
}

#[test]
fn subclass() {
    check(
        r#"class X extends Int16Array{}let a=new X([42]);a instanceof X&&a instanceof Int16Array?a[0]:0"#,
    );
}
#[test]
fn alias_across_suspensions() {
    check(
        "let b=new ArrayBuffer(12000);let a=new Uint16Array(b,0,3000);a[0]=12;a[2999]=30;let t=new Int32Array(b);t.set(a);t[0]+t[2999]",
    );
    check("let x=new Uint32Array(3100).fill(12);x[0]=30;x.copyWithin(1,0,3099);x[1]+x[3099]");
}

#[test]
fn bigint_completion_and_throw() {
    use ruvex_engine::{Progress, Task, Value, compile_script};
    for source in [
        "new BigInt64Array([-42n])[0]",
        "throw new BigInt64Array([-42n])[0]",
    ] {
        let prog = compile_script(source).unwrap();
        let mut t = Task::start(&prog, 1 << 18).unwrap();
        let v = Value::BigInt {
            negative: true,
            words: &[42][..],
        };
        let expected = if source.starts_with("throw") {
            Progress::Raised(v)
        } else {
            Progress::Done(v)
        };
        assert_eq!(t.resume(&mut 10000), expected);
        t.collect().unwrap();
        assert_eq!(t.resume(&mut 1), expected);
    }
}

#[test]
fn map_type() {
    check(
        r#"let a=new Int16Array([1,20]);let b=a.map((v,i)=>v*2+i+1);b instanceof Int16Array?b[1]:0"#,
    );
}

#[test]
fn map_species() {
    check(
        r#"let a=new Uint8Array([1,2]);a.constructor={[Symbol.species]:Uint16Array};let b=a.map(x=>300+x);b instanceof Uint16Array&&b[1]===302?42:0"#,
    );
}

#[test]
fn map_order() {
    check(
        r#"let s='';let a=new Int16Array([1,2]);a.map(v=>{s+=v;return {valueOf(){s+='c';return v}}});s==='1c2c'?42:0"#,
    );
}

#[test]
fn filter_species() {
    check(
        r#"let a=new Int8Array([1,42,2]);let t='';a.constructor={get [Symbol.species](){t+='s';return Int32Array}};let r=a.filter(x=>{t+=x;return x>2});t==='1422s'&&r instanceof Int32Array?r[0]:0"#,
    );
}

#[test]
fn subarray_species() {
    check(
        r#"let a=new Uint8Array([1,42]);let n=0;a.constructor={[Symbol.species]:function(b,x,l){n=arguments.length;return new Int8Array(b,x,l)}};let r=a.subarray(1);n===3&&r instanceof Int8Array?r[0]:0"#,
    );
}

#[test]
fn subarray_tracks() {
    check(
        r#"let b=new ArrayBuffer(10,{maxByteLength:15});let a=new Uint16Array(b);let n=0;a.constructor={[Symbol.species]:function(b,x){n=arguments.length;return new Uint16Array(b,x)}};let x=a.subarray(1);b.resize(12);n===2&&x.length===5?42:0"#,
    );
}

#[test]
fn slice_bytes() {
    check(
        r#"let a=new Int16Array([-1,0,42]);a.constructor={[Symbol.species]:Uint8Array};let b=a.slice(-3);b[0]===255?b[2]:0"#,
    );
}

#[test]
fn slice_small() {
    check(
        r#"let a=new Uint16Array([42]);a.constructor={[Symbol.species]:function(){return new Uint8Array(0)}};try{a.slice()}catch(e){e instanceof TypeError?42:0}"#,
    );
}

#[test]
fn mixed_domain() {
    check(
        r#"let a=new BigInt64Array([2n]);a.constructor={[Symbol.species]:Float64Array};try{a.map(()=>42)}catch(e){e instanceof TypeError?42:0}"#,
    );
}

#[test]
fn mapped_big() {
    check(
        r#"let a=new BigInt64Array([40n,2n]);let b=a.map(x=>({valueOf(){return x}}));Number(b.reduceRight((a,b)=>a+b))"#,
    );
}

#[test]
fn callback_detach() {
    check(
        r#"let a=new Int8Array([1,2,3]);let n=0;a.forEach((x,i)=>{if(i===0)a.buffer.transfer();else if(x===undefined)n+=21});n"#,
    );
}

#[test]
fn predicate() {
    check(
        r#"let a=new Int16Array([1,42,2]);a.some(x=>x>40)&&a.every(x=>x>0)&&a.findIndex(x=>x>2)===1&&a.findLastIndex(x=>x<3)===2?a.findLast(x=>x>4):0"#,
    );
}

#[test]
fn read_length() {
    check(
        r#"let a=new Uint32Array([40,2]);Object.defineProperty(a,'length',{get(){throw 1}});a.at(0)+a.at(-1)"#,
    );
}

#[test]
fn has_nan() {
    check(
        r#"let a=new Float32Array([NaN,-0]);a.includes(NaN)&&a.indexOf(NaN)<0&&a.includes(0)?42:0"#,
    );
}

#[test]
fn big_join() {
    check(r#"let a=new BigUint64Array([4n,2n]);a.join('')==='42'&&a.toString()==='4,2'?42:0"#);
}

#[test]
fn change_copy() {
    check(
        r#"let a=new Int32Array([2,40]);let b=a.with(-1,42).toReversed();a.reverse();a[0]===40?b[0]:0"#,
    );
}

#[test]
fn with_coerce() {
    check(
        r#"let a=new Uint16Array([2]);let z=0;try{a.with(5,{valueOf(){z=42;return 0}})}catch{}z"#,
    );
}

#[test]
fn sort_number() {
    check(
        r#"let a=new Float64Array([10,-0,2,NaN,0,-1]);a.sort();a[0]===-1&&Object.is(a[1],-0)&&Object.is(a[2],0)&&a[3]===2&&a[5]!==a[5]?42:0"#,
    );
}

#[test]
fn sort_big() {
    check(
        r#"let a=new BigInt64Array([42n,-1n,20n]);let b=a.toSorted();a[0]===42n&&b[0]===-1n?Number(b[2]):0"#,
    );
}

#[test]
fn sort_unsigned() {
    check(r#"let a=new BigUint64Array([-1n,42n,5n]);a.sort();Number(a[1])"#);
}

#[test]
fn sort_stable() {
    check(
        r#"let a=new Uint8Array([32,11,10,31,42]);let r=a.toSorted((a,b)=>({valueOf(){return Math.floor(a/10)-Math.floor(b/10)}}));r.join()==='11,10,32,31,42'&&a[0]===32?42:0"#,
    );
}

#[test]
fn sort_abrupt() {
    check(r#"let a=new Int8Array([3,42]);try{a.sort(()=>{throw 2})}catch{}a[1]"#);
}

#[test]
fn generator_source() {
    check(r#"function* g(){yield 40;yield 2}let a=new Int16Array(g());a[0]+a[1]"#);
}

#[test]
fn iterable() {
    check(
        r#"let n=0;let a={get [Symbol.iterator](){n++;return function(){return [41].values()}}};new Uint16Array(a)[0]+n"#,
    );
}

#[test]
fn noniterable() {
    check(r#"let a=[42];a[Symbol.iterator]=null;new Uint8Array(a)[0]"#);
}

#[test]
fn custom_list() {
    check(r#"let a=[0];a[Symbol.iterator]=function*(){yield 42};new Uint16Array(a)[0]"#);
}

#[test]
fn access_big() {
    check(
        r#"let a=new BigUint64Array([42n]);let d=Object.getOwnPropertyDescriptor(a,'0');Number(d.value)"#,
    );
}

#[test]
fn big_method() {
    check(r#"let a=new BigUint64Array([-1n]);a[0].toString()==='18446744073709551615'?42:0"#);
}

#[test]
fn of_values() {
    check(r#"let a=Int16Array.of(1,42,65536);a.length===3&&a[2]===0?a[1]:0"#);
}

#[test]
fn of_converts() {
    check(r#"BigInt64Array.of({valueOf(){return 42n}})[0]===42n?42:0"#);
}

#[test]
fn from_string() {
    check(r#"Uint32Array.from('12',function(n,i){return this.x*i+(+n)},{x:40})[1]"#);
}

#[test]
fn from_result() {
    check(
        r#"function F(n){return new Int16Array(n+1)}let a=Uint8Array.from.call(F,[258,40]);a.length===3&&a[0]===258?a[1]+2:0"#,
    );
}

#[test]
fn from_iterator() {
    check(
        r#"let n=0;let s={[Symbol.iterator](){return {next(){return ++n<3?{value:n}:{done:true}}}}};Int8Array.from(s,x=>x+n+37)[1]"#,
    );
}

#[test]
fn from_arraylike() {
    check(
        r#"let n=0;let s={get length(){return {valueOf(){return 2}}},get 0(){return {valueOf(){n=40;return 0}}},get 1(){return n+2}};Float32Array.from(s)[1]"#,
    );
}

#[test]
fn from_short() {
    check(
        r#"let r=0;function F(){return new Uint16Array(1)}try{Float32Array.from.call(F,[1,2])}catch(e){if(e instanceof TypeError)r=42}r"#,
    );
}

#[test]
fn of_invalid() {
    check(r#"let r=0;try{Int32Array.of.call(Array,1)}catch(e){if(e instanceof TypeError)r=42}r"#);
}

#[test]
fn from_detach() {
    check(
        r#"let a=new Int32Array(2),n=0;function F(){return a}Int16Array.from.call(F,[1,2],x=>{if(!n)a.buffer.transfer();n++;return x});n===2&&a.length===0?42:0"#,
    );
}

#[test]
fn from_mapper_check() {
    check(
        r#"let r=42;try{Uint16Array.from({get [Symbol.iterator](){r=0}},null)}catch(e){if(!(e instanceof TypeError))r=0}r"#,
    );
}

#[test]
fn locale_number() {
    check(r#"new Int16Array([-1,42]).toLocaleString()==='-1,42'?42:0"#);
}

#[test]
fn locale_big() {
    check(r#"BigInt64Array.of(4n,2n).toLocaleString()==='4,2'?42:0"#);
}

#[test]
fn locale_getter() {
    check(
        r#"let n=0;Object.defineProperty(Number.prototype,'toLocaleString',{get(){'use strict';n+=this;return function(){'use strict';return this}}});new Uint16Array([40,2]).toLocaleString()==='40,2'?n:0"#,
    );
}

#[test]
fn locale_resize() {
    check(
        r#"let a=new Uint16Array([40,2]);Number.prototype.toLocaleString=function(){a.buffer.transfer();return 42};a.toLocaleString()==='42,'?42:0"#,
    );
}

#[test]
fn locale_result() {
    check(
        r#"Number.prototype.toLocaleString=function(){return null};new Int16Array([1]).toLocaleString()==='null'?42:0"#,
    );
}

#[test]
fn locale_symbol() {
    check(
        r#"let r=0;Number.prototype.toLocaleString=function(){return Symbol()};try{new Int16Array([42]).toLocaleString()}catch(e){if(e instanceof TypeError)r=42}r"#,
    );
}

#[test]
fn locale_array() {
    check(r#"[null,undefined,42,'ab',true].toLocaleString()===',,42,ab,true'?42:0"#);
}

#[test]
fn locale_return() {
    check(r#"let a={toString(){return 42}};a.toLocaleString()"#);
}

#[test]
fn locale_reentrant() {
    check(r#"let a=[1];a[1]=a;a.toLocaleString()==='1,'?42:0"#);
}
