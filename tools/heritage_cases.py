"""Derived class completions with independent integer expectations."""


def corpus():
    rows = []
    for n in (0, 1, 2, 7, 15, 31, 63, 127):
        for program, expected in [
            ("class A{constructor(x){this.x=x}}class B extends A{}new B(@).x", n),
            ("class A{constructor(x){this.x=x}}class B extends A{constructor(v){super(v+1)}}new B(@).x", n+1),
            ("class A{}class B extends A{}class C extends B{}let c=new C();c instanceof A&&c instanceof B&&c instanceof C?@+2:0", n+2),
            ("class A{static f(n){return n+3}}class B extends A{}B.f(@)", n+3),
            ("class A{get x(){return this.v}}class B extends A{constructor(){super().v=@+4}}new B().x", n+4),
            ("class A{}class B extends A{constructor(){let f=()=>this;super();f().x=@+5}}new B().x", n+5),
            ("class A{}class B extends A{constructor(){let f=()=>super();f().x=@+6}}new B().x", n+6),
            ("let x=@;class A extends null{constructor(){return 0}}try{new A()}catch(e){if(e instanceof TypeError)x++}x", n+1),
            ("let x=@;class A extends null{constructor(){}}try{new A()}catch(e){if(e instanceof ReferenceError)x++}x", n+1),
            ("let x=@;class A{constructor(){x++}}class B extends A{constructor(){super();super()}}try{new B()}catch(e){if(e instanceof ReferenceError)x++}x", n+3),
            ("class A{constructor(){return {v:@}}}class B extends A{constructor(){super();return undefined}}new B().v", n),
            ("class A{constructor(a,b){this.v=a+b}}class B extends A{constructor(){super(...arguments)}}new B(@,7).v", n+7),
            ("class A extends Array{}let a=new A(@,8);Array.isArray(a)&&a instanceof A?a[0]+a[1]:0", n+8),
            ("class A extends Object{}let o={};let a=new A(o);a!==o&&a instanceof A?@+9:0", n+9),
            ("let x=@;try{class A extends A{}}catch(e){if(e instanceof ReferenceError)x++}x", n+1),
            ("let x=@;function A(){}A.prototype=1;try{class B extends A{[++x](){}}}catch(e){if(e instanceof TypeError)x+=2}x", n+2),
        ]:
            rows.append((program.replace("@", str(n)), str(expected)))
    return rows
