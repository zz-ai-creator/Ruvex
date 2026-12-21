"""Element families, byte offsets, copies, callbacks and numeric domains."""


def corpus():
    rows = []
    for name, size in [
        ("Int8", 1), ("Uint8", 1), ("Uint8Clamped", 1),
        ("Int16", 2), ("Uint16", 2), ("Int32", 4), ("Uint32", 4),
        ("Float16", 2), ("Float32", 4), ("Float64", 8),
        ("BigInt64", 8), ("BigUint64", 8),
    ]:
        suffix = "n" if name.startswith("Big") else ""
        prefix = f"let T={name}Array;"
        for source, expected in [
            ("new T(7).byteLength", 7 * size),
            ("let b=new ArrayBuffer(4*T.BYTES_PER_ELEMENT);let a=new T(b,T.BYTES_PER_ELEMENT);a[1]=73@;Number(new T(b)[2])", 73),
            ("let a=new T([9@,8@,3@]);a.set(a.subarray(0,2),1);Number(a[2])", 8),
            ("Number(T.of(4@,9@,7@).sort()[1])", 7),
            ("Number(T.from([3@,8@],(x,i)=>i?x+7@:x)[1])", 15),
            ("Number(new T([1@,2@,3@]).map(x=>x+x).filter(x=>x>2@)[0])", 4),
            ("let a=new T([8@,3@,6@]);let b=a.slice(1);a.fill(0@);Number(b[0])", 3),
            ("let a=new T([2@,4@,8@]);let b=a.with(-2,7@);Number(b[1]+a[1])", 11),
            ("let a=new T([2@,5@,3@]);Number(a.toReversed().reduce((x,y)=>x*2@+y))", 24),
            ("Number(new T({length:3,0:7@,1:11@,2:9@}).findLast(x=>x>8@))", 9),
        ]:
            rows.append((prefix + source.replace("@", suffix), str(expected)))
    rows.extend([
        ("new Uint8ClampedArray([254.5])[0]", "254"),
        ("new Uint8ClampedArray([17.5])[0]", "18"),
        ("new Int8Array([250])[0]", "-6"),
        ("new Uint32Array([-1])[0]===4294967295?1:0", "1"),
        ("new Float16Array([2049])[0]", "2048"),
        ("Object.is(new Float64Array([-0])[0],-0)?1:0", "1"),
        ("new BigInt64Array([18446744073709551615n])[0]===-1n?1:0", "1"),
        ("new BigUint64Array([-2n])[0]===18446744073709551614n?1:0", "1"),
    ])
    return rows
