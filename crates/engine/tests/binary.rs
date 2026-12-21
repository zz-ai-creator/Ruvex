#[path = "support/stepped.rs"]
mod stepped;
use stepped::check;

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

    for operation in ["a.copyWithin(0,0)", "a.set(a)", "a.set(new Uint8Array(n))"] {
        let units = |n| {
            let script = format!("let n={n};let a=new Uint8Array(n);{operation};42");
            let program = compile_script(&script).unwrap();
            let mut task = Task::start(&program, 1 << 18).unwrap();
            let mut fuel = 500;
            assert_eq!(task.resume(&mut fuel), Progress::Done(Value::Number(42.)));
            500 - fuel
        };
        let first = units(1);
        for (n, extra) in [(4095, 0), (4096, 0), (4097, 1), (8192, 1), (8193, 2)] {
            assert_eq!(units(n), first + extra, "{operation} with {n} bytes");
        }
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
fn view_accessors_recheck_bounds_after_resize() {
    for key in ["byteLength", "byteOffset"] {
        for args in ["2", "2,1"] {
            check(&format!(
                "let b=new ArrayBuffer(3,{{maxByteLength:4}}),v=new DataView(b,{args});b.resize(1);let ok=false;try{{v.{key}}}catch(e){{ok=e instanceof TypeError}}b.resize(3);ok&&v.byteLength===1&&v.byteOffset===2&&42"
            ));
        }
    }
}
