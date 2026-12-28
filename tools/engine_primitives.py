"""Supplemental primitive operations. Keep the original scorecard independent."""
from engine_types import TRIPS


def operations():
    obj = "let o={x:1,y:2};"
    text = 'let t="a😀z";'
    for name, setup, body, answer in (
        ("number-and", "", "s+=i&7", 112),
        ("number-or", "", "s+=i|3", 544),
        ("number-shift", "", "s+=i<<2", 1984),
        ("number-unsigned", "", "s+=(-i)>>>31", 31),
        ("number-int32", "", "s+=(i+0.75)|0", 496),
        ("number-power", "", "s+=i**2", 10416),
        ("number-negate", "", "s+=-i", -496),
        ("number-signed-zero", "", "s+=Object.is(i&1?-0:0,-0)?1:0", 16),
        ("number-nan", "", "s+=Number.isNaN(i/i)?1:0", 1),
        ("number-mixed", "", "s+=i+(i&1?0.5:1)", 520),
        ("boolean-or", "", "s+=i<8||i>=24?1:0", 16),
        ("boolean-cast", "", "s+=Boolean(i&3)?1:0", 24),
        ("boolean-number", "", "s+=+(i<8)", 8),
        ("undefined-type", "let a=[0,undefined];", 's+=typeof a[i&1]==="undefined"?1:0', 16),
        ("undefined-default", "let a=[0,undefined];", "s+=a[i&1]??3", 48),
        ("undefined-optional", "let a=[{x:2},undefined];", "s+=a[i&1]?.x??1", 48),
        ("null-default", "let a=[false,null];", "s+=a[i&1]??3", 48),
        ("null-loose", "let a=[0,null,undefined,false];", "s+=a[i&3]==null?1:0", 16),
        ("null-number", "let a=[null,2];", "s+=+a[i&1]", 32),
        ("bigint-sub", "let x=32n;", "x-=1n;s+=Number(x)", 496),
        ("bigint-shift", "let x=1n;", "x<<=1n;s+=Number(x&7n)", 6),
        ("bigint-rem", "let x=0n;", "s+=Number(x++%5n)", 61),
        ("bigint-convert", "", "s+=Number(BigInt(i))", 496),
        ("bigint-compare", "let x=0n;", "s+=x++<16?1:0", 16),
        ("symbol-write", "let o={},k=Symbol();", "o[k]=i;s+=o[k]", 496),
        ("symbol-registry", 'let k=Symbol.for("a");', 's+=Symbol.for(i&1?"a":"b")===k?1:0', 16),
        ("symbol-description", 'let k=Symbol("key");', "s+=k.description.length", 96),
        ("string-utf16", text, "s+=t.charCodeAt(i&3)", 899264),
        ("string-point", text, "s+=t.codePointAt(i&1)", 2057744),
        ("string-compare", text, 's+=t[i&3]<"z"?1:0', 8),
        ("string-from-code", "", "s+=String.fromCharCode(65+i).length", 32),
        ("string-numeric", 'let a=["1","2","3","4"];', "s+=+a[i&3]", 80),
        ("string-format", "", "s+=String(i).length", 54),
        ("array-hole", "let a=[1,,3,,];", "s+=a[i&3]??2", 64),
        ("array-outside", "let a=[1,2];", "s+=a[i&3]??0", 24),
        ("array-grow", "let a=[];", "a[i]=i;s+=a.length", 528),
        ("array-mixed", 'let a=[1,"2",true,null];', "s+=+a[i&3]", 32),
        ("array-typed", "let a=new Uint32Array(4);", "a[i&3]=i;s+=a[i&3]", 496),
        ("object-miss", obj, "s+=o.z??2", 64),
        ("object-has", obj, 's+=(i&1?"x":"z") in o?1:0', 16),
        ("object-own", obj, 's+=Object.hasOwn(o,i&1?"x":"z")?1:0', 16),
        ("object-delete", obj, "o.z=i;s+=delete o.z?1:0", 32),
        ("object-polymorphic", "let a=[{x:1},{a:0,x:2},{b:1,c:2,x:3},{x:4,d:1}];", "s+=a[i&3].x", 80),
        ("object-getter", "let o={get x(){return 3}};", "s+=o.x", 96),
        ("object-setter", "let o={set x(n){this.y=n}};", "o.x=i;s+=o.y", 496),
        ("function-method", "let o={x:1,f(n){return n+this.x}};", "s+=o.f(i)", 528),
        ("function-captured", "let x=1;let f=n=>n+x;", "s+=f(i)", 528),
        ("function-indirect", "let a=[n=>n+1,n=>n-1];", "s+=a[i&1](i)", 496),
    ):
        yield name, ("(function(){let s=0;" + setup +
                     f"for(let i=0;i<{TRIPS};i++){{{body}}}return s}})()"), answer

def division_diagnostics():
    """Exercise single and multi-limb paths without a Number conversion in the loop."""
    for name, start, divisor in (
        ("small", 7, 5),
        ("mask", (1 << 96) + 13, 16),
        ("wide", (1 << 127) + 7, 1009),
        ("multi", (1 << 95) + 7, (1 << 64) + 1),
        ("negative", -(1 << 80) - 5, -7),
    ):
        for operation, symbol in (("rem", "%"), ("div", "/")):
            def value(x):
                quotient = abs(x) // abs(divisor)
                if (x < 0) != (divisor < 0):
                    quotient = -quotient
                return quotient if symbol == "/" else x - divisor * quotient

            total = sum(value(start + i) for i in range(TRIPS))
            source = (f"(function(){{let x={start}n,d={divisor}n,s=0n;"
                      f"for(let i=0;i<{TRIPS};i++){{s+=x{symbol}d;x++}}"
                      f"return s==={total}n?1:0}})()")
            yield f"bigint-{operation}-{name}", source, 1


def conversion_diagnostics():
    """Separate conversion, identity and call costs with observable results."""
    for name, setup, body, answer in (
        ("number-call", "", "s+=Number(i)", 496),
        ("bigint-call", "let x=1n;", "s+=BigInt(x)===x?1:0", 32),
        ("from-small", "", "s+=BigInt(i)<16n?1:0", 16),
        ("from-negative", "", "s+=BigInt(-i)<-15n?1:0", 16),
        ("from-wide", "let x=2**80;", "s+=BigInt(x+i)===(1n<<80n)?1:0", 32),
        ("to-small", "let a=[1n,2n,3n,4n];", "s+=Number(a[i&3])", 80),
        ("to-signed", "let a=[-1n,2n,-3n,4n];", "s+=Number(a[i&3])", 16),
        ("to-two-limbs", "let a=[4294967297n,4294967298n];", "s+=Number(a[i&1])-4294967296", 48),
        ("to-rounded", "let a=[9007199254740993n,9007199254740995n];", "s+=Number(a[i&1])-9007199254740992", 64),
        ("to-wide", "let x=1n<<100n,a=[x+1n,x-1n],y=2**100;", "s+=Number(a[i&1])===y?1:0", 32),
    ):
        yield "convert-" + name, ("(function(){let s=0;" + setup +
                                   f"for(let i=0;i<{TRIPS};i++){{{body}}}return s}})()"), answer
