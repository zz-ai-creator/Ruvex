#[path = "support/stepped.rs"]
mod stepped;
use stepped::check;

#[test]
fn binary_prototypes_survive_rebinding_and_alternate_targets() {
    for src in [
        "let C=DataView,b=new ArrayBuffer(4);DataView=function(){};let B=C.bind(null,b);Object.getPrototypeOf(new B())===C.prototype?42:0",
        "let C=Uint16Array;Uint16Array=function(){};let b=new ArrayBuffer(8);Object.getPrototypeOf(new C(b))===C.prototype&&Object.getPrototypeOf(new C(1))===C.prototype?42:0",
        "class D extends DataView{}let x=new D(new ArrayBuffer(42));Object.getPrototypeOf(x)===D.prototype&&x.byteLength",
        "class U extends Uint8Array{}let x=new U([42]);Object.getPrototypeOf(x)===U.prototype&&x[0]",
        "function F(){}F.prototype=null;let x=Reflect.construct(Uint8Array,[new ArrayBuffer(42)],F);Object.getPrototypeOf(x)===Uint8Array.prototype&&x.length",
        "let C=ArrayBuffer;ArrayBuffer=null;Object.getPrototypeOf(new C(42))===C.prototype?42:0",
    ] {
        check(src);
    }
}

#[test]
fn storage_identity_and_live_accessors() {
    for s in [
        "let a=new ArrayBuffer(42);a.byteLength===a.maxByteLength&&!a.resizable&&!a.detached&&42",
        "let a=new ArrayBuffer(5,{get maxByteLength(){return {valueOf(){return 42}}}});a.resizable&&a.maxByteLength",
        "let a=new ArrayBuffer(42),d=new DataView(a);ArrayBuffer.isView(d)&&!ArrayBuffer.isView(a)&&d.buffer===a&&d.byteLength",
        "let a=new ArrayBuffer(42),d=new DataView(a,2);d.byteOffset+d.byteLength",
        "let a=new ArrayBuffer(42),v=new DataView(a);a.constructor===ArrayBuffer&&v.constructor===DataView&&v instanceof DataView&&a instanceof ArrayBuffer&&42",
        "let b=new ArrayBuffer(42);let get=Object.getOwnPropertyDescriptor(ArrayBuffer.prototype,'byteLength').get;ArrayBuffer=null;get.call(b)",
        "let d=new DataView(new ArrayBuffer(42));let b=d.buffer;b.byteLength",
        "let a=new ArrayBuffer(1);Object.prototype.toString.call(a)==='[object ArrayBuffer]'&&Object.prototype.toString.call(new DataView(a))==='[object DataView]'&&42",
        "let a=new ArrayBuffer(42);let f=ArrayBuffer.bind(null,42);new f().byteLength",
        "let n=0;let b=new ArrayBuffer({valueOf(){n++;return 6}},{get maxByteLength(){n++;return {valueOf(){n++;return 42}}}});n===3&&b.maxByteLength",
        "let a=new ArrayBuffer(-0.5);a.byteLength===0&&42",
    ] {
        check(s)
    }
}

#[test]
fn transfers_and_resizes_are_observable_in_all_views() {
    for s in [
        "let b=new ArrayBuffer(4,{maxByteLength:42}),v=new DataView(b,1),w=new DataView(b,1,2);b.resize(42);v.byteLength===41&&w.byteLength===2&&42",
        "let b=new ArrayBuffer(4,{maxByteLength:42}),v=new DataView(b,2,2);v.setUint8(0,42);b.resize(1);let ok=false;try{v.byteLength}catch(e){ok=e instanceof TypeError}b.resize(4);ok&&v.getUint8(0)===0&&42",
        "let b=new ArrayBuffer(8,{maxByteLength:42}),w=new DataView(b,4,0);b.resize(4);w.byteLength===0&&w.byteOffset===4&&42",
        "let b=new ArrayBuffer(4,{maxByteLength:42}),v=new DataView(b);v.setUint8(0,42);let m=b.transfer(7);b.detached&&b.resizable&&b.maxByteLength===0&&b.byteLength===0&&m.resizable&&m.maxByteLength===42&&v.buffer===b&&ArrayBuffer.isView(v)&&new DataView(m).getUint8(0)",
        "let a=new ArrayBuffer(2,{maxByteLength:4});let b=a.transferToFixedLength(42);a.detached&&!b.resizable&&b.byteLength",
        "let b=new ArrayBuffer(42),v=new DataView(b);b.transfer();try{v.byteOffset}catch(e){e instanceof TypeError&&42}",
        "let b=new ArrayBuffer(42),old=ArrayBuffer;ArrayBuffer=0;let c=b.transfer();c instanceof old&&c.byteLength",
        "let b=new ArrayBuffer(4,{maxByteLength:42});new DataView(b).setUint8(1,42);let c=b.slice(-3,-1);new DataView(b).setUint8(1,0);!c.resizable&&c.byteLength===2&&new DataView(c).getUint8(0)",
        "let b=new ArrayBuffer(4,{maxByteLength:42});new DataView(b).setUint8(1,42);let c=b.slice({valueOf(){b.resize(2);return 1}});let v=new DataView(c);v.byteLength===3&&v.getUint8(2)===0&&v.getUint8(0)",
    ] {
        check(s)
    }
}

#[test]
fn conversions_precede_the_final_bounds_check() {
    for s in [
        "let a=new ArrayBuffer(8),d=new DataView(a),n=0;d.setInt16({valueOf(){n++;return 1}},{valueOf(){n++;return 40}});d.getInt16(1)+n",
        "let b=new ArrayBuffer(1,{maxByteLength:4}),d=new DataView(b);d.setInt32(0,{valueOf(){b.resize(4);return 42}});d.getInt32(0)",
        "let a=new ArrayBuffer(4,{maxByteLength:8}),d=new DataView(a);try{d.setUint32(0,{valueOf(){a.resize(2);return 2}})}catch(e){e instanceof RangeError&&d.getUint16(0)===0&&42}",
        "let b=new ArrayBuffer(8),v=new DataView(b);try{v.setUint8({valueOf(){b.transfer();return 0}},{valueOf(){throw 42}})}catch(e){e}",
        "let a=new ArrayBuffer(8);try{a.resize({valueOf(){throw 7}})}catch(e){e instanceof TypeError&&42}",
        "let a=new ArrayBuffer(8);try{new DataView(a,1,{valueOf(){a.transfer();return 1}})}catch(e){e instanceof TypeError&&42}",
        "let a=new ArrayBuffer(8,{maxByteLength:42});try{a.transfer(43)}catch(e){e instanceof RangeError&&!a.detached&&42}",
    ] {
        check(s)
    }
}

#[test]
fn mixed_width_byte_order_and_wrapping() {
    for s in [
        "let d=new DataView(new ArrayBuffer(12));d.setUint16(1,0x2a00);d.getUint16(1,true)",
        "let d=new DataView(new ArrayBuffer(12));d.setUint32(1,0x2a000000,true);d.getUint8(4)",
        "let d=new DataView(new ArrayBuffer(12));d.setInt8(0,-214);d.getInt8(0)",
        "let d=new DataView(new ArrayBuffer(12));d.setUint16(3,-1);d.getUint16(3)===65535&&d.getInt16(3)===-1&&42",
        "let d=new DataView(new ArrayBuffer(12));d.setUint32(2,4294967338);d.getInt32(2)",
        "let d=new DataView(new ArrayBuffer(12));d.setFloat32(3,-0,true);Object.is(d.getFloat32(3,true),-0)&&42",
        "let d=new DataView(new ArrayBuffer(12));d.setFloat64(1,42,true);d.getFloat64(1,true)",
        "let d=new DataView(new ArrayBuffer(12));d.setFloat16(1,42.015625);d.getUint16(1)===0x5140&&d.getFloat16(1)",
        "let d=new DataView(new ArrayBuffer(12));d.setFloat16(1,-0,true);Object.is(d.getFloat16(1,true),-0)&&42",
        "let d=new DataView(new ArrayBuffer(12));d.setBigUint64(1,-1n);d.getBigInt64(1)===-1n&&d.getBigUint64(1)===18446744073709551615n&&42",
        "let d=new DataView(new ArrayBuffer(12));d.setBigInt64(1,-9223372036854775808n,true);d.getBigInt64(1,true)===-9223372036854775808n&&42",
        "let d=new DataView(new ArrayBuffer(12));d.setBigInt64(1,{valueOf(){return '18446744073709551658'}});d.getBigUint64(1)===42n&&42",
    ] {
        check(s)
    }
}

#[test]
fn data_view_bigints_are_snapshots_across_mutation_and_transfer() {
    for source in [
        "let d=new DataView(new ArrayBuffer(9));d.setBigUint64(1,18446744073709551615n,true);let x=d.getBigUint64(1,true);d.setBigUint64(1,0n,true);d.getBigInt64(1)===0n&&x+1n===18446744073709551616n&&42",
        "let d=new DataView(new ArrayBuffer(8));d.setBigInt64(0,-9223372036854775808n);let x=d.getBigInt64(0);d.buffer.transfer();-x===9223372036854775808n&&42",
        "let d=new DataView(new ArrayBuffer(8));d.setBigUint64(0,4294967296n);let x=d.getBigUint64(0);d.setBigInt64(0,-1n);x+d.getBigInt64(0)===4294967295n&&42",
    ] {
        check(source)
    }
}

#[test]
fn wrong_receivers_and_boundaries() {
    for expr in [
        "DataView(new ArrayBuffer(1))",
        "ArrayBuffer(42)",
        "new DataView({})",
        "ArrayBuffer.prototype.transfer.call({})",
        "DataView.prototype.getUint8.call({},0)",
        "new DataView(new ArrayBuffer(1)).setBigInt64(0,1)",
        "new DataView(new ArrayBuffer(8)).setFloat32(0,1n)",
        "new ArrayBuffer(1n)",
    ] {
        check(&format!(
            "try{{{expr}}}catch(e){{e instanceof TypeError&&42}}"
        ));
    }
    for expr in [
        "new ArrayBuffer(-1)",
        "new ArrayBuffer(Infinity)",
        "new ArrayBuffer(2,{maxByteLength:1})",
        "new DataView(new ArrayBuffer(2),1,2)",
        "new DataView(new ArrayBuffer(4)).getFloat64(0)",
        "new DataView(new ArrayBuffer(4)).setInt32(-1,1)",
    ] {
        check(&format!(
            "try{{{expr}}}catch(e){{e instanceof RangeError&&42}}"
        ));
    }
}

#[test]
fn impossible_sizes_throw_and_leave_the_source_attached() {
    for s in [
        "try{new ArrayBuffer(2**52)}catch(e){e instanceof RangeError&&42}",
        "try{new ArrayBuffer(0,{maxByteLength:2**52})}catch(e){e instanceof RangeError&&42}",
        "let a=new ArrayBuffer(42);try{a.transfer(2**52)}catch(e){e instanceof RangeError&&!a.detached&&a.byteLength}",
        "let n=0;try{new ArrayBuffer(2**52,{get maxByteLength(){n++;throw 41}})}catch(e){e+n}",
    ] {
        check(s)
    }
}

#[test]
fn indexed_bytes_observe_buffer_replacement_and_prototype_boundaries() {
    for s in [
        "let a=new Uint8Array(42);a instanceof Uint8Array&&ArrayBuffer.isView(a)&&a.buffer.byteLength===42&&a.length",
        "let a=new Uint8Array(1);a[0]=-214;let b=Object.getOwnPropertyDescriptor(a,'0');b.writable&&b.enumerable&&b.configurable&&!(delete a[0])&&b.value",
        "let a=new Uint8Array(1);a[0]=41;let p={'-0':3,1:5,'01':9};Object.setPrototypeOf(a,p);!('-0' in a)&&!(1 in a)&&a[1]===undefined&&a['01']===9&&a[-0]+1",
        "let a=new Uint8Array(1);a['01']=42;a[-1]=99;Object.keys(a).join(',')==='0,01'&&a['01']",
        "let a=new Uint8Array([1,2]);let v=new DataView(a.buffer);v.setUint8(1,42);a[1]",
        "let b=new ArrayBuffer(3,{maxByteLength:6}),a=new Uint8Array(b,1),d=new Uint8Array(b,1,2);b.resize(1);a.byteOffset===1&&d.byteOffset===0&&d.length===0&&42",
        "let a=new Uint8Array([1,42]);let b=new Uint8Array(a.buffer,1,1);let c=new Uint8Array(b);a[1]=1;c[0]",
        "let a=new Uint8Array(1);a.buffer.transfer();a.length===0&&a.byteOffset===0&&a[0]===undefined&&ArrayBuffer.isView(a)&&42",
        "let a=new Uint8Array(1);Object.prototype.toString.call(a)==='[object Uint8Array]'&&Object.prototype.toString.call(Uint8Array.prototype)==='[object Object]'&&42",
        "let g=Object.getOwnPropertyDescriptor(Object.getPrototypeOf(Uint8Array.prototype),'byteLength').get;try{g.call(new DataView(new ArrayBuffer(42)))}catch(e){e instanceof TypeError&&42}",
        "let a=new Uint8Array(1);try{DataView.prototype.getUint8.call(a,0)}catch(e){e instanceof TypeError&&42}",
    ] {
        check(s)
    }
}

#[test]
fn indexed_writes_revalidate_after_conversions() {
    for s in [
        "'use strict';let i=0,a=new Uint8Array(1);a['-0']={valueOf(){i++;return 42}};a[1]={valueOf(){i++;return 42}};i===2&&a[0]===0&&42",
        "let a=new Uint8Array(1);a[0]={valueOf(){return 42}};a[0]",
        "let b=new ArrayBuffer(1,{maxByteLength:4}),a=new Uint8Array(b);a[2]={valueOf(){b.resize(3);return 42}};a[2]",
        "let a=new Uint8Array(1);let i=0;Object.defineProperty(a,'0',{value:{valueOf(){i++;return 41}}});a[0]+i",
        "let a=new Uint8Array(1);Object.defineProperty(a,'0',{value:{valueOf(){a.buffer.transfer();return 42}}});a.length===0&&42",
        "let a=new Uint8Array(1);try{Object.defineProperty(a,'0',{configurable:false})}catch(e){e instanceof TypeError&&42}",
        "let a=new Uint8Array(1);try{a[2]=1n}catch(e){e instanceof TypeError&&42}",
        "let a=[0,1];Object.defineProperty(a,'0',{get(){a.length=0;return 42}});new Uint8Array(a)[0]",
        "let a=[{valueOf(){a[1]=0;return 0}},42];new Uint8Array(a)[1]",
        "let a={length:2,0:{valueOf(){a[1]=42;return 0}},1:0};new Uint8Array(a)[1]",
        "let a=new Uint8Array(1);try{Object.freeze(a)}catch(e){e instanceof TypeError&&!Object.isExtensible(a)&&42}",
        "let a=new Uint8Array(new ArrayBuffer(0,{maxByteLength:3}));try{Object.preventExtensions(a)}catch(e){e instanceof TypeError&&Object.isExtensible(a)&&42}",
    ] {
        check(s)
    }
}

#[test]
fn codec_options_truncation_and_partial_failure() {
    for s in [
        "BigInt.prototype.toString.length===0&&42",
        "let b=Uint8Array.fromHex('2AfF');b.toHex()==='2aff'&&b[0]",
        "Uint8Array.fromBase64(' K g = = ')[0]",
        "Uint8Array.fromBase64('_w',{alphabet:'base64url'})[0]===255&&42",
        "new Uint8Array([255]).toBase64({alphabet:'base64url',omitPadding:true})==='_w'&&42",
        "let a=new Uint8Array(1),r=a.setFromHex('2Aff');r.read===2&&r.written===1&&a[0]",
        "let a=new Uint8Array(3),r=a.setFromBase64('Kioq?');r.written===3&&r.read===4&&a[2]",
        "let a=new Uint8Array(4);try{a.setFromBase64('Kioq?')}catch(e){e instanceof SyntaxError&&a[2]}",
        "let a=new Uint8Array(2);try{a.setFromHex('2Axx')}catch(e){e instanceof SyntaxError&&a[0]}",
        "let a=new Uint8Array(0);try{a.setFromHex('f')}catch(e){e instanceof SyntaxError&&42}",
        "let a=new Uint8Array(4);let r=a.setFromBase64('Kioq Kg',{lastChunkHandling:'stop-before-partial'});r.written===3&&r.read===4&&a[0]",
        "try{Uint8Array.fromBase64('Kh==',{lastChunkHandling:'strict'})}catch(e){e instanceof SyntaxError&&42}",
        "let n=0;let b=Uint8Array.fromBase64('Kg',{get alphabet(){n++;return 'base64'},get lastChunkHandling(){n++;return 'loose'}});n===2&&b[0]",
        "let a=new Uint8Array(1);try{a.setFromBase64('Kg==',{get lastChunkHandling(){a.buffer.transfer()}})}catch(e){e instanceof TypeError&&42}",
        "let a=new Uint8Array(1);try{a.toBase64({get alphabet(){a.buffer.transfer()},get omitPadding(){throw 42}})}catch(e){e}",
        "try{Uint8Array.fromHex({toString(){throw 7}})}catch(e){e instanceof TypeError&&42}",
    ] {
        check(s)
    }
}

#[test]
fn aliasing_subarrays_and_search_indices() {
    for s in [
        "let a=new Uint8Array(8);let b=a.subarray(2,5);b.setFromHex('2a0000');b.length===3&&a[2]",
        "let a=new Uint8Array(4);a.subarray(-2).setFromBase64('Kg==');a[2]",
        "let b=new ArrayBuffer(2,{maxByteLength:43});let a=new Uint8Array(b);let t=a.subarray(1),w=a.subarray(1,2);b.resize(43);w.length===1&&t.length",
        "let a=new Uint8Array([42]);Object.is(a.indexOf(42,-0),0)&&Object.is(a.lastIndexOf(42,-0),0)&&42",
        "let a=new Uint8Array([1,2,1]);a.indexOf(1,-2)===2&&a.lastIndexOf(1,-2)===0&&a.lastIndexOf(1,-4)===-1&&42",
        "let a=new Uint8Array([42]);a.indexOf(42,{valueOf(){a.buffer.transfer();return 0}})===-1&&42",
        "let a=new Uint8Array(1);try{a.subarray({valueOf(){a.buffer.transfer();return 0}})}catch(e){e instanceof TypeError&&42}",
    ] {
        check(s)
    }
}

#[test]
fn typed_set_preserves_aliases_and_observable_order() {
    for s in [
        "let a=new Uint8Array([4,2,0]);a.set(a.subarray(0,2),1)===undefined&&a[1]*10+a[2]",
        "let a=new Uint8Array([0,4,2]);a.set(a.subarray(1));a[0]*10+a[1]",
        "let a=new Uint8Array(4);a.subarray(1).set(new Uint8Array([1,42]).subarray(1),2);a[3]",
        "let a=new Uint8Array(2);a.set('42');a[0]*10+a[1]",
        "let a=new Uint8Array(1);a.set([298],-0.9);a[0]",
        "let a=new Uint8Array(2);let i=0;a.set({get length(){i++;return {valueOf(){i++;return 1}}},get 0(){i++;return {valueOf(){i++;return 2}}}});i*10+a[0]",
        "let a=new Uint8Array(2);try{a.set([42,0n])}catch(e){e instanceof TypeError&&a[0]}",
        "let a=new Uint8Array(1);try{a.set({get length(){throw 42}},Infinity)}catch(e){e}",
        "let a=new Uint8Array(1);try{a.set({get length(){throw 1}},-1)}catch(e){e instanceof RangeError&&42}",
        "let a=new Uint8Array(1);try{a.set([],4294967296)}catch(e){e instanceof RangeError&&42}",
        "let a=new Uint8Array(1);a.buffer.transfer();try{a.set([],-1)}catch(e){e instanceof RangeError&&42}",
        "let a=new Uint8Array(1);a.buffer.transfer();try{a.set({get length(){throw 1}},Infinity)}catch(e){e instanceof TypeError&&42}",
        "let a=new Uint8Array(1);a.buffer.transfer();try{new Uint8Array(0).set(a,Infinity)}catch(e){e instanceof TypeError&&42}",
        "let a=new Uint8Array(2);let k=0;a.set({length:2,get 0(){a.buffer.transfer();return {valueOf(){k+=40}}},get 1(){k+=2}});k",
        "let b=new ArrayBuffer(1,{maxByteLength:2});let a=new Uint8Array(b);try{a.set({get length(){b.resize(2);return 2}})}catch(e){e instanceof RangeError&&42}",
        "let b=new ArrayBuffer(2,{maxByteLength:2});let a=new Uint8Array(b);a.set([{valueOf(){b.resize(0);return 1}},{valueOf(){b.resize(2);return 42}}]);a[0]===0&&a[1]",
        "let a=new Uint8Array(2);try{a.set({length:2,0:42,get 1(){throw 0}})}catch(e){a[0]}",
        "let a=new Uint8Array(1);let x=0;try{a.set.call({},{},{valueOf(){x++;return 0}})}catch(e){e instanceof TypeError&&x===0&&42}",
        "let a=new Uint8Array(1);a.set([42],{valueOf(){return 0}});a[0]",
    ] {
        check(s)
    }
}

#[test]
fn copy_within_revalidates_only_positive_transfers() {
    for s in [
        "let a=new Uint8Array([0,4,2]);a.copyWithin(0,-2)===a&&a[0]*10+a[1]",
        "let a=new Uint8Array([4,2,0]);a.copyWithin(-2,0,-1);a[1]*10+a[2]",
        "let a=new Uint8Array([0,4,2,0]);a.subarray(1).copyWithin(1,0);a[2]*10+a[3]",
        "let a=new Uint8Array([0,42]);let i=0;let f=()=>({valueOf(){return i++}});a.copyWithin(f(),f(),f());i===3&&a[0]",
        "let a=new Uint8Array(2);a.copyWithin(2,{valueOf(){a.buffer.transfer();return 0}})===a&&42",
        "let a=new Uint8Array(2);try{a.copyWithin(0,0,{valueOf(){a.buffer.transfer();return 1}})}catch(e){e instanceof TypeError&&42}",
        "let b=new ArrayBuffer(4,{maxByteLength:4});let a=new Uint8Array(b);a[1]=42;a.copyWithin(0,1,{valueOf(){b.resize(2);return 4}});a[0]",
        "let b=new ArrayBuffer(4,{maxByteLength:4});let a=new Uint8Array(b,0,4);try{a.copyWithin(0,1,{valueOf(){b.resize(2);return 4}})}catch(e){e instanceof TypeError&&42}",
        "let b=new ArrayBuffer(2,{maxByteLength:4});let a=new Uint8Array(b);a[1]=42;a.copyWithin({valueOf(){b.resize(4);return 2}},1);a[2]===0&&42",
        "let a=new Uint8Array(1);let i=0;a.buffer.transfer();try{a.copyWithin({valueOf(){i++}},0)}catch(e){e instanceof TypeError&&i===0&&42}",
    ] {
        check(s)
    }
}

#[test]
fn byte_movement_crosses_multiple_budget_slices() {
    for s in [
        "let a=new Uint8Array(8200);a[7]=4;a[4103]=2;a.copyWithin(1,0);a[8]*10+a[4104]",
        "let a=new Uint8Array(8200);a[4096]=4;a[8192]=2;a.copyWithin(0,1);a[4095]*10+a[8191]",
        "let a=new Uint8Array(8200);a[7]=4;a[4103]=2;a.subarray(1).set(a.subarray(0,-1));a[8]*10+a[4104]",
        "let a=new Uint8Array(8200);a[4096]=4;a[8192]=2;a.set(a.subarray(1));a[4095]*10+a[8191]",
        "let a=new Uint8Array(8200);let b=new Uint8Array(8201);a[0]=4;a[8199]=2;b.set(a,1);b[1]*10+b[8200]",
    ] {
        check(s)
    }
}

#[test]
fn bulk_calls_charge_each_additional_chunk() {
    use ruvex_engine::{Progress, Task, Value, compile_script};

    for operation in [
        "a.fill(42)",
        "a.copyWithin(0,0)",
        "a.set(a)",
        "a.set(new Uint8Array(n))",
    ] {
        let units = |n| {
            let script = format!("let n={n};let a=new Uint8Array(n);{operation};42");
            let program = compile_script(&script).unwrap();
            let mut task = Task::start(&program, 1 << 18).unwrap();
            let mut fuel = 500;
            assert_eq!(task.resume(&mut fuel), Progress::Done(Value::Number(42.)));
            500 - fuel
        };
        let first = units(1);
        for (n, extra) in [
            (4095, 0),
            (4096, 0),
            (4097, 1),
            (8192, 1),
            (8193, 2),
            (65536, 15),
            (65537, 16),
        ] {
            assert_eq!(units(n), first + extra, "{operation} with {n} bytes");
        }
    }
}

#[test]
fn private_batches_match_single_steps_at_every_budget_cut() {
    use ruvex_engine::{Progress, Task, Value, compile_script};
    for src in [
        "let a=new DataView(new ArrayBuffer(9));a.setFloat64(1,42,true);a.getFloat64(1,true)",
        "let a=new DataView(new ArrayBuffer(1));let r=0;try{a.setUint16(0,2)}catch(e){r=40}a.setInt8(0,2);r+a.getUint8(0)",
        "let a=new DataView(new ArrayBuffer(2)),n=0;a.setUint16({valueOf(){n++;return 0}},41);a.getUint16(0)+n",
        "let a=new Uint32Array(16389);a.subarray(1,-1).fill(14);a[0]+a[1]+a[16384]+a[16387]+a[16388]",
        "let a=new Uint8Array(65540);a[2]=40;a[65536]=2;a.copyWithin(1,0);a[3]+a[65537]",
        "let a=new Uint8Array(65540);a[2]=40;a[65536]=2;a.copyWithin(0,1);a[1]+a[65535]",
        "let a=new Uint8Array(65540);a[2]=40;a[65536]=2;a.subarray(1).set(a.subarray(0,-1));a[3]+a[65537]",
        "let a=new Float64Array(8193),b=new Float64Array(8193);a[0]=40;a[8192]=2;b.set(a);b[0]+b[8192]",
    ] {
        let program = compile_script(src).unwrap();
        let mut reference = Task::start(&program, 1 << 19).unwrap();
        for cut in 1..=500 {
            let mut task = Task::start(&program, 1 << 19).unwrap();
            let mut fuel = cut;
            let expected = reference.resume(&mut 1);
            assert_eq!(task.resume(&mut fuel), expected, "{src} at {cut}");
            assert_eq!(fuel, 0);
            if expected == Progress::Done(Value::Number(42.)) {
                break;
            }
            assert_eq!(expected, Progress::Paused);
            assert_eq!(task.position(), reference.position());
            task.collect().unwrap();
            assert_eq!(task.resume(&mut 500), Progress::Done(Value::Number(42.)));
            assert!(cut < 500);
        }
    }
}

#[test]
fn offset_fill_preserves_patterns_and_neighbors_across_chunks() {
    for src in [
        "let a=new Uint16Array(2053);a.subarray(1,2052).fill(0xabcd);a[0]===0&&a[1]===0xabcd&&a[2048]===0xabcd&&a[2049]===0xabcd&&a[2051]===0xabcd&&a[2052]===0?42:0",
        "let a=new Uint32Array(1029);a.subarray(1).fill(0xabcdef12,1,-1);a[1]===0&&a[2]===0xabcdef12&&a[1026]===0xabcdef12&&a[1027]===0xabcdef12&&a[1028]===0?42:0",
        "let a=new Float64Array(516);a.subarray(1,515).fill(-0);Object.is(a[0],0)&&Object.is(a[512],-0)&&Object.is(a[513],-0)&&Object.is(a[515],0)?42:0",
        "let a=new Float32Array(1028);a.subarray(1,1027).fill(NaN);a[0]===0&&Number.isNaN(a[1024])&&Number.isNaN(a[1025])&&a[1027]===0?42:0",
        "let a=new BigUint64Array(516);let n=0xfedcba9876543210n;a.subarray(1,515).fill(n);a[0]===0n&&a[1]===n&&a[513]===n&&a[514]===n&&a[515]===0n?42:0",
    ] {
        check(src);
    }
}

#[test]
fn byte_range_fill() {
    for s in [
        "let a=new Uint8Array(9);a.fill(298.4,-3,-1)===a&&a[5]===0&&a[8]===0?a[6]:0",
        "let b=new ArrayBuffer(6,{maxByteLength:10});let a=new Uint8Array(b);a.fill({valueOf(){b.resize(3);return 42}},-4);a[1]===0?a[2]:0",
        "let b=new ArrayBuffer(4,{maxByteLength:10});let a=new Uint8Array(b);a.fill(42,{valueOf(){b.resize(8);return 0}});a[3]+a[4]",
        "let a=new Uint8Array(4);try{a.fill(42,1,{valueOf(){a.buffer.transfer();return 0}})}catch(e){e instanceof TypeError?42:0}",
        "let n=0;let a=new Uint8Array(6);a.fill({valueOf(){n++;return 39}},{valueOf(){n++;return 1}},{valueOf(){n++;return 3}});n+a[1]",
        "let a=new Uint8Array(8200);a.subarray(1,8199).fill(-214);a[0]+a[8198]+a[8199]",
        "let a=new Uint8Array(3);a.fill(0);let r=a.setFromBase64('Kioq#',{lastChunkHandling:'strict'});r.read===4&&r.written===3?a[0]:0",
    ] {
        check(s)
    }
}

#[test]
fn binary_getters_follow_the_resolved_descriptor_and_live_receiver() {
    for source in [
        "let a=new Uint16Array(3),n=a.length;Object.defineProperty(a,'length',{configurable:true,get(){return 36}});n+=a.length;delete a.length;n+a.length",
        "let a=new Uint16Array(3),p=Object.getPrototypeOf(Uint16Array.prototype);let n=a.byteLength;Object.defineProperty(p,'byteLength',{get(){return 36}});n+a.byteLength",
        "let a=new Uint8Array(42);let p=new Proxy(a,{get(t,k){return Reflect.get(t,k,t)}});p.length",
        "let a=new Uint8Array(42),n=0;try{new Proxy(a,{}).length}catch(e){if(e instanceof TypeError)n=42}n",
        "let a=new Uint8Array(42),b=new DataView(a.buffer);let n=0;try{Reflect.get(a,'byteLength',b)}catch(e){if(e instanceof TypeError)n+=21}try{Reflect.get(b,'byteOffset',a)}catch(e){if(e instanceof TypeError)n+=21}n",
        "let b=new ArrayBuffer(8,{maxByteLength:16}),a=new Uint16Array(b,2,3);b.resize(1);let n=a.length+a.byteLength+a.byteOffset;b.resize(8);n===0&&a.buffer===b&&a.length===3&&a.byteOffset===2?42:0",
        "let b=new ArrayBuffer(8),a=new Uint16Array(b);b.transfer();b.detached&&a.buffer===b&&a.byteLength===0&&a.length===0?42:0",
    ] {
        check(source);
    }
}

#[test]
fn view_getters_revalidate_each_link_and_descriptor() {
    for source in [
        "let a=new Uint8Array(2),f=x=>x.length,n=f(a),p=Object.getPrototypeOf(a);Object.setPrototypeOf(a,{length:38});n+=f(a);Object.setPrototypeOf(a,p);n+f(a)",
        "let a=new Uint8Array(2),n=a.length,p=Object.getPrototypeOf(a);Object.defineProperty(p,'length',{get(){return this===a?40:0}});n+a.length",
        "let a=new Uint8Array(2),n=a.length;Object.setPrototypeOf(a,new Proxy({},{get(t,k,r){return r===a&&k==='length'?40:0}}));n+a.length",
        "let a=new Uint8Array(2),p=Object.getPrototypeOf(Uint8Array.prototype),d=Object.getOwnPropertyDescriptor(p,'length');Object.defineProperty(a,'length',{get:new Proxy(d.get,{apply(){return 42}})});a.length",
        "let a=new Uint8Array(2),p=Object.getPrototypeOf(Uint8Array.prototype),d=Object.getOwnPropertyDescriptor(p,'length');Object.defineProperty(a,'size',d);Object.defineProperty(p,'NaN',d);a.NaN===undefined&&a.size+40",
        "let a=new Uint8Array(2),p=Object.getPrototypeOf(Uint8Array.prototype),n=a.length;delete p.length;Object.defineProperty(p,'length',{get(){return 40}});n+a.length",
    ] {
        check(source);
    }
}

#[test]
fn view_methods_follow_materialization_shadowing_and_replacement() {
    for source in [
        "let a=new Uint8Array(2),f=a.fill;f===a.fill&&a.fill(21)[0]+a[1]",
        "let a=new Uint8Array(2),f=a.fill;a.fill=()=>40;let x=a.fill();delete a.fill;a.fill===f&&x+a.length",
        "let a=new Uint8Array(2),p=Object.getPrototypeOf(Uint8Array.prototype),f=a.fill;p.fill=()=>42;a.fill()",
        "let a=new Uint8Array(2),p={n:1};Object.setPrototypeOf(a,p);let n=a.n;p.n=41;n+a.n",
        "let a=new Uint8Array(2);Object.setPrototypeOf(a,new Proxy({n:0},{get(){return 42}}));a.n",
        "let a=new Uint8Array(2);Object.setPrototypeOf(a,{NaN:1,n:42});a.NaN===undefined&&a.n",
    ] {
        check(source);
    }
}

#[test]
fn view_hints_recheck_names_at_shared_read_and_call_sites() {
    for source in [
        "function read(a){return a.n}let a=new Uint8Array(1),b=new Uint8Array(1);Object.setPrototypeOf(a,{x:0,n:20});Object.setPrototypeOf(b,{n:22,x:0});read(a)+read(b)",
        "function run(a){return a.f()}let a=new Uint8Array(1),p={x:0,f(){return 20}};Object.setPrototypeOf(a,p);let x=run(a);delete p.f;p.g=()=>0;p.f=()=>22;x+run(a)",
        "function read(a){return a.length}let a=new Uint8Array(20);let x=read(a);Object.defineProperty(a,'length',{get(){return 22}});x+read(a)",
    ] {
        check(source);
    }
}

#[test]
fn view_accessors_recheck_bounds_after_resize() {
    for key in ["byteLength", "byteOffset"] {
        for args in ["2", "2,1"] {
            check(&format!(
                "let b=new ArrayBuffer(3,{{maxByteLength:4}}),v=new DataView(b,{args});b.resize(1);let ok=false;try{{v.{key}}}catch(e){{ok=e instanceof TypeError}}b.resize(3);ok&&v.byteLength===1&&v.byteOffset===2&&42"
            ));
        }
    }
}

#[test]
fn data_view_rechecks_bounds_after_observable_conversions() {
    for source in [
        "let b=new ArrayBuffer(4,{maxByteLength:8}),v=new DataView(b,2);b.resize(2);if(v.byteLength!==0||v.byteOffset!==2)throw 1;try{v.getUint8(0);throw 1}catch(e){if(!(e instanceof RangeError))throw 1}b.resize(8);if(v.byteLength!==6)throw 1;42",
        "let b=new ArrayBuffer(4,{maxByteLength:8}),v=new DataView(b,2,0);b.resize(1);try{v.byteOffset;throw 1}catch(e){if(!(e instanceof TypeError))throw 1}b.resize(8);if(v.byteLength!==0||v.byteOffset!==2)throw 1;42",
        "let b=new ArrayBuffer(8),v=new DataView(b);b.transfer();let n=0;try{v.setUint8({valueOf(){n++;return 0}},{valueOf(){n++;return 1}});throw 1}catch(e){if(!(e instanceof TypeError))throw 1}if(n!==2)throw 1;42",
        "let b=new ArrayBuffer(8,{maxByteLength:16}),v=new DataView(b,4,4);b.resize(1);v.setUint8(0,{valueOf(){b.resize(8);return 42}});if(v.getUint8(0)!==42)throw 1;42",
        "let b=new ArrayBuffer(8,{maxByteLength:16});let t=new Proxy(function(){},{get(){b.resize(2);return {}}});try{Reflect.construct(DataView,[b,4,1],t);throw 1}catch(e){if(!(e instanceof RangeError))throw e};42",
        "let b=new ArrayBuffer(8,{maxByteLength:16});let t=new Proxy(function(){},{get(){b.transfer();return {}}});try{Reflect.construct(DataView,[b,4,1],t);throw 1}catch(e){if(!(e instanceof TypeError))throw e};42",
        "let b=new ArrayBuffer(8,{maxByteLength:16}),v=new DataView(b,2);b.resize(1);if(v.buffer!==b||!ArrayBuffer.isView(v))throw 1;42",
        "let b=new ArrayBuffer(8,{maxByteLength:16}),v=new DataView(b,2);b.transfer();if(v.buffer!==b||!ArrayBuffer.isView(v))throw 1;42",
        "let b=new ArrayBuffer(8,{maxByteLength:16}),v=new DataView(b,2);b.resize(1);try{v.getUint8(-1);throw 1}catch(e){if(!(e instanceof RangeError))throw e};42",
        "let b=new ArrayBuffer(8,{maxByteLength:16}),v=new DataView(b,2);b.resize(1);try{v.getUint8(1e10);throw 1}catch(e){if(!(e instanceof TypeError))throw e};42",
        "let b=new ArrayBuffer(8,{maxByteLength:16}),v=new DataView(b,2);b.resize(1);let d=Object.getOwnPropertyDescriptor(DataView.prototype,'byteLength');try{d.get.call(v);throw 1}catch(e){if(!(e instanceof TypeError))throw e};42",
        "let b=new ArrayBuffer(8),v=new DataView(b);b.transfer();try{v.setBigInt64(1,{valueOf(){throw 42}});throw 1}catch(e){if(e!==42)throw e};42",
        "let b=new ArrayBuffer(4,{maxByteLength:8}),v=new DataView(b,2);b.transfer();try{v.byteLength;throw 1}catch(e){if(!(e instanceof TypeError))throw e}42",
        "let b=new ArrayBuffer(4,{maxByteLength:8}),v=new DataView(b,2,2);b.transfer();try{v.byteLength;throw 1}catch(e){if(!(e instanceof TypeError))throw e}42",
        "let b=new ArrayBuffer(4,{maxByteLength:8}),v=new DataView(b,2);b.transfer();try{v.byteOffset;throw 1}catch(e){if(!(e instanceof TypeError))throw e}42",
        "let b=new ArrayBuffer(4,{maxByteLength:8}),v=new DataView(b,2,2);b.transfer();try{v.byteOffset;throw 1}catch(e){if(!(e instanceof TypeError))throw e}42",
    ] {
        check(source);
    }
}

#[test]
fn prevent_extensions_distinguishes_fixed_shared_views_from_tracking_views() {
    for source in [
        "let b=new SharedArrayBuffer(8,{maxByteLength:16}),v=new Uint16Array(b,2,3);if(!Reflect.preventExtensions(v)||Object.isExtensible(v))throw 1;b.grow(16);v[2]=42;v.length===3&&v[2]",
        "let b=new SharedArrayBuffer(4,{maxByteLength:8}),v=new Uint8Array(b,1);if(Reflect.preventExtensions(v)||!Object.isExtensible(v))throw 1;b.grow(8);v.length===7&&42",
        "let b=new ArrayBuffer(4,{maxByteLength:8}),v=new Uint8Array(b,1,1);if(Reflect.preventExtensions(v))throw 1;try{Object.preventExtensions(v);throw 1}catch(e){if(!(e instanceof TypeError))throw e}Object.isExtensible(v)&&42",
        "let b=new SharedArrayBuffer(4,{maxByteLength:8}),v=new Uint8Array(b,1,0);Object.freeze(v);b.grow(8);Object.isFrozen(v)&&v.length===0&&42",
    ] {
        check(source);
    }
}

#[test]
fn data_view_getters_recover_after_repeated_boundary_crossings() {
    check(
        r#"let b=new ArrayBuffer(4,{maxByteLength:5}),v=new DataView(b,1),w=new DataView(b,1,2);let n=0;for(let size of [5,3,2,1,0,3,5]){b.resize(size);for(let d of [v,w]){for(let k of ['byteLength','byteOffset']){let bad=size<(d===v?1:3);try{let x=d[k];if(bad||x!==(k==='byteOffset'?1:d===v?size-1:2))throw 1}catch(e){if(!bad||!(e instanceof TypeError))throw e}n++}}};n===28&&42"#,
    );
}

#[test]
fn detached_data_view_getters_reject_both_length_modes() {
    check(
        r#"let b=new ArrayBuffer(4),v=new DataView(b,1),w=new DataView(b,1,2);b.transfer();let n=0;for(let d of [v,w])for(let k of ['byteLength','byteOffset']){try{d[k];throw 1}catch(e){if(e instanceof TypeError)n++}};n===4&&42"#,
    );
}

#[test]
fn super_indexed_writes_distinguish_target_and_receiver() {
    for src in [
        "let t=new Uint8Array(1),p={__proto__:t,f(){'use strict';super[1]=v}},n=0,v={valueOf(){n++;return 2}};p.f.call(t);n===1&&42",
        "let t=new Uint8Array(1),p={__proto__:Object.create(t),f(){'use strict';super[-1]=v}},n=0,v={valueOf(){n++;return 2}};p.f.call(t);n===1&&42",
        "let t=new Uint8Array(1),p={__proto__:t,f(){'use strict';super[-1]=Symbol()}};p.f();!Object.hasOwn(p,'-1')&&42",
        "let t=new BigInt64Array(1),p={__proto__:t,f(){super[99]=1}},n=0;try{p.f.call(t)}catch(e){if(e instanceof TypeError)n=42};n",
        "let t=new Uint8Array(1),p={__proto__:t,f(){super[0]=42}};p.f.call(t);t[0]",
        "let t=new Uint8Array(1),p={__proto__:t,f(){super[1]=42}};p.f.call(null);42",
        "let t=new Uint8Array(1),p={f(){'use strict';super[1]=v}},n=0,v={valueOf(){n++;return 2}};try{p.f.call(t)}catch(e){if(e instanceof TypeError)n+=42};n",
        "let t=new Uint8Array(1),p={f(){super[1]=v}},n=42,v={valueOf(){n++;return 2}};p.f.call(t);n",
        "let t=new Uint8Array(1),p={__proto__:t,f(){super[-1]=v}},n=0,v={valueOf(){n++;return 2}};p.f.call(t);n===1&&42",
        "let t=new Uint8Array(1),k='0',valid=k==='0'||k==='01',log='',v={valueOf(){log+='v';return 2}},p={__proto__:t,f(){super[k]=v},g(){return super[k]!==undefined}},q=new Proxy(p,{getOwnPropertyDescriptor(){log+='g'},defineProperty(){log+='d';return true}});p.f();log===\"\"&&Object.hasOwn(p,k)===valid&&42",
        "let t=new Uint8Array(1),k='1',valid=k==='0'||k==='01',log='',v={valueOf(){log+='v';return 2}},p={__proto__:t,f(){super[k]=v},g(){return super[k]!==undefined}},q=new Proxy(p,{getOwnPropertyDescriptor(){log+='g'},defineProperty(){log+='d';return true}});p.f();log===\"\"&&Object.hasOwn(p,k)===valid&&42",
        "let t=new Uint8Array(1),k='-0',valid=k==='0'||k==='01',log='',v={valueOf(){log+='v';return 2}},p={__proto__:t,f(){super[k]=v},g(){return super[k]!==undefined}},q=new Proxy(p,{getOwnPropertyDescriptor(){log+='g'},defineProperty(){log+='d';return true}});p.f();log===\"\"&&Object.hasOwn(p,k)===valid&&42",
        "let t=new Uint8Array(1),k='NaN',valid=k==='0'||k==='01',log='',v={valueOf(){log+='v';return 2}},p={__proto__:t,f(){super[k]=v},g(){return super[k]!==undefined}},q=new Proxy(p,{getOwnPropertyDescriptor(){log+='g'},defineProperty(){log+='d';return true}});p.f();log===\"\"&&Object.hasOwn(p,k)===valid&&42",
        "let t=new Uint8Array(1),k='01',valid=k==='0'||k==='01',log='',v={valueOf(){log+='v';return 2}},p={__proto__:t,f(){super[k]=v},g(){return super[k]!==undefined}},q=new Proxy(p,{getOwnPropertyDescriptor(){log+='g'},defineProperty(){log+='d';return true}});p.f();log===\"\"&&Object.hasOwn(p,k)===valid&&42",
        "let b=new ArrayBuffer(1,{maxByteLength:4}),t=new Uint8Array(b),p={__proto__:t,f(){super[1]={valueOf(){b.resize(2);return 42}}}};p.f.call(t);t[1]",
        "let t=new Uint8Array(1),p={f(){super[0]=42}};p.f.call(t);t[0]",
    ] {
        check(src);
    }
}

#[test]
fn typed_spread_before_symbol_lookup() {
    for ctor in [
        "Int8Array",
        "Uint8Array",
        "Uint8ClampedArray",
        "Int16Array",
        "Uint16Array",
        "Int32Array",
        "Uint32Array",
        "Float16Array",
        "Float32Array",
        "Float64Array",
        "BigInt64Array",
        "BigUint64Array",
    ] {
        let n = if ctor.starts_with("Big") { "42n" } else { "42" };
        check(&format!(
            "let a=new {ctor}(1);a[0]={n};[...a][0]==={n}&&((x)=>x)(...a)==={n}&&42"
        ));
    }
}
