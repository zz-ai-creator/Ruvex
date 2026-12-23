"""Fixed-trip JS workloads. Each result includes setup and checksum costs."""

import engine_matrix

TRIPS = 32


def typed_operations(*_):
    a = "let a=[1,2,3,4];"
    o = "let o={x:1,y:2};"
    t = 'let t="abcd";'
    for name, setup, body, expected in (
        ("control-loop", "", "s=i", 31),
        ("control-index", "", "s+=(i&3)+1", 80),
        ("control-local", "let x=1;", "s+=x", 32),
        ("number-add", "", "s+=i", 496),
        ("number-sub", "", "s-=i", -496),
        ("number-mul", "", "s+=i*i", 10416),
        ("number-div", "", "s+=i/2", 248),
        ("number-rem", "", "s+=i%5", 61),
        ("number-xor", "", "s+=i^3", 496),
        ("number-float", "", "s+=i*1.5", 744),
        ("number-lt", "", "s+=i<16?1:0", 16),
        ("string-length", t, "s+=t.length", 128),
        ("string-index", t, 's+=t[i&3]==="a"?1:0', 8),
        ("string-code", t, "s+=t.charCodeAt(i&3)", 3152),
        ("string-slice", t, "s+=t.slice(i&3).length", 80),
        ("string-concat", t, 't+="a";s+=t.length', 656),
        ("array-length", a, "s+=a.length", 128),
        ("array-read", a, "s+=a[i&3]", 80),
        ("array-write", a, "a[i&3]=i;s+=a[i&3]", 496),
        ("array-stack", a, "a.push(i);s+=a.pop()", 496),
        ("array-create", "", "let a=[i,2];s+=a[0]", 496),
        ("object-read", o, "s+=o.x", 32),
        ("object-write", o, "o.x=i;s+=o.x", 496),
        ("object-key", o, 's+=o[i&1?"x":"y"]', 48),
        ("object-inherit", o+"let p=Object.create(o);", "s+=p.x", 32),
        ("object-create", "", "let o={x:i,y:2};s+=o.x", 496),
        ("boolean-not", "let b=false;", "b=!b;s+=b?1:0", 16),
        ("boolean-and", "", "s+=(i<24&&i>7)?1:0", 16),
        ("bigint-add", "let b=0n;", "b+=1n;s+=b<17n?1:0", 16),
        ("bigint-mul", "let b=1n;", "b*=2n;s+=b<65536n?1:0", 15),
        ("symbol-key", "let k=Symbol(),o={};o[k]=1;", "s+=o[k]", 32),
        ("symbol-create", "let k=Symbol();", "let v=Symbol();s+=k!==v?1:0;k=v", 32),
        ("null-equal", "let x=null;", "s+=x===null?1:0", 32),
        ("undefined-equal", "let x;", "s+=x===undefined?1:0", 32),
        ("function-inline", "", "s+=i+1", 528),
        ("function-call", "function f(x){return x+1}", "s+=f(i)", 528),
    ):
        yield name, (
            "(function(){let s=0;" + setup
            + f"for(let i=0;i<{TRIPS};i++){{{body}}}return s}})()"
        ), expected


def array_diagnostics(*_):
    yield from (case for case in typed_operations() if case[0].startswith("array-"))
    a = "let a=[1,2,3,4];"
    for name, setup, body, expected in (
        ("array-method", a+"let f=a.pop;", "s+=a.pop===f?1:0", 32),
        ("array-push", a, "s+=a.push(i)", 656),
        ("array-pop", "let a=[" + ",".join(map(str, range(32))) + "];", "s+=a.pop()", 496),
    ):
        yield name, (
            "(function(){let s=0;" + setup
            + f"for(let i=0;i<{TRIPS};i++){{{body}}}return s}})()"
        ), expected


if __name__ == "__main__":
    engine_matrix.main(typed_operations)
