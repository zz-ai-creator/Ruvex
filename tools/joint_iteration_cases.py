"""Enumerable property order, copy semantics and iterable record construction."""


def corpus():
    rows = []
    for n in (0, 1, 2, 7, 15, 31, 63, 127):
        for program, expected in [
            ("Object.values({x:3,9:@})[0]", n),
            ("Object.entries({a:@,b:1})[0][1]", n),
            ("Object.entries([,@])[0][1]", n),
            ("let o={get x(){this.y=@;return 1},y:0};Object.values(o)[1]", n),
            ("let p=new Proxy({x:@},{get:Reflect.get});Object.values(p)[0]", n),
            ("let s=Symbol();Object.assign({},{[s]:@})[s]", n),
            ("let a={};Object.assign(a,null,{x:1},{x:@});a.x", n),
            ("let n=0;Object.assign({set a(v){n=v+1}},{a:@});n", n+1),
            ("Object.fromEntries([['a',1],['a',@]]).a", n),
            ("Object.fromEntries([['__proto__',@]]).__proto__", n),
            ("let k=Symbol();Object.fromEntries([[k,@]])[k]", n),
            ("function* f(){yield ['x',@]}Object.fromEntries(f()).x", n),
            ("Object.groupBy([@,3],x=>x%2)[@%2][0]", n),
            ("Object.groupBy([1,@],(v,i)=>i)[1][0]", n),
            ("let s=Symbol();Object.groupBy([@],()=>s)[s][0]", n),
            ("Object.fromEntries(Object.entries({k:@})).k", n),
        ]:
            rows.append((program.replace("@", str(n)), str(expected)))
    return rows
