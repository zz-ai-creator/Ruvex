"""Public class fields and static blocks with independent integer expectations."""


def corpus():
    rows = []
    for n in (0, 1, 2, 7, 15, 31, 63, 127):
        for program, expected in [
            ("class A{x=@;constructor(v=this.x){this.v=v+1}}new A().v", n+1),
            ("class A{x=@}class B extends A{y=this.x+2}new B().y", n+2),
            ("class A{x=@}class B extends A{y=this.x+3;constructor(){let f=()=>super();f()}}new B().y", n+3),
            ("let i=@;class A{[++i]=i}let a=new A(),b=new A();a[i]+b[i]-i", n+1),
            ("let k=Symbol('k');class C{[k]=@;static [k]=1}C[k]+new C()[k]", n+1),
            ("class C{static a=@;static {this.a+=2}static b=this.a+1}C.b", n+3),
            ("let i=@;class C{static {this.v=i}[(i++,'x')]=1;static [(i++,'z')]=i}C.v", n+2),
            ("class C{static a=new C();v=@+1}C.a.v", n+1),
            ("class A{static {var x=@;this.f=()=>x}static {var x=3;this.g=()=>x}}A.f()+A.g()", n+3),
            ("class A{set x(v){throw 1}get y(){return this.x+2}}class C extends A{x=@;v=super.y}new C().v", n+2),
            ("class A{static f(){return this.v}}class B extends A{static v=@;static {this.w=super.f()+2}}B.w", n+2),
            ("class C{x;static y}let d=Object.getOwnPropertyDescriptor(new C(),'x');d.enumerable&&d.writable&&d.configurable&&Object.hasOwn(C,'y')?@+4:0", n+4),
            ("class A{constructor(){return {v:@}}}class B extends A{x=this.v+1}new B().x", n+1),
            ("let c;for(let i=0;i<2;++i){class C{[i]=@+i}if(!i)c=C}new c()[0]", n),
            ("let n=@;function stop(){throw 2}class C{x=stop();y=++n}try{new C()}catch(e){n+=e}n", n+2),
            ("class A{__proto__=@;static name=2}let a=new A();Object.getPrototypeOf(a)===A.prototype?a.__proto__+A.name:0", n+2),
        ]:
            rows.append((program.replace("@", str(n)), str(expected)))
    return rows
