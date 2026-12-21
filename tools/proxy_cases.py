"""Exact completions across proxy traps, invariants and revocation."""


def corpus():
    rows = []
    for n in (0, 1, 2, 7, 15, 31, 63, 127):
        for program, expected in [
            ("new Proxy({n:@},{}).n", n),
            ("let p=new Proxy({x:@},{get(t,k,r){return r===p?t[k]+1:300}});p.x", n+1),
            ("new Proxy({},{get(t,k){return k==='1'?@:300}})[1]", n),
            ("let p=new Proxy({get x(){return this.y}},{});Reflect.get(p,'x',{y:@})", n),
            ("let a={};let p=new Proxy(a,{set(t,k,v,r){t[k]=v+2;return true}});p.x=@;a.x", n+2),
            ("let a={};let p=new Proxy(a,{});p.x=@;a.x", n),
            ("let p=new Proxy({},{has(t,k){return k==='x'}});'x' in p?@:300", n),
            ("let p=new Proxy({x:@},{deleteProperty(){return false}});Reflect.deleteProperty(p,'x')?300:p.x", n),
            ("new Proxy(function(){},{apply(t,r,a){return a[0]+1}})(@)", n+1),
            ("function F(x){this.n=x}let p=new Proxy(F,{});new p(@).n", n),
            ("let p=new Proxy(function(){},{construct(t,a,n){return {x:n===p?a[0]:300}}});new p(@).x", n),
            ("let p=new Proxy({x:@},{ownKeys(){return ['x']}});p[Reflect.ownKeys(p)[0]]", n),
            ("let p=new Proxy({},{getOwnPropertyDescriptor(){return {configurable:true,value:@}}});Object.getOwnPropertyDescriptor(p,'x').value", n),
            ("let p=Proxy.revocable({x:@},{});let n=p.proxy.x;p.revoke();try{p.proxy.x}catch(e){if(e instanceof TypeError)n+=3}n", n+3),
            ("let p=new Proxy({},{getPrototypeOf(){return {x:@}}});Reflect.getPrototypeOf(p).x", n),
            ("let n=300;try{new Proxy(Object.freeze({x:@}),{get(){return -1}}).x}catch(e){if(e instanceof TypeError)n=@}n", n),
        ]:
            rows.append((program.replace("@", str(n)), str(expected)))
    return rows
