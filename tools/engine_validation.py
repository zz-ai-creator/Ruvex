"""Independent workloads. Never use per-case outcomes to select changes."""
from functools import partial


def generate(layer):
    for n in (7, 23, 41):
        xs = [(i * 37 + n) % 97 - 46 for i in range(n)]
        if layer == 2:
            rows = [
                ("mixed", "s+=x/2+1.5", sum(x+3 for x in xs)),
                ("index", "s+=a[a.length-i-1]", sum(xs)),
                ("key", "let o=i%2?{p:x,q:i}:{q:i,p:x};s+=o.p-o.q", sum(xs)-sum(range(n))),
                ("text", "s+=String(x).charCodeAt(0)", sum(ord(str(x)[0]) for x in xs)),
                ("shift", "s+=(x<<2)^i", sum((x<<2)^i for i,x in enumerate(xs))),
                ("call", "s+=f(x,i)", sum(x*3-i for i,x in enumerate(xs))),
                ("branch", "if(x<0)continue;s+=x", sum(max(x,0) for x in xs)),
            ]
        elif layer == 3:
            rows = [
                ("json", "s+=JSON.parse(JSON.stringify({v:[i,x]})).v[1]", sum(xs)),
                ("map", "s+=new Map([[i,x]]).get(i)", sum(xs)),
                ("closure", "s+=[x,i].reduce((v,w)=>v-w)", sum(xs)-sum(range(n))),
                ("regexp", "s+=/^-/.test(String(x))?1:0", sum(x<0 for x in xs)),
                ("inherit", "s+=Object.create({z:x}).z", sum(xs)),
            ]
        else:
            rows = [
                ("remainder", "s+=Number(((BigInt(x)<<71n)+BigInt(i))%31n)",
                 sum((1 if x>=0 else -1)*(abs((x<<71)+i)%31) for i,x in enumerate(xs))),
                ("narrow", "s+=Number(BigInt.asUintN(9,BigInt(x)*17n))", sum(x*17%512 for x in xs)),
                ("parse", "s+=parseInt(x.toString(16),16)", sum(xs)),
                ("holes", "s+=[x,,i].map(v=>v+1).reduce((p,q)=>p+q)", sum(xs)+sum(range(n))+2*n),
                ("delete", "let o={k:x};delete o.k;s+=o.k===undefined?i:0", sum(range(n))),
                ("prototype", "let o=Object.create(i%3?null:{y:x});s+=o.y??i",
                 sum(i if i%3 else x for i,x in enumerate(xs))),
                ("slice", "s+=a.slice(i).length", n*(n+1)//2),
                ("wide", "s+=Number((BigInt(x)<<66n)/9223372036854775808n)", 8*sum(xs)),
                ("coerce", "s+=Number(String(x)+'.5')*2", sum(2*x+(1 if x>=0 else -1) for x in xs)),
                ("sparse", "let b=[];b[i*71]=x;s+=b[i*71]+b.length", sum(xs)+71*sum(range(n))+n),
                ("getter", "let o={get v(){return x+i}};s+=o.v", sum(xs)+sum(range(n))),
                ("factory", "s+=Array.from({length:3},(_,j)=>x+j)[i%3]", sum(x+i%3 for i,x in enumerate(xs))),
            ]
        for family, body, expected in rows:
            result = "s*2" if family == "mixed" else "s"
            yield (f"{family}-{n}", "(function(){let s=0,a="+str(xs)+";function f(x,y){return x*3-y}"
                   "for(let i=0;i<a.length;i++){let x=a[i];"+body+";}return "+result+";})()", expected)


def factory(layer):
    return partial(generate, layer)
