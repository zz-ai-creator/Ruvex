"""Cross-check byte order, coercions, view bounds and unshared ownership."""

import struct


def corpus():
    rows = []
    for i, x in enumerate((-1, 128, -32769, 65535, -2147483649, 4294967297, 42, 0)):
        n = i + 42
        j = i + 1
        u = x & 0xffffffff
        f = x * 1.25
        bits = int.from_bytes(struct.pack(">d", f), "big")
        single = int.from_bytes(struct.pack(">f", f), "big")
        swapped = int.from_bytes(u.to_bytes(4, "big"), "little")
        base = f"let a=new ArrayBuffer({n}),d=new DataView(a,{j});"
        grow = f"let a=new ArrayBuffer({n},{{maxByteLength:80}}),d=new DataView(a,{j});"
        tests = [
            base + f"ArrayBuffer.isView(d)&&!ArrayBuffer.isView(a)&&d.byteOffset==={j}&&d.byteLength===41",
            base + f"d.setInt8(1,{x});d.getUint8(1)==={x&255}&&d.getInt8(1)==={(x+128)%256-128}",
            base + f"d.setUint16(3,{x},true);d.getInt16(3,true)==={(x+32768)%65536-32768}&&d.getUint8(4)==={(x>>8)&255}",
            base + f"d.setInt32(1,{x},true);d.getUint32(1)==={swapped}&&d.getInt32(1,true)==={(x+2**31)%2**32-2**31}",
            base + f"d.setFloat32(5,{f});d.getUint32(5)==={single}",
            base + f"d.setFloat64(3,{f},true);d.getBigUint64(3,true)==={bits}n",
            base + f"d.setBigInt64(7,{x}n);d.getBigUint64(7)==={x%2**64}n",
            base + f"d.setBigUint64(1,{2**64+x}n,true);d.getBigInt64(1,true)==={x}n",
            base + f"d.setUint8(40,{n});let b=a.slice(-1);d.setUint8(40,0);new DataView(b).getUint8(0)==={n}",
            base + f"let k=0;try{{d.setInt32(38,{{valueOf(){{k++;return {x}}}}})}}catch(e){{if(e instanceof RangeError)k++}}k===2&&d.getUint8(38)===0",
            base + f"let k=0;try{{d.setBigUint64({i},{x})}}catch(e){{if(e instanceof TypeError)k++}}k===1",
            grow + f"let w=new DataView(a,{j},2);a.resize(80);w.byteLength===2&&d.byteLength==={80-j}",
            grow + f"d.setUint8(40,{n});a.resize({j});a.resize({n});d.getUint8(40)===0",
            grow + f"d.setUint8(2,{n});let b=a.transfer(80);a.detached&&b.resizable&&d.buffer===a&&new DataView(b).getUint8({j+2})==={n}",
            grow + f"let b=a.transferToFixedLength({j});a.detached&&!b.resizable&&b.byteLength==={j}",
            grow + f"d.setInt32(41,{{valueOf(){{a.resize(80);return {x}}}}});d.getUint32(41)==={u}",
        ]
        rows.extend((f"{test}?{n}:-1", str(n)) for test in tests)
    return rows
