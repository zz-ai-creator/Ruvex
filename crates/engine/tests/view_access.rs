#[path = "support/stepped.rs"]
mod stepped;

use stepped::check;

#[test]
fn stringifier_shared() {
    check(r#"Uint16Array.prototype.toString===Array.prototype.toString?42:0"#);
}

#[test]
fn stringifier_lazy() {
    check(
        r#"let f=Array.prototype.toString;Array.prototype.toString=null;Uint8Array.prototype.toString===f?42:0"#,
    );
}

#[test]
fn stringifier_first_view() {
    check(
        r#"let p=Object.getPrototypeOf(Int32Array.prototype);let f=p.toString;delete p.toString;Array.prototype.toString===f?42:0"#,
    );
}

#[test]
fn stringifier_deleted() {
    check(r#"delete Array.prototype.toString;new Float32Array([4,2]).toString()==='4,2'?42:0"#);
}

#[test]
fn stringifier_methods() {
    check(r#"let f=Uint8Array.prototype.toString;f.marker=42;Array.prototype.toString.marker"#);
}

#[test]
fn shared_iterator() {
    check(r#"Int8Array.prototype[Symbol.iterator]===BigUint64Array.prototype.values?42:0"#);
}

#[test]
fn method_info() {
    check(
        r#"let m=Uint16Array.prototype.map;let d=Object.getOwnPropertyDescriptor(m,'name');d.value==='map'&&!d.enumerable&&!d.writable&&d.configurable&&m.length===1?42:0"#,
    );
}

#[test]
fn method_order() {
    check(
        r#"let p=Object.getPrototypeOf(Int8Array.prototype);let a=Object.getOwnPropertyNames(p);let f=p.set;let b=Object.getOwnPropertyNames(p);a.join()===b.join()&&a.indexOf('values')<a.indexOf('toString')?42:0"#,
    );
}

#[test]
fn negative_zero_key() {
    check(r#"'use strict';let a=new Uint8Array(1),k=-0;a[k]=298;a['-0']=7;a[0]"#);
}

#[test]
fn invalid_numeric() {
    check(
        r#"'use strict';let a=new Uint8Array(1);a[1]=7;a[-1]=7;a[1.5]=7;a[NaN]=9;a[4294967295]=7;Reflect.ownKeys(a).length===1?42:0"#,
    );
}

#[test]
fn invalid_mixed() {
    check(
        r#"let a=new BigInt64Array(1),r=0;try{a[9]=42}catch(e){if(e instanceof TypeError)r=42}r"#,
    );
}

#[test]
fn invalid_numeric_prototype() {
    check(r#"let a=new Uint8Array(1);Object.setPrototypeOf(a,{1:42});a[1]===undefined?42:0"#);
}

#[test]
fn detached_read() {
    check(
        r#"let a=new Uint8Array([42]);let b=a.buffer.transfer();a[0]=7;a[0]===undefined?new Uint8Array(b)[0]:0"#,
    );
}

#[test]
fn resize_callback() {
    check(
        r#"let b=new ArrayBuffer(0,{maxByteLength:4});let a=new Uint16Array(b);a[1]={valueOf(){b.resize(4);return 42}};a[1]"#,
    );
}

#[test]
fn shrink_callback() {
    check(
        r#"let n=0,b=new ArrayBuffer(8,{maxByteLength:8});let a=new Uint16Array(b);a[1]={valueOf(){n++;b.resize(0);return 33}};b.resize(8);n===1&&a[1]===0?42:0"#,
    );
}

#[test]
fn shrink_fixed() {
    check(
        r#"let b=new ArrayBuffer(8,{maxByteLength:16}),a=new Float32Array(b,0,2);a[0]=42;b.resize(4);a[0]=7;let v=a[0];b.resize(8);v===undefined?a[0]:0"#,
    );
}

#[test]
fn typed_proxy() {
    check(
        r#"let a=new Uint8Array(2),r=0;let p=new Proxy(a,{get(t,k){r+=40;return t[k]},set(t,k,v){r+=2;t[k]=v;return true}});p[0]=7;p[0]===7?r:0"#,
    );
}

#[test]
fn getter_reentry() {
    check(r#"let a=new Int16Array(2);a[1]={valueOf(){a[0]=40;return 2}};a[0]+a[1]"#);
}

#[test]
fn direct_clamped() {
    check(r#"let a=new Uint8ClampedArray(3);a[0]=18.5;a[1]=23.5;a[2]=NaN;a[0]+a[1]+a[2]"#);
}

#[test]
fn scalar_big() {
    check(
        r#"let a=new BigInt64Array(2);a[0]=18446744073709551574n;a[1]=a[0]+(1n<<96n);a[1]===-42n?42:0"#,
    );
}

#[test]
fn big_string() {
    check(r#"let a=new BigUint64Array(1);a[0]='18446744073709551658';Number(a[0])"#);
}

#[test]
fn alias_species() {
    check(
        r#"let a=new Uint16Array([1,2,42]);a.constructor={[Symbol.species]:function(){return new Uint8Array(a.buffer,0,3)}};a.slice()[2]"#,
    );
}

#[test]
fn reverse_alias() {
    check(
        r#"let b=new ArrayBuffer(12);let a=new Uint8Array(b,0,3);a.set([2,4,42]);let t=new Float32Array(b);t.set(a);t[0]===2&&t[1]===4?t[2]:0"#,
    );
}

#[test]
fn disjoint_buffers() {
    check(
        r#"let b=new ArrayBuffer(16);let x=new Int16Array(b,0,2);x[0]=40;x[1]=2;let y=new Float32Array(b,8,2);y.set(x);y[0]+y[1]"#,
    );
}

#[test]
fn disjoint_tail() {
    check(
        r#"let b=new ArrayBuffer(16);let x=new Int16Array(b,12,2);x[0]=40;x[1]=2;let y=new Float32Array(b,0,2);y.set(x);y[0]+y[1]"#,
    );
}

#[test]
fn buffer_ordinary() {
    check(r#"let b=new ArrayBuffer(8),d=new DataView(b);b[0]=40;d[0]=2;b[0]+d[0]"#);
}

#[test]
fn array_setter() {
    check(r#"let a=[],n=0;Object.defineProperty(Array.prototype,'0',{set(v){n=v}});a[0]=42;n"#);
}

#[test]
fn invalid_conversion() {
    check(r#"let a=new Uint8Array(0),r=0;a[1]={valueOf(){r=42;return 7}};r"#);
}

#[test]
fn immutable_transfer_and_slice_preserve_snapshot_boundaries() {
    check(
        "let b=new ArrayBuffer(4);new Uint8Array(b)[1]=42;let a=b.sliceToImmutable(1,2);let t=b.transferToImmutable(6);b.detached&&t.immutable&&a.immutable&&new Uint8Array(t)[1]===42&&new DataView(a).getUint8(0)",
    );
    check(
        "let b=new ArrayBuffer(4,{maxByteLength:8});let n=0;try{b.sliceToImmutable(0,{valueOf(){b.resize(1);return 3}})}catch(e){if(e instanceof RangeError)n=42}n",
    );
}

#[test]
fn immutable_views_reject_writes_before_coercion() {
    check(
        "let b=new ArrayBuffer(4).transferToImmutable(),a=new Int32Array(b),v=new DataView(b),n=0,x={valueOf(){n=100;return 0}};try{v.setInt8(x,x)}catch(e){if(e instanceof TypeError)n++}try{Atomics.add(a,x,x)}catch(e){if(e instanceof TypeError)n++}n===2&&Atomics.load(a,0)===0&&42",
    );
    check(
        "let a=new Uint8Array(new ArrayBuffer(1).transferToImmutable()),r=Object.create(a);r[0]=3;!Reflect.set(r,'-1',3)&&!Reflect.set(a,'0',4)&&!Object.hasOwn(r,'0')&&!Object.getOwnPropertyDescriptor(a,'0').writable&&42",
    );
}
