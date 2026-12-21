"""Direct numeric keys, negative zero, ordinary names and observable writes."""


def corpus():
    rows = []
    for name in (
        "Int8", "Uint8", "Uint8Clamped", "Int16", "Uint16", "Int32", "Uint32",
        "Float16", "Float32", "Float64", "BigInt64", "BigUint64",
    ):
        suffix = "n" if name.startswith("Big") else ""
        prefix = f"let T={name}Array,a=new T(4);"
        for expr, value in [
            ("let k=1;a[k]=21@;Number(a[k]+a[1])", 42),
            ("let k=-0;a[k]=33@;Number(a[0])", 33),
            ("a['02']=1;a[2]=11@;a['02']+Number(a[2])", 12),
            ("let n=0;for(let i=0;i<4;i++){a[i]=17@;n+=Number(a[i])}n", 68),
            ("a[0]=4@;let b=new T(a.buffer);b[0]=6@;Number(a[0])", 6),
            ("let n=0;a[1]={valueOf(){n++;return 16@}};Number(a[1])+n", 17),
            ("a[3]=39@;let v=a[3];a[3]=0@;Number(v)", 39),
            ("a[1]=9@;Number(Object.getOwnPropertyDescriptor(a,'1').value)", 9),
            ("a[2]=8@;let b=a.subarray(2);b[0]=19@;Number(a[2])", 19),
            ("a[1]=7@;let b=new T(a);a[1]=8@;Number(b[1])", 7),
        ]:
            rows.append((prefix + expr.replace("@", suffix), str(value)))
    rows.extend([
        ("let x=new Uint8Array(2);x[0]=-1;Number(x[0])", "255"),
        ("let x=new Int32Array(2);x[0]=4294967298;Number(x[0])", "2"),
        ("let x=new Uint8ClampedArray(2);x[1]=242.5;x[1]", "242"),
        ("let x=new Float32Array(2);x[1]=-0;Object.is(x[1],-0)?7:0", "7"),
        ("let x=new BigInt64Array(2);x[1]=(1n<<128n)-42n;Number(x[1])", "-42"),
        ("let x=new BigUint64Array(2);x[1]=-42n;Number(x[1]&255n)", "214"),
        ("let x=new DataView(new ArrayBuffer(1));x[0]=9;x[0]+x.getUint8(0)", "9"),
        ("let x=new Uint16Array(1);x[0]=16;let r=0;let p=new Proxy(x,{get(t,k){r++;return t[k]}});Number(p[0])+r", "17"),
    ])
    return rows
