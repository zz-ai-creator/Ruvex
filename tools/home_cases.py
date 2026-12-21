"""Super property references with independent integer expectations."""


def corpus():
    rows = []
    for n in (0, 1, 2, 7, 15, 31, 63, 127):
        for program, expected in [
            ("class A{f(v){return this.x+v}}class B extends A{f(v){return super.f(v)}}B.prototype.f.call({x:@},2)", n+2),
            ("class A{static f(){return this.x}}class B extends A{static f(){return super.f()}}B.x=@;B.f()", n),
            ("class A{set x(v){this.y=v+3}}class B extends A{m(){super.x=@;return this.y}}new B().m()", n+3),
            ("class A{get v(){return this.x}}class B extends A{constructor(){super();this.x=@;this.y=super.v}}new B().y", n),
            ("let a={__proto__:{get x(){return this.n}},f(){return ()=>()=>super.x}};a.f.call({n:@+1})()()", n+1),
            ("let a={__proto__:{x:@},f(v=super.x){return v}};a.f()", n),
            ("let a={__proto__:{x:0},f(){return super[(Object.setPrototypeOf(this,{x:@+1}),'x')]}};a.f()", n+1),
            ("let s=Symbol();let a={__proto__:{get [s](){return this.v}},v:@,m(){return super[s]}};a.m()", n),
            ("let a={__proto__:{x:@},f(){let n=super.x++;return this.x-n+super.x}};a.f()", n+1),
            ("let a={__proto__:{x:@},f(){super.x+=7;return this.x}};a.f()", n+7),
            ("let p={};Object.defineProperty(p,'x',{value:@});let a={__proto__:p,f(){super.x=1;return this.x}};a.f()", n),
            ("let a=Object.create({set x(v){this.y=0}});let o={m(){super.x=@+4}};o.m.call(a);a.x", n+4),
            ("let o={__proto__:{x:@},f(){return super.x}},p={__proto__:{x:2},f(){return super.x}};o.f()+p.f()", n+2),
            ("class A{f(a,b){return a+b}}class B extends A{f(){return super.f(...arguments)}}new B().f(@,2)", n+2),
            ("class A extends null{f(){try{return super.x}catch(e){if(e instanceof TypeError)return @}}}A.prototype.f()", n),
            ("let n=@;let a={m(){try{delete super[++n]}catch(e){if(e instanceof ReferenceError)n++}}};a.m();n", n+2),
        ]:
            rows.append((program.replace("@", str(n)), str(expected)))
    return rows
