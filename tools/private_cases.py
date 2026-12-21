"""Private class elements with independent integer expectations."""


def corpus():
    rows = []
    for n in (0, 1, 2, 7, 15, 31, 63, 127):
        for program, expected in [
            ("class C{#v=@;get(){return this.#v}}new C().get()", n),
            ("class C{a=this.#m();#m(){return @+1}}new C().a", n+1),
            ("class C{static y=this.#v;static get #v(){return @+2}}C.y", n+2),
            ("class C{#x=@;set #v(t){this.#x=t+1}get #v(){return this.#x}f(){this.#v+=2;return this.#v}}new C().f()", n+3),
            ("class A{#v;static f(o){return #v in o}}class B extends A{}let b=new B();A.f(b)&&!A.f(Object.create(b))?@+4:0", n+4),
            ("class A{#v;static f(o){return #v in o}}let n=@;try{A.f(1)}catch(e){if(e instanceof TypeError)n++}n", n+1),
            ("class C{#f(){}f(){return this.#f}}let a=new C(),b=new C();a.f()===b.f()&&a.f().name==='#f'?@+2:0", n+2),
            ("class C{#v=@;f(){return class D{g(o){return o.#v+2}}}}let c=new C(),d=c.f();new d().g(c)", n+2),
            ("class A{#v=@;f(){return this.#v}}class B extends A{#v=2;g(){return super.f()+this.#v}}new B().g()", n+2),
            ("class C{#v=@;f(){return ++this.#v}}Object.freeze(new C()).f()", n+1),
            ("function f(){return class C{#v;static has(o){return #v in o}}}let A=f(),B=f();B.has(new B())&&!A.has(new B())?@+3:0", n+3),
            ("let o={};class A{constructor(){return o}}class B extends A{#x}let n=@;new B();try{new B()}catch(e){if(e instanceof TypeError)n++}n", n+1),
            ("class C{#x=@;f(){return this.#x}}let a=new C();a['#x']=5;a.f()+Object.getOwnPropertySymbols(a).length", n),
            ("class C{#x;f(){[this.#x]=[@];return ++this.#x}}new C().f()", n+1),
            ("class C{#x=@;static {this.f=o=>o.#x+2}}C.f(new C())", n+2),
            ("class C{ok=(#m in this)&&!(#x in this);#x;#m(){}}new C().ok?@+4:0", n+4),
        ]:
            rows.append((program.replace("@", str(n)), str(expected)))
    return rows
