"""Receiver, argument forwarding, ordinary reflection and prototype mutations."""


def corpus():
    rows = []
    for n in (0, 1, 2, 3, 6, 13, 17, 41):
        samples = [
            ("function f(a,b){return this.x+a*b}f.call({x:@},3,7)", n + 21),
            ("function f(){'use strict';return this+arguments.length}f.call(@,0,0)", n + 2),
            ("let o={a:@,f(){return ()=>this.a+2}};o.f().apply({a:0},[])", n + 2),
            ("function f(a,b=4){return a+b}f.apply(null,{__proto__:{0:@},length:2})", n + 4),
            ("function f(a,...r){return a+r[1]}f.call.apply(f,[null,@,5,7])", n + 7),
            ("function f(a){a++;return arguments[0]}f.call(...[null,@])", n + 1),
            ("let i=0;function f(a,b){return i+a+b}"
             "f.apply(null,{get length(){i++;return 2},get 0(){i++;this[1]=@;return 1}})", n + 3),
            ("function f(a){return a}function g(a){return this.v+a}"
             "f.apply(null,{length:1,get 0(){return g.call({v:@},6)}})", n + 6),
            ("let i=0;function f(){i=90}try{f.apply(null,{length:2,get 0(){throw @},"
             "get 1(){i++}})}catch(e){i+e}", n),
            ("function f(a){return a}f.apply(null,{length:{valueOf(){return 1.9}},0:@})", n),
            ("let o=Object.create(null);o.v=@;Object.prototype.hasOwnProperty.call(o,'v')?o.v+1:-1", n + 1),
            ("let o={get v(){throw @}};let d=Object.getOwnPropertyDescriptor(o,'v');"
             "typeof d.get==='function'&&d.enumerable?@+2:-1", n + 2),
            ("let p={v:@};let a={};Object.getOwnPropertyDescriptor(Object.prototype,'__proto__')"
             ".set.call(a,p);p.isPrototypeOf(a)?a.v+3:-1", n + 3),
            ("let a=Array.prototype;Object.freeze(a);let d=Object.getOwnPropertyDescriptor(a,'push');"
             "d.value===a.push&&!d.writable?@+4:-1", n + 4),
            ("let p=Function.prototype;let c=p.call;delete p.call;function f(a){return a+2}"
             "let u=typeof f.call;p.call=c;u==='undefined'?f.call(null,@):-1", n + 2),
            ("let x={a:@};let d=Object.getOwnPropertyDescriptors(x);d.a.value++;x.a+d.a.value", n * 2 + 1),
        ]
        rows.extend((src.replace("@", str(n)), str(value)) for src, value in samples)
    return rows
