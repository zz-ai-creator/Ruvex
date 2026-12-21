"""Nested proxy effects and JSON round trips with numeric completions."""


def corpus():
    rows = []
    for n in (0, 1, 2, 7, 15, 31, 63, 127):
        for program, expected in [
            ("let t=new Proxy({x:@},{});new Proxy(t,{get:Reflect.get}).x", n),
            ("let t=new Proxy({x:@},{});let p=new Proxy(t,{set:Reflect.set});p.x+=1;t.x", n+1),
            ("let t=new Proxy({x:@},{});let p=new Proxy(t,{has(){return false}});'x' in p?300:t.x", n),
            ("let t=new Proxy({x:@},{});let p=new Proxy(t,{ownKeys(){return ['x']}});p[Object.keys(p)[0]]", n),
            ("let t=new Proxy({x:@},{});let p=new Proxy(t,{getOwnPropertyDescriptor:Reflect.getOwnPropertyDescriptor});Object.getOwnPropertyDescriptor(p,'x').value", n),
            ("let t=new Proxy({},{});let p=new Proxy(t,{defineProperty:Reflect.defineProperty});Object.defineProperty(p,'x',{value:@});p.x", n),
            ("let t=new Proxy({x:@},{});let p=new Proxy(t,{deleteProperty(){return true}});delete p.x?t.x:300", n),
            ("let t=new Proxy({},{});let p=new Proxy(t,{setPrototypeOf:Reflect.setPrototypeOf});Object.setPrototypeOf(p,{x:@});t.x", n),
            ("let p=new Proxy({x:@},{});JSON.parse(JSON.stringify(p)).x", n),
            ("let p=new Proxy([@],{});JSON.parse(JSON.stringify(p))[0]", n),
            ("let v={x:@,y:2};JSON.parse(JSON.stringify(v,['x','x'],2)).x", n),
            ("let t={toJSON(k){return k==='x'?@:300}};JSON.parse(JSON.stringify({x:t})).x", n),
            ("JSON.parse('[@]',function(k,v){return k==='0'?v+1:v})[0]", n+1),
            ("let o={a:@};JSON.parse(JSON.stringify([o,o]))[1].a", n),
            ("let t={x:@};JSON.parse(JSON.stringify(t,(k,v)=>k==='x'?v+2:v)).x", n+2),
            ("let p={};p.x=p;let r=300;try{JSON.stringify(p)}catch(e){if(e instanceof TypeError)r=@}r", n),
        ]:
            rows.append((program.replace("@", str(n)), str(expected)))
    return rows
