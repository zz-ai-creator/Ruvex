"""Exact completions for reflective calls and construction."""


def corpus():
    rows = []
    for n in (0, 1, 2, 7, 15, 31, 63, 127):
        for program, expected in [
            ("Reflect.apply(function(x){return this.a+x},{a:@},[2])", n+2),
            ("function f(){'use strict';return this}Reflect.apply(f,@,[])", n),
            ("let f=Math.max.bind(null,-1);Reflect.apply(f,null,{get 0(){return @},length:1})", n),
            ("Array.prototype[0]=@;Reflect.apply(Math.max,null,[,-1])", n),
            ("let x=-1;try{Reflect.apply(Math.abs,null,{length:1,get 0(){throw @}})}catch(e){x=e}x", n),
            ("let x=0;try{Reflect.apply(function(){},null,null)}catch(e){if(e instanceof TypeError)x=@+1}x", n+1),
            ("function F(a,b){this.x=a+b}Reflect.construct(F,[@,1]).x", n+1),
            ("function F(n){this.y=n}function G(){}let p=Reflect.construct(F,{length:'1',get 0(){G.prototype={x:2};return @}},G);p.x+p.y", n+2),
            ("function F(a,b){this.n=a+b;this.t=new.target}let B=F.bind({},@);let v=Reflect.construct(B,[3]);v.t===F?v.n:-1", n+3),
            ("function F(){this.t=new.target}function G(){}G.prototype.x=@;let v=Reflect.construct(F,[],G);v.t===G?v.x:-1", n),
            ("function F(){return {n:@}}Reflect.construct(F,[],Array).n", n),
            ("function F(){}let v=Reflect.construct(Array,[@,3],F);v instanceof F&&Array.isArray(v)?v[0]:-1", n),
            ("class A{constructor(n){this.x=n}}class B extends A{}function C(){}let r=Reflect.construct(B,[@],C);r instanceof C?r.x:-1", n),
            ("function F(n){throw n}let x=-1;try{Reflect.construct(F,[@])}catch(e){x=e}x", n),
            ("function F(n){this.n=n;return 1}function g(x){'use strict';return Reflect.construct(F,[x])}g(@).n", n),
            ("function F(n){this.n=n}Reflect.apply(Reflect.construct,null,[F,[@]]).n", n),
        ]:
            rows.append((program.replace("@", str(n)), str(expected)))
    return rows
