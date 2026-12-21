"""Independent integer completions for base class construction and method binding."""


def corpus():
    rows = []
    for n in (0, 1, 2, 7, 15, 31, 63, 127):
        for program, expected in [
            ("class C{constructor(v){this.v=v} read(){return this.v}}new C(@).read()", n),
            ("class C{}let c=new C();c instanceof C&&c.constructor===C?@:0", n),
            ("class C{static plus(x){return x+1}}C.plus(@)", n+1),
            ("class C{get x(){return this.n} set x(v){this.n=v+1}}let c=new C();c.x=@;c.x", n+1),
            ("class C{static read(){return C}}let K=C;C=@;K.read()===K?C+2:0", n+2),
            ('let K=class A{read(){return A}};new K().read()===K&&typeof A==="undefined"?@+3:0', n+3),
            ("class C{constructor(n){this.n=n}}let B=C.bind(null,@);new B().n", n),
            ("let i=@;class C{[++i](){return i}}new C()[@+1]()", n+1),
            ('let k=Symbol("key");class C{[k](n){return n+1}}new C()[k](@)', n+1),
            ("function make(n){return class C{static add(m){return n+m}}}make(@).add(3)", n+3),
            ("let n=@;class C{constructor(){n=0}}try{C.call(null)}catch(e){if(e instanceof TypeError)n++}n", n+1),
            ("let n=0;class C{[(n=n*2+1)](){}static [(n=n*2+2)](){}}n+@", n+4),
            ('class C{m(){return @}}let d=Object.getOwnPropertyDescriptor(C.prototype,"m");d.configurable&&d.writable&&!d.enumerable?d.value():-1', n),
            ("class C{constructor(){this.n=0;return {n:@+1}}}new C().n", n+1),
            ("class C{constructor([a,b]){this.n=a+b}}new C([@,3]).n", n+3),
            ("let a=[];for(let i=0;i<2;i++){a.push(class C{static f(){return C}})}a[0].f()===a[0]&&a[1].f()===a[1]&&a[0]!==a[1]?@+1:0", n+1),
        ]:
            rows.append((program.replace("@", str(n)), str(expected)))
    return rows
