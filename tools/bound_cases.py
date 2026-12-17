"""Bound callables across ordinary calls, construction and continuations."""


def corpus():
    rows = []
    for n in (0, 1, 2, 5, 9, 17, 40, 63):
        samples = [
            ("function f(x,y){return this.k+x*3+y}f.bind({k:2},@).bind({k:0})(1)", 3 * n + 3),
            ("function f(){'use strict';return this}f.bind(@).call(99)", n),
            ("function f(a,b){return a+b+arguments.length}f.bind(null,@).apply(null,[2])", n + 4),
            ("function f(...xs){return xs[0]+xs[1]}f.bind(1,@).bind(2,4)()", n + 4),
            ("function f(a){arguments[0]++;return a}let g=f.bind(null,@);g()+g()", 2 * (n + 1)),
            ("function f(a,b){}let g=f.bind(0,@);g.name==='bound f'&&!Object.hasOwn(g,'prototype')?g.length+@:-1", n + 1),
            ("function f(){}Object.defineProperty(f,'length',{value:@+0.5});f.bind(null,1).length", max(n - 1, 0)),
            ("function f(){}let i=@;Object.defineProperty(f,'name',{get(){throw ++i}});try{f.bind()}catch(e){e+i}", 2 * (n + 1)),
            ("function C(x,y){this.v=x+y}let B=C.bind(null,@);let a=new B(...[2]);a instanceof B&&a instanceof C?a.v:-1", n + 2),
            ("function C(x){return {k:x}}let B=C.bind(null,@);new B().k", n),
            ("let B=(()=>@).bind();try{new B()}catch(e){e instanceof TypeError?B():-1}", n),
            ("let B=Array.bind(null,@);let a=new B(3);a.length+a[0]", n + 2),
            ("let o={valueOf:(a=>a).bind(null,@)};o+2", n + 2),
            ("let o={};function s(a,b){this.n=a+b}Object.defineProperty(o,'x',{set:s.bind(o,@)});o.x=2;o.n", n + 2),
            ("let a={length:1};Object.defineProperty(a,'0',{get:(x=>x).bind(null,@)});(x=>x+1).apply(null,a)", n + 1),
            ("let o={};function f(v){return v+this.k}Object.defineProperty(o,'v',{get:f.apply.bind(f,{k:1},[@])});o.v", n + 1),
        ]
        rows.extend((source.replace("@", str(n)), str(value)) for source, value in samples)
    return rows
