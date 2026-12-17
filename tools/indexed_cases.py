"""Byte arrays, virtual keys, polymorphic construction and conversion order."""


def corpus():
    rows = []
    ordinary = ["00", "01", "+1", "1.0", "-0.0", " 1", "1e1", "1 "]
    invalid = ["-0", "NaN", "Infinity", "-1", "0.5", "1e+21", "-Infinity", "4294967295"]
    for i, (name, blocked) in enumerate(zip(ordinary, invalid, strict=True)):
        n = 42 + i
        j = i + 1
        x = n + 256 * (i - 4)
        start = f"let a=new Uint8Array({n});"
        grow = f"let b=new ArrayBuffer({n},{{maxByteLength:80}}),a=new Uint8Array(b,{j});"
        tests = [
            start + f"a.length===a.byteLength&&a.byteOffset===0&&a.buffer.byteLength==={n}&&ArrayBuffer.isView(a)",
            start + f"a[{j}]={x};let d=Object.getOwnPropertyDescriptor(a,'{j}');d.writable&&d.enumerable&&d.configurable&&!delete a[{j}]&&d.value==={n}",
            start + f"a['{name}']={n};Object.keys(a)[{n}]==='{name}'&&a['{name}']==={n}",
            start + f"let p={{}};p['{blocked}']=42;p['{name}']=1;Object.setPrototypeOf(a,p);!('{blocked}' in a)&&a['{blocked}']===undefined&&a['{name}']===1",
            start + f"let k=0;a['{blocked}']={{valueOf(){{k++;return {n}}}}};k===1&&a[0]===0",
            start + f"let ok=false;try{{Object.defineProperty(a,'{j}',{{writable:false}})}}catch(e){{ok=e instanceof TypeError}}ok&&a[{j}]===0",
            start + f"Object.defineProperty(a,'{j}',{{value:{{valueOf(){{return {x}}}}}}});a[{j}]==={n}",
            start + f"let d=new DataView(a.buffer);d.setUint8({j},{x});a[{j}]==={n}",
            grow + f"b.resize(80);a.length==={80-j}&&a.buffer===b",
            grow + f"let c=new Uint8Array(b,{j},2);b.resize({j});c.byteOffset===0&&c.length===0&&a.byteOffset==={j}",
            grow + f"a[41]={{valueOf(){{b.resize(80);return {n}}}}};a[41]==={n}",
            grow + f"a[0]={n};let c=new Uint8Array(a);a[0]=0;c.buffer!==b&&c[0]==={n}",
            grow + f"a[0]={n};let c=b.transfer();a.length===0&&a.buffer===b&&new Uint8Array(c)[{j}]==={n}",
            f"let a=[{{valueOf(){{a[1]=0;return 1}}}},{n}];new Uint8Array(a)[1]==={n}",
            f"let a={{length:2,0:{{valueOf(){{a[1]={n};return 1}}}},1:0}};new Uint8Array(a)[1]==={n}",
            f"let a=[0,0];Object.defineProperty(a,'0',{{get(){{a.length=0;return {n}}}}});let c=new Uint8Array(a);c.length===1&&c[0]==={n}",
        ]
        rows.extend((f"{test}?{n}:-1", str(n)) for test in tests)
    return rows
