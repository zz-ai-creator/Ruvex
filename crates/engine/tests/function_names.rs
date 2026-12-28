use ruvex_engine::{Progress, Task, Value, compile_script};

fn check(src: &str) {
    let p = compile_script(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
    let mut normal = Task::start(&p, 1 << 18).unwrap();
    let mut left = 10000;
    assert_eq!(
        normal.resume(&mut left),
        Progress::Done(Value::Number(42.)),
        "{src}"
    );
    let mut task = Task::start(&p, 1 << 18).unwrap();
    task.set_collection_interval(core::num::NonZeroU32::new(1));
    for tick in 1..=10000 - left {
        task.collect().unwrap();
        let pc = task.position();
        assert_eq!(task.resume(&mut 0), Progress::Paused);
        assert_eq!(task.position(), pc);
        let want = if tick == 10000 - left {
            Progress::Done(Value::Number(42.))
        } else {
            Progress::Paused
        };
        assert_eq!(task.resume(&mut 1), want, "{src}: {pc}");
    }
}

#[test]
fn bindings_do_not_invent_self_references() {
    for source in [
        "function declared(){}declared.name==='declared'&&42",
        "let f=function(){};f.name==='f'&&42",
        "let g=(function named(){});g.name==='named'&&42",
        "let f;f=(()=>0);f.name==='f'&&42",
        "let f,g;f=g=function(){};f.name==='g'&&42",
        "function test(handler=function(){}){return handler.name}test()==='handler'&&42",
        "function f(cb=function inside(){}){return cb.name}f()==='inside'&&42",
        "let a=function(){return a};let b=a;a=42;b()",
        "let a=function f(){return f};let b=a;a=1;b()===b&&b.name==='f'&&42",
        "let x=true?function(){}:null;x.name===''&&42",
        "function f(){return ()=>2}f().name===''&&42",
        "let a={};a.x=()=>1;a.x.name===''&&42",
        "let a=[function(){}];a[0].name===''&&42",
        "let f=function(){};let o={x:f};o.x.name==='f'&&42",
        "let a=[()=>1,function(){}];a[0].name===a[1].name&&a[0].name.length===0&&42",
    ] {
        check(source)
    }
}

#[test]
fn literal_keys_and_prefixes_preserve_code_units_and_order() {
    for source in [
        "let o={run(){}};o.run.name==='run'&&42",
        "let o={'\\u0072un'(){},'\\uD800':()=>0};o.run.name==='run'&&o['\\uD800'].name==='\\uD800'&&42",
        "let o={x:function y(){},q:()=>2};o.x.name==='y'&&o.q.name==='q'&&42",
        "let o={2:function(){},3(){}};o[2].name==='2'&&o[3].name==='3'&&42",
        "let o={['a'+'b']:function(){}};o.ab.name==='ab'&&42",
        "let i=0;let o={[++i]:()=>i};i===1&&o[1].name==='1'&&42",
        "let o={get x(){throw 1},set x(y){}};let d=Object.getOwnPropertyDescriptor(o,'x');d.get.name==='get x'&&d.set.name==='set x'&&42",
        "let key='t'+'est';let o={get [key](){},set [key](x){}};key='other';let d=Object.getOwnPropertyDescriptor(o,'test');d.get.name==='get test'&&d.set.name==='set test'&&42",
        "let o={get ''(){}};Object.getOwnPropertyDescriptor(o,'').get.name==='get '&&42",
        "let o={get ['\\uD800'](){}};Object.getOwnPropertyDescriptor(o,'\\uD800').get.name==='get \\uD800'&&42",
        "let o={__proto__:function(){}};Object.getPrototypeOf(o).name===''&&42",
        "let o={['__proto__']:()=>0};o.__proto__.name==='__proto__'&&42",
        "let k='a';let o={[k](){},[k='b'](){}};o.a.name==='a'&&o.b.name==='b'&&42",
    ] {
        check(source)
    }
}

#[test]
fn own_name_is_configurable_and_non_enumerable() {
    for source in [
        "let f=()=>0;let d=Object.getOwnPropertyDescriptor(f,'name');d.configurable&&!d.writable&&!d.enumerable&&d.value==='f'&&42",
        "let f=()=>1;f.name='n';f.name==='f'&&42",
        "'use strict';let f=()=>1;try{f.name='n'}catch(e){e instanceof TypeError&&42}",
        "function abc(){}let a=Object.getOwnPropertyNames(abc);a[0]==='length'&&a[1]==='name'&&a[2]==='prototype'&&42",
        "let f=()=>1;delete f.name;!Object.hasOwn(f,'name')&&f.name===''&&42",
        "function f(){}Object.defineProperty(f,'name',{value:42});f.name",
        "let f=()=>1;Object.freeze(f);!delete f.name&&f.name==='f'&&42",
    ] {
        check(source)
    }
}

#[test]
fn closures_during_parameter_initialization_keep_their_own_scope() {
    for src in [
        "function f(a=40,b=function(){return a},c=(a+=2)){return b()}f()",
        "function f(x=40,g=()=>++x,y=g()){return x+1}f()",
        "function f(a=()=>b,b=42){return a()}f()",
        "function f(a=()=>b,b=a()){return 0}try{f()}catch(e){e instanceof ReferenceError&&42}",
        "function f(g=()=>r[1],...r){return g}f(undefined,3,42)()",
        "function f(a=1,g=()=>a){a=42;return g}f()()",
        "function f(a=42,g=()=>a){var a=1;return g}f()()",
        "function f(a=42,g=()=>a){function a(){return 1}return g}f()()",
        "let q=42;function f(g=()=>q){let q=1;return g}f()()",
        "let q=42;function f(g=()=>()=>q){var q=1;return g}f()()()",
        "function f(a=()=>arguments[1]){let arguments=0;return a}f(undefined,42)()",
        "function f(a=()=>arguments[1]){var arguments=0;return a}f(undefined,42)()",
        "function f(a=()=>arguments[1]){function arguments(){}return a}f(undefined,42)()",
        "function f(a=()=>arguments[1]){return a}f(undefined,42)()",
        "function f(get=()=>this.x){return get}f.call({x:42})()",
        "function f(g=function inside(x=41){return x+1}){return g()}f()",
        "let q=42;function f(g=()=>q){function q(){}return g}f()()",
        "function f(v=42,a=()=>v,b=(v=1)){var v=3;return 41+a()}f()",
        "function f(a=1,b=()=>++a,c=b()){var a;return a+40}f()",
        "function f(a=1,b=()=>a,c=(a=2)){var a;return a+40}f()",
    ] {
        check(src)
    }
}

#[test]
fn expression_identity_survives_escaping_closures() {
    for src in [
        "let o=function self(){return ()=>self};let g=o();o=0;g().name==='self'&&42",
        "let o=function self(){return ()=>{self=2;return self}};o()()===o&&42",
        "let o=function self(){return function(){'use strict';self=2}};try{o()()}catch(e){e instanceof TypeError&&42}",
        "let o=function self(g=()=>self){function self(){}return g};o()()===o&&42",
        "let o=function self(self){return ()=>self};o(42)()",
        "let o=function self(){return ()=>()=>self};o()()()===o&&42",
    ] {
        check(src)
    }
}

#[test]
fn assignment_cover_does_not_infer_a_name() {
    check("var fn;(fn)=function(){};fn.name===''&&42");
    check("var fn; (fn=function(){});fn.name==='fn'&&42");
    check("var fn; ((fn))=function named(){};fn.name==='named'&&42");
}

#[test]
fn construction_and_internal_name() {
    for src in [
        "class C{constructor(x){this.x=x} val(){return this.x}} new C(42).val()",
        "class C{static me(){return C}} let D=C;C=0;D.me()===D&&42",
        "let B=class A{static me(){return A}}; B.me()===B&&typeof A==='undefined'&&42",
        "let w=40;class C{constructor(x){this.x=x} read(){return this.x+w}}w=41;new C(1).read()",
        "let C=class{};C.name==='C'&&C.length===0&&new C() instanceof C&&42",
        "let o={Foo:class {}};o.Foo.name==='Foo'&&42",
        "let f;class X{[(f=()=>X,'x')](){}}f()===X&&42",
        "let f;try{class C{[(f=()=>C,'x')](){}[C](){}}}catch(e){}try{f()}catch(e){e instanceof ReferenceError&&42}",
        "try{class C{[typeof C](){}}}catch(e){e instanceof ReferenceError&&42}",
        "function make(x=class {static id(){return 42}}){return x.name==='x'&&x.id()}make()",
        "function make(x=class C{who(){return C}}){return (new x).who()===x&&42}make()",
        "let a=[];for(let i=0;i<3;i++){class C{static me(){return C}}a.push(C)}a[0].me()===a[0]&&a[2].me()===a[2]&&42",
        "let a=[];for(let i=0;i<3;i++){a.push(class C{static me(){return C}})}a[0].me()===a[0]&&a[2].me()===a[2]&&42",
        "class C{static m(){C=3}}try{C.m()}catch(e){e instanceof TypeError&&42}",
        "class C{constructor(v=42){this.v=v}get value(){return this.v}}let B=C.bind(null);new B().value",
        "let C = class X {static id(){return ()=>X}};C.id()()===C&&42",
        "let C = class X {static id(){return function(){return X}}};C.id()()===C&&42",
        "class C{constructor(x){return {v:x}}}new C(42).v",
        "let X=42;let C=class X{static f(){return X}};X===42&&C.f()===C&&42",
    ] {
        check(src);
    }
}

#[test]
fn class_members_and_descriptors() {
    for src in [
        "class C{get x(){return this.y}set x(v){this.y=v}}let c=new C();c.x=42;c.x",
        "class C{['\\x61'](){return 42}} C.prototype.a.name==='a'&&(new C).a()",
        "class C{static get x(){return 42}static m(){}} C.x+Object.keys(C).length",
        "class C{get x(){return 42}}let d=Object.getOwnPropertyDescriptor(C.prototype,'x');d.configurable&&!d.enumerable&&d.get.name==='get x'&&d.get()",
        "class C{get x(){return 1}x(){return 42}} C.prototype.x()",
        "class C{};let d=Object.getOwnPropertyDescriptor(C,'prototype');!d.writable&&!d.enumerable&&!d.configurable&&d.value.constructor===C&&42",
        "let s=Symbol('item');class C{get [s](){return this.a} set [s](v){this.a=v}}let c=new C();c[s]=42;c[s]",
        "class C{static(){return 42}} (new C).static()",
        "class C{static [Symbol.iterator](){return [42].values()}}[...C][0]",
        "let n=0,k={toString(){n++;return 'x'}};class C{[k](){return 41}}(new C).x()+n",
        "class C{static get name(){return 42}} C.name",
        "class C{static constructor(){return 42}}C.constructor()",
        "class C{['constructor'](){return 42}}(new C).constructor()",
        "let k=0;class C { [++k](){return 42} [++k](){return 0}} k===2&&(new C)[1]()",
        "class C { method(){return this}}let f=C.prototype.method;f()===undefined&&42",
        "try{class X{static ['prototype'](){}}}catch(e){e instanceof TypeError&&42}",
    ] {
        check(src);
    }
}

#[test]
fn class_calls_require_construction() {
    for src in [
        "class C{constructor(){throw 1}} function f(c){'use strict';return c()}try{C()}catch(e){e instanceof TypeError&&42}",
        "class C{constructor(){throw 1}} function f(c){'use strict';return c()}try{C.call({})}catch(e){e instanceof TypeError&&42}",
        "class C{constructor(){throw 1}} function f(c){'use strict';return c()}try{C.apply({},[])}catch(e){e instanceof TypeError&&42}",
        "class C{constructor(){throw 1}} function f(c){'use strict';return c()}try{C.bind(null)()}catch(e){e instanceof TypeError&&42}",
        "class C{constructor(){throw 1}} function f(c){'use strict';return c()}try{[0].values().forEach(C)}catch(e){e instanceof TypeError&&42}",
        "class C{constructor(){throw 1}} function f(c){'use strict';return c()}try{f(C)}catch(e){e instanceof TypeError&&42}",
        "class C{constructor(){throw 1}} function f(c){'use strict';return c()}try{({get x(){return C()}}).x}catch(e){e instanceof TypeError&&42}",
        "class C{}let o={};Object.defineProperty(o,'x',{get:C});try{o.x}catch(e){e instanceof TypeError&&42}",
        "class C{m(){}}try{new C.prototype.m()}catch(e){e instanceof TypeError&&42}",
        "class C{constructor(x){this.x=x}}new C(...[42]).x",
        "class C{constructor(x){this.x=x}}let F=C.bind({},42);new F().x",
        "class C{constructor(){this.n=42;return 1}}new C().n",
    ] {
        check(src);
    }
}

#[test]
fn iterator_limits_and_class_thrown_values() {
    for method in ["take", "drop"] {
        for script in [
            "let n=0;let o={get next(){n+=40;return function(){}},return(){n++;return {}}};Iterator.prototype.METHOD.call(o,Number.MAX_SAFE_INTEGER+1);n+2",
            "class C{}let n=0;let o={get next(){n+=4},return(){n+=2;return {}}};try{Iterator.prototype.METHOD.call(o,{get valueOf(){throw new C}})}catch(e){if(e instanceof C)n+=40}n",
            "let n=0;let o={get next(){n+=4},return(){n+=2;throw 33}};try{Iterator.prototype.METHOD.call(o,-1)}catch(e){if(e instanceof RangeError)n+=40}n",
        ] {
            check(&script.replace("METHOD", method));
        }
    }
}

#[test]
fn class_names_that_do_not_escape_need_no_environment() {
    let p = compile_script("class Sample {read(){return 42}}new Sample().read()").unwrap();
    assert_eq!(p.functions()[0].cells, 0);
    check("let C=class D {static f(){return D}};let E=C;C=null;E.f()===E&&42");
    check("let x=42;let B=class x{static f(x){return x}};B.f(x)");
    check("let n=0;try{C}catch(e){if(e instanceof ReferenceError)n=42}class C{}n");
    check(
        "class C{constructor(){return this}}Object.getPrototypeOf(C)===Function.prototype&&Object.getPrototypeOf(C.prototype)===Object.prototype&&42",
    );
}

#[test]
fn derived_construction_and_allocation() {
    for source in [
        "class A{constructor(x){this.x=x}}class B extends A{}new B(42).x",
        "class A{constructor(x){this.x=x}}class B extends A{constructor(x){super(x+1)}}new B(41).x",
        "class A{}class B extends A{}let b=new B();b instanceof A && b instanceof B&&42",
        "class A{}class B extends A{constructor(){let f=()=>this;super();f().v=42}}new B().v",
        "class A{}class B extends A{constructor(){let f=()=>super();f().v=42}}new B().v",
        "class A{}class B extends A{constructor(){return 0}}let x=0;try{new B()}catch(e){if(e instanceof TypeError)x=42}x",
        "class A extends null{constructor(){return {x:42}}}new A().x",
        "class A extends Object{}new A({}) instanceof A&&42",
        "class A extends Array{}let a=new A(40,2);a instanceof A&&Array.isArray(a)&&a[0]+a[1]",
        "class A extends Error{}let a=new A('x');a instanceof A && a.message==='x'&&42",
        "class A{constructor(){this.v=42}}class B extends A{constructor(){super(...[])}}new B().v",
        "let x=0;class A{constructor(){x++}}class B extends A{constructor(){super();super()}}try{new B()}catch(e){if(e instanceof ReferenceError)x+=40}x",
        "let v=0;try{class A extends A{}}catch(e){if(e instanceof ReferenceError)v=42}v",
        "class A{constructor(x,y){this.x=x+y}}class B extends A{}class C extends B{}new C(3,39).x",
        "class A{constructor(x,y){this.x=x+y}}class B extends A{constructor(){super(...arguments)}}new B(3,39).x",
        "let C = class extends null {}; Object.getPrototypeOf(C.prototype)===null && C.name==='C'&&42",
        "class A{}class B extends A{constructor(){return (()=>super())()}}new B() instanceof B&&42",
    ] {
        check(source);
    }
}

#[test]
fn derived_receivers_across_calls_and_completions() {
    for source in [
        "class A{constructor(v){this.x=v}}class B extends A{constructor(a=super(42)){this.same=a===this}}let b=new B();b.same&&b.x",
        "class A{constructor(){this.v=42}}class B extends A{constructor(){let f=()=>()=>super();f()()}}new B().v",
        "let f;class A{constructor(){this.v=42}}class B extends A{constructor(){f=()=>super();return {}}}new B();f().v",
        "let n=0;class A{}class B extends A{constructor(){try{this}catch(e){if(e instanceof ReferenceError)n++}super();this.a=41}}new B().a+n",
        "let x=0;class A extends null{constructor(){}}try{new A()}catch(e){if(e instanceof ReferenceError)x=42}x",
        "let x=0;class A extends null{}try{new A()}catch(e){if(e instanceof TypeError)x=42}x",
        "let k=0;class A{constructor(){if(!k++)throw 42}}class B extends A{constructor(){try{super()}catch(e){super().a=e}}}new B().a",
        "class A{constructor(){return {a:42}}}class B extends A{constructor(){super();return undefined}}new B().a",
        "class A{constructor(v){this.x=v}}class B extends A{}new (B.bind(null,42))().x",
        "class A{constructor(v){this.x=v}}let F=A.bind(null,42);F.prototype=A.prototype;class B extends F{}let b=new B();b instanceof B&&b.x",
        "let n=0;let base=()=>0;Object.defineProperty(base,'prototype',{get(){n++}});try{class A extends base{}}catch(e){if(e instanceof TypeError)n+=42}n",
        "let n=0;function F(){}let B=F.bind(null);Object.defineProperty(B,'prototype',{get(){n+=40;return null}});class C extends B{[++n](){}}new C() instanceof C&&n+1",
        "let n=0;class A{constructor(){n++}}class X{constructor(){n+=40}}class B extends A{constructor(){super(Object.setPrototypeOf(B,X))}}new B();new B();n+1",
        "class A{constructor(){this.x=42}}class B extends A{constructor(){try{return super()}finally{this.v=1}}}new B().x",
        "class A{constructor(a,b){this.sum=a+b}}class B extends A{}Array.prototype[Symbol.iterator]=()=>{throw 1};new B(40,2).sum",
        "let n=0;class A extends (n++,class {}){constructor(){return ()=>this}}let f=new A();try{f()}catch(e){if(e instanceof ReferenceError)n+=41}n",
        "let n=0;function A(){}A.prototype=1;try{class B extends A{[++n](){}}}catch(e){if(e instanceof TypeError)n+=42}n",
        "let n=0;class A{}class B extends A{constructor(){try{return 1}catch(e){n=1}}}try{new B()}catch(e){if(e instanceof TypeError)n+=42}n",
    ] {
        check(source);
    }
}

#[test]
fn derived_intrinsics_and_lexical_capture() {
    for source in [
        "class X extends Number{}let x=new X(42);x instanceof X&&x.valueOf()",
        "class A extends String{}let x=new A('abc');x instanceof A && x.length===3&&42",
        "class A extends Uint8Array{}let a=new A([42]);a instanceof A&&a[0]",
        "class A extends Iterator{next(){return {done:true}}}let a=new A();a instanceof Iterator && a instanceof A&&42",
        "class A extends Object{constructor(){()=>this;super()}}new A() instanceof A && 42",
        "class A{constructor(){this.f=42}}class B extends A{constructor(){return (()=>{super();return undefined})()}}new B().f",
        "class S extends Symbol{}let x=0;try{new S()}catch(e){if(e instanceof TypeError)x=42}x",
        "class B extends BigInt{}let x=0;try{new B()}catch(e){if(e instanceof TypeError)x=42}x",
        "class B extends ArrayBuffer{}let b=new B(4).slice(0,1);b instanceof B&&b.byteLength===1&&42",
        "class B extends ArrayBuffer{static get [Symbol.species](){return null}}let b=new B(4).slice(0,1);!(b instanceof B)&&b instanceof ArrayBuffer&&42",
        "function F(){return new.target} F()===undefined&&new F()===F&&42",
        "function F(){this.f=()=>new.target}let B=F.bind(null);new B().f()===F&&42",
        "class A{constructor(){this.t=new.target}}class B extends A{}class C extends B{}new C().t===C&&42",
        "class A{constructor(){this.t=new.target}}class B extends A{constructor(){let f=()=>new.target;super();this.f=f}}let b=new B();b.t===B&&b.f()===B&&42",
        "class A{constructor(x=new.target){this.v=x}}class B extends A{}new B().v===B&&42",
        "function f(){return ()=>()=>new.target}new f()()()===f&&42",
        "function f(){return ()=>new.target}f()()===undefined&&42",
        "class A{m(){return new.target}static f(){return new.target}}new A().m()===undefined&&A.f()===undefined&&42",
        "class A{}class B extends A{constructor(){let t=new.target;super();this.t=t}}new B().t===B&&42",
        "class A{}class B extends A{constructor(x=new.target){super();this.v=x}}new B().v===B&&42",
        "function F(){this.t=new.target}let K=F.bind(null);K.prototype=F.prototype;class B extends K{}new B().t===B&&42",
        "function G(){'use strict';return {v:new.target}}class A{constructor(){return G()}}new A().v===undefined&&42",
        "function F(){this.f=()=>[this,new.target]}let x=new F();x.f()[0]===x&&x.f()[1]===F&&42",
        "function f(){return new /*x*/ . target}new f()===f&&42",
    ] {
        check(source);
    }
}

#[test]
fn implicit_forwarding_preserves_base_identity_and_side_effects() {
    for source in [
        "function A(){this.a=arguments.length+arguments[2]}class B extends A{}new B(9,8,39).a",
        "function A(v){this.a=arguments.callee===A?v:0}class B extends A{}new B(42).a",
        "class A{constructor(v){this.v=v}}class B extends A{}new B(...[42]).v",
        "let a=0;class A{constructor(){a++;throw 41}}class B extends A{}try{new B()}catch(e){a+=e}a",
        "class A{constructor(){return {a:42}}}class B extends A{}new B().a",
        "function A(){this.a=40;return 0}class B extends A{}class C extends B{constructor(){super().a+=2}}new C().a",
        "class A{constructor(v){this.a=v}}class B extends A{}class C{constructor(v){this.a=v+2}}Object.setPrototypeOf(B,C);new B(40).a",
        "class A{constructor(){this.a=40}}class B extends A{constructor(){super();this.a+=2}}new B().a",
    ] {
        check(source);
    }
}

#[test]
fn an_implicit_constructor_can_reuse_the_callers_arguments() {
    fn allocations(target: &str) -> u64 {
        let source = format!(
            "class A{{constructor(x,y){{this.v=x+y}}}}class B extends A{{}}let o;for(let i=0;i<64;i++)o=new {target}(40,2);o.v"
        );
        let program = compile_script(&source).unwrap();
        let mut task = Task::start(&program, 1 << 18).unwrap();
        assert_eq!(task.resume(&mut 10000), Progress::Done(Value::Number(42.)));
        task.heap_stats().allocations
    }
    // The ordinary derived body allocates its environment and rest array
    // for every invocation. Direct forwarding reuses the input registers.
    let extra = if cfg!(feature = "disable-base-forwarding") {
        2 * 64
    } else {
        0
    };
    assert_eq!(allocations("A") + extra, allocations("B"));
}

#[test]
fn method_receivers_and_home_objects() {
    for source in [
        "class A{f(){return 42}}class B extends A{f(){return super.f()}}new B().f()",
        "class A{static f(){return 42}}class B extends A{static f(){return super.f()}}B.f()",
        "class A{set v(x){this.x=x}}class B extends A{f(){super.v=42;return this.x}}new B().f()",
        "class A{m(){return 42}}class B extends A{constructor(){super();this.x=super.m()}}new B().x",
        "let p={x:42},o={__proto__:p,f(){return super.x}};o.f()",
        "let o={__proto__:{get x(){return this.v}},f(){return ()=>super.x}};o.f.call({v:42})()",
        "let o={__proto__:{x:40},f(){super.x+=2;return this.x}};o.f()",
        "let o={__proto__:{x:41},f(){super.x++;return this.x}};o.f()",
        "let o={__proto__:{x:42},f(){return super.x++}};o.f()",
        "let o={__proto__:{x:42},f(){return super.x}};Object.setPrototypeOf(o,{x:41});o.f()+1",
        "let x=Symbol();let a={get [x](){return this.v}};let b={__proto__:a,f(){return super[x]},v:42};b.f()",
        "let o={__proto__:{get x(){return this.v}},f(a=super.x){return a},v:42};o.f()",
        "class A{static f(){return this.x}}class B extends A{static f(){return ()=>super.f()}}B.x=42;B.f()()",
        "class C extends null { f(){let n=0;try{super.x}catch(e){n=42}return n}}C.prototype.f()",
        "class C {m(){return super.toString.call(this)}}new C().m()==='[object Object]'&&42",
        "let o={f(){try{delete super.x}catch(e){return 42}}};o.f()",
        "let o={__proto__:{set x(v){this.y=v}},f(){super[{toString(){return 'x'}}]=42;return this.y}};o.f()",
    ] {
        check(source);
    }
}

#[test]
fn destructuring_super_references() {
    for source in [
        "class A{set x(v){this.v=v}}class B extends A{m(){[super.x]=[42]}}let b=new B();b.m();b.v",
        "let o={__proto__:{set x(v){this.v=v}},m(){({x:super['x']=42}={})}};o.m();o.v",
        "let k=Symbol();let o={__proto__:{set [k](v){this.v=v[1]}},m(){[...super[k]]=[0,42]}};o.m();o.v",
        "let o={__proto__:{set x(v){this.v=v}},m(){[super['x']=(Object.setPrototypeOf(this,{}),42)]=[]}};o.m();o.v",
        "let s=0;let o={m(){[super[(s=4,'x')]]={*[Symbol.iterator](){yield s*10+2}}}};o.m();o.x",
    ] {
        check(source);
    }
}

#[test]
fn super_keys_and_descriptor_effects() {
    for source in [
        "let x=41;class A{}class B extends A{constructor(){try{super[++x]}catch(e){if(e instanceof ReferenceError)x++}super()}}new B();x",
        "let p={x:42};let o={__proto__:p,m(){return super[{toString(){Object.setPrototypeOf(o,{x:0});return 'x'}}]}};o.m()",
        "let o={__proto__:{x:0},m(){return super[(Object.setPrototypeOf(o,{x:42}),'x')]}};o.m()",
        "let o={__proto__:{set x(v){this.y=v}},m(){super.x=(Object.setPrototypeOf(this,{}),42);return this.y}};o.m()",
        "let o={m(){super.x=42}};Object.defineProperty(o,'x',{value:0,writable:true});o.m();Object.keys(o).length===1&&o.x",
        "let x=41;class A{m(){super.x=0}}let a=new A();Object.defineProperty(a,'x',{set(v){x=0}});try{a.m()}catch(e){if(e instanceof TypeError)x++}x",
        "let a=Object.create({set x(v){this.y=0}});let o={m(){super.x=42}};o.m.call(a);a.x",
        "let p={};Object.defineProperty(p,'x',{value:41});let o={__proto__:p,m(){super.x=0;return super.x+1}};o.m()",
        "class A{get x(){return this.v}}class B extends A{m(){return ()=>()=>super.x}}B.prototype.m.call({v:42})()()",
        "let k=Symbol();let o={__proto__:{set [k](v){this.v=v}},m(){super[k]=42}};o.m();o.v",
    ] {
        check(source);
    }
}

#[test]
fn super_lifetimes_and_callbacks() {
    for source in [
        "let n=0;let o={__proto__:{x:40},m(){return ++super[{toString(){n++;return 'x'}}]}};o.m()+n",
        "let o={m(){super.length=1}};let a=[41,1];o.m.call(a);a[0]+a.length",
        "let a={f(){for(super.x of [41,42]){}return this.x}};a.f()",
        "let a={__proto__:{set x(v){this.y=arguments[0]+arguments.length}},f(){super.x=41;return this.y}};a.f()",
        "class A{get v(){return this.x}}class B extends A{constructor(){super();this.x=42;this.y=super.v}}new B().y",
        "class A{f(){return 40}}class B extends A{f(){let C=class extends A{g(){return super.f()+2}};return super.f()===40?new C().g():0}}new B().f()",
        "let a=[];for(let i=0;i<3;i++){let o={__proto__:{x:i+13},m(){return super.x}};a[i]=o.m}a[0]()+a[1]()+a[2]()",
        "let n=40;let o={m(){try{delete super[(n++,{toString(){n=0}})]}catch(e){if(e instanceof ReferenceError)n++}}};o.m();n",
        "let o={__proto__:{x:40},m(){return super.x}},p={__proto__:{x:2},m(){return super.x}};o.m()+p.m()",
        "let o={__proto__:{C:function(n){this.v=n}},f(){return new super.C(42)}};o.f().v",
    ] {
        check(source);
    }
}

#[test]
fn instance_fields_run_before_parameters_and_after_super() {
    for source in [
        "class A{x=42;constructor(v=this.x){this.v=v}}new A().v",
        "class A{x=39}class B extends A{y=this.x+3}new B().y",
        "class A{x=39}class B extends A{y=this.x+3;constructor(){let f=()=>super(); f()}}new B().y",
        "class A{static x=new A(); y=42} A.x.y",
        "class F extends Array{0=42}new F()[0]",
        "class A{x=39}class B extends A{y=this.x+3;constructor(v=super().y){this.z=v}}new B().z",
        "class A{constructor(){return {v:39}}}class B extends A{x=this.v+3}new B().x",
        "let n=42;class A{}class B extends A{x=++n;constructor(){return {}}}new B();n",
        "class A{constructor(){return {set x(v){throw v}}}}class B extends A{x=42}new B().x",
    ] {
        check(source);
    }
}

#[test]
fn field_names_are_shared_only_within_a_single_definition() {
    for source in [
        "let i=0;class C{[(i++,'x')]=40;static {i+=2}[(i++,'y')]=2} new C().x+i-2",
        "let f;for(let i=0;i<2;++i){class C{[i]=i}if(!i)f=C}new f()[0]+42",
        "let k='x';class A{[k]=42}k='y';new A().x",
        "class A{[Symbol.iterator] = function (){}}new A()[Symbol.iterator].name==='[Symbol.iterator]'?42:0",
        "let k=Symbol('a');class C{[k]=40;static [k]=2}C[k]+new C()[k]",
        "let n=39;let k={toString(){n++;return 'x'}};class C{[k]=1}n+new C().x+new C().x",
        "class C{__proto__=42}let c=new C();Object.getPrototypeOf(c)===C.prototype&&c.__proto__",
        "class C{1=42;get;set;static;}new C()[1]",
        "class C{x;static y}let d=Object.getOwnPropertyDescriptor(new C(),'x');d.enumerable&&d.configurable&&d.writable&&d.value===undefined&&Object.hasOwn(C,'y')&&42",
    ] {
        check(source);
    }
}

#[test]
fn static_elements_keep_their_scope_and_home() {
    for source in [
        "class A{static f(){return 40} get q(){return 41}}class B extends A{x=super.q; static {this.g=super.f()+1}} new B().x+B.g-40",
        "class A{static {var x=40;this.f=()=>x} static{var x=2;this.g=()=>x}}A.f()+A.g()",
        "class X{static {var k=1;} static {this.x=typeof k}}X.x==='undefined'?42:0",
        "class A{ x=new.target; static y=new.target} A.y===undefined&&new A().x===undefined?42:0",
        "let n=38;class C{static v=this.m();static{this.v++}static x=this.v+2;static m(){return ++n}}C.x",
        "let f=class C{static x=()=>C};let g=f;f=0;g.x()===g&&42",
        "let n=0;class C{static {n=n*10+4}static x=(n=n*10+2)}C.x",
        "class A{static get v(){return this.x}}class B extends A{static x=42;static{this.f=()=>super.v}} B.f()",
    ] {
        check(source);
    }
}

#[test]
fn field_closures_names_and_abrupt_completions() {
    for source in [
        "class A{x=()=>this}let a=new A();a.x()===a?42:0",
        "class A{x=class{static y=this.name}}new A().x.y==='x'?42:0",
        "class A{x=function(){}}new A().x.name==='x'?42:0",
        "class A{constructor(){return Object.freeze({})}}class B extends A{x=42}let r=0;try{new B()}catch(e){r=e instanceof TypeError?42:1}r",
        "class C {x=function(){return arguments[0]}}new C().x(42)",
        "let n=40;function stop(){throw 2}class C{x=stop();y=++n}try{new C()}catch(e){n+=e}n",
        "let n=40;try{class C{static x=++n;static{throw 1}static z=++n}}catch(e){n+=e}n",
        "let n=0;try{class C{static ['prototype']=1}}catch(e){if(e instanceof TypeError)n=42}n",
        "let n=0;try{class C{[C.name]=42}}catch(e){if(e instanceof ReferenceError)n=42}n",
        "class C{x=40;get f(){return this.x}y=()=>this.f+2}let f=new C().y;f()",
    ] {
        check(source);
    }
}

#[test]
fn private_fields_and_accessors_are_initialized_in_spec_order() {
    for source in [
        "class A{#x=42;get(){return this.#x}}new A().get()",
        "class A{static #x=42;static get(){return this.#x}}A.get()",
        "class A{#m(){return 42} x=this.#m()}new A().x",
        "class A{static x=this.#m();static #m(){return 42}}A.x",
        "class A{#x=39;get #p(){return this.#x} set #p(v){this.#x=v+1}f(){this.#p+=2;return this.#x}}new A().f()",
        "class C{#x=40;get #value(){return this.#x}set #value(v){this.#x=arguments[0]}f(){this.#value+=2;return this.#value}}new C().f()",
        "class C{a=(#m in this)&&!(#x in this);#x=42;#m(){} f(){return this.a&&this.#x}}new C().f()",
    ] {
        check(source);
    }
}

#[test]
fn private_brands_are_not_public_or_inherited() {
    for source in [
        "class A{#x;static has(o){return #x in o}}A.has(new A())?42:0",
        "class A{#x;static has(o){return #x in o}}A.has(Object.create(new A()))?0:42",
        "class A{#x=41;inc(){return ++this.#x}} Object.freeze(new A()).inc()",
        "class A{#x=42;f(){return this.#x}}let a=new A();a['#x']=0;a.f()",
        "class A{#x;static has(o){return #x in o}} class B extends A{} A.has(new B())?42:0",
        "class A{#x=40;get(){return this.#x}}class B extends A{#x=2;sum(){return this.#x+super.get()}}new B().sum()",
        "class C{#x=42;get x(){return this.#x}}Object.getOwnPropertySymbols(new C()).length===0?42:0",
        "let o=Object.freeze({});class B{constructor(){return o}}class C extends B{#x=40;static f(){return ++o.#x}}new C();let n=C.f();try{new C()}catch(e){if(e instanceof TypeError)n++}n",
        "class A{#x;static has(o){return #x in o}}let n=0;try{A.has(1)}catch(e){if(e instanceof TypeError)n=42}n",
        "class A{static #x=42;static f(){return this.#x}}class B extends A{}let n=0;try{B.f()}catch(e){n=A.f()}n",
    ] {
        check(source);
    }
}

#[test]
fn private_lexical_cells_survive_nested_class_evaluation() {
    for source in [
        "class A{#x=40;f(){let c=class {#x=2;get(){return this.#x}};return this.#x+new c().get()}} new A().f()",
        "class A{#x=42;f(){let c=class {get(o){return o.#x}};return new c().get(this)}} new A().f()",
        "class A{#fields=40;#keys=2;f(){return this.#fields+this.#keys}}new A().f()",
        "class C{#x=42;static {this.f=(o)=>o.#x}}C.f(new C())",
        "let C,D;for(let i=0;i<2;i++){class A{#x=i;static f(a){return #x in a}}if(i)C=A;else D=A}C.f(new C())&&!D.f(new C())?42:0",
        "class A{#x=42; f(){return ()=>()=>this.#x}}new A().f()()()",
        "class A{#x=42; f(){return class B extends (this.#x===42?A:Object){#x=0;g(){return this.#x}}}}let B=new A().f();new B().g()+42",
    ] {
        check(source);
    }
}

#[test]
fn private_values_retain_names_identity_and_references() {
    for source in [
        "class A{#x=()=>42;get(){return this.#x.name==='#x'&&this.#x()}}new A().get()",
        "class A{#x;f(){[this.#x]=[42];return this.#x}}new A().f()",
        "class A{#x;f(){for(this.#x of [42]){}return this.#x}}new A().f()",
        "class A{#m(){}get(){return this.#m}}new A().get()===new A().get()?42:0",
        "class A{#m(){}get(){return this.#m.name}}new A().get()==='#m'?42:0",
        "class C{#m(){} get #g(){} set #s(v){}f(){let n=0;try{this.#m=0}catch(e){n+=40}try{this.#g=0}catch(e){n++}try{this.#s}catch(e){n++}return n}}new C().f()",
        "let s=Symbol('x');class C{[s]=0;#x={a:40};get #v(){return this.#x.a} #m(){return this.#v+2} f(){return this.#m()}}new C().f()",
        "class C{#x=class {};static g(o){return o.#x.name}} C.g(new C())==='#x'?42:0",
    ] {
        check(source);
    }
}

#[test]
fn private_elements_keep_receivers_through_calls_and_side_effects() {
    for source in [
        "class C{#x=40; f(o){return o.#x+=2}}let x=new C(); x.f(x)",
        "class C{#x=40; get #p(){return this.#x} set #p(v){this.#x=v} f(){return this.#p++ + this.#x-39}}new C().f()",
        "class C{#x=21;#f(){return this.#x*2}g(){return this.#f.call(this)}}new C().g()",
        "class B{f(){return 40}}class C extends B{#m(){return super.f()+2}x=this.#m()}new C().x",
        "class A{static #x=42;static m(){return class B{static [A.#x]=42}}}A.m()[42]",
        "class C{#x=42;f(){return class D extends (this.#x===42?Object:null){static y=42;#x=1}}}new C().f().y",
        "class C{#x=40;f(){let o=this;return class D{static #x=2;static z=this.#x+40}}}new C().f().z",
        "class C{#x=41;f(){return (#x in this)?++this.#x:0}}new C().f()",
        "class C{#m(){return this.#x}#x=42;f(){return this.#m()}}let f=new C().f;f.call(new C())",
        "class C{#x=42;f(a=this.#x){return a}}new C().f()",
        "class C{#x=42;f(){let t=this;return function(){return t.#x}}}new C().f()()",
        "class C{static f(o){return #x in o}#x=42} C.f({})?0:42",
        "class C{static #x=(Object.preventExtensions(this),42);static f(){return this.#x}} C.f()",
        "class C{#x=(Object.preventExtensions(this),42);get x(){return this.#x}}new C().x",
        "class A{#x=42;f(){return new (class {g(o){return o.#x}})().g(this)}}new A().f()",
    ] {
        check(source);
    }
}

#[test]
fn unicode_names_and_canonically_distinct_bindings() {
    for source in [
        r"let 变量=42;变量",
        r"let \u{10400}=42;𐐀",
        r"let a=40; \u0061+=2;a",
        r"let \u{0061}=41; ++a",
        r"let abc=42;\u0061bc",
        r"let ℘=41;℘+1",
        r"let a\u200db=42;a‍b",
        r"let _\u0301=42;_́",
        r"let \u{24}=42;$",
        r"let α=40;let \u03b2=2;α+β",
    ] {
        check(source);
    }
}

#[test]
fn member_names_and_destructuring_decode_escapes() {
    for source in [
        r"let o={\u0061:42};o.a",
        r"let o={a:42};o.\u0061",
        r"let o={\u0069f:42};o.if",
        r"let \u0061=42;({a}).\u0061",
        r"let \u0061=42;({\u0061}).a",
        r"let {\u0061}={a:42};a",
        r"let {x:\u0061}={x:42};a",
        r"let [\u0061]=[42];a",
        r"let a;[\u0061]=[42];a",
    ] {
        check(source);
    }
}

#[test]
fn class_names_and_private_names_are_resolved_by_spelling() {
    for source in [
        r"function \u0066(\u0078){return x+1}f(41)",
        r"function g(\u0078=42){return ()=>x}g()()",
        r"let \u0066=()=>0;f.name==='f'?42:0",
        r"let x={\u006d(){return 42}};x.m()",
        r"class \u0041{#\u0078=42;get(){return this.#x}}new A().get()",
        r"class A{#x=42;get(){return this.#\u0078}}new A().get()",
        r"class A{#\u006d(){return 42}get(){return this.#m()}}new A().get()",
        r"class A{get #\u0078(){return 42}set #x(t){} f(){return this.#x}}new A().f()",
        r"class A{c\u006fnstructor(){this.x=42}}new A().x",
        r"class A{#v=42;static f(o){return #\u0076 in o}} A.f(new A())?42:0",
    ] {
        check(source);
    }
}

#[test]
fn escaped_references_survive_calls_patterns_and_captures() {
    for source in [
        r"let n=0;for(let \u0078 of [42]){n+=x}n",
        r"try{throw 42}catch(\u0065){e}",
        r"let \u00e9=40,e\u0301=2;é+é",
        r"let \u0061=40;a+=2;let t='\u0061';a",
        r"let o={\u005f_proto__:{v:42}};o.v",
        r"let f=(\u0061)=>a;f(42)",
        r"let s='\\u0061';let \u0061=42;s.length===6?a:0",
        r"let a=41;\u0061++;a",
        r"function f(\u0061){return arguments[0]+a}f(21)",
        r"let C=class \u0041{f(){return A===C?42:0}};new C().f()",
        r"let \u0061=40;class C{static{this.x=a+2}}C.x",
        r"let a=0;for(\u0061 of [42]){}a",
        r"class C{static #\u2118=42;static get(){return this.#℘}}C.get()",
        r"function \u0066(){return f.name==='f'?42:0}f()",
        r"let а=40,a=2;а+a",
    ] {
        check(source);
    }
}

#[test]
fn wide_private_keys_stay_hidden_and_live_across_collections() {
    let private = (0..270).map(|i| format!("#k{i};")).collect::<String>();
    let src = format!(
        "class C{{#m(){{return 40}} [7]=1; {private} #v=1; get #p(){{return this.#v}} f(){{return #k267 in this?this.#m()+this.#p+this[7]:0}}}}new C().f()"
    );
    check(&src);
}

#[test]
fn many_keys_in_sibling_classes_use_distinct_environments() {
    let fields = (0..132).map(|i| format!("#k{i};")).collect::<String>();
    let src = format!(
        "class A{{{fields} static f(o){{return #k131 in o}}}}class B{{{fields} static f(o){{return #k131 in o}}}}let a=new A();A.f(a)&&!B.f(a)?42:0"
    );
    check(&src);
}

#[test]
fn implicit_global_writes_share_state_only_when_reached() {
    check("function put(){answer=42} function read(){return answer} put(); read()");
    check(
        "try{while((function(){throw 1})()) unseen=2}catch(e){} typeof unseen==='undefined'?42:0",
    );
    check("function put(){'use strict';missing=1} let v=0;try{put()}catch(e){v=42}v");
}

#[test]
fn global_declarations_shadow_inherited_methods() {
    check("var toString=String.prototype.toString;toString.call('42')==='42'&&42");
    check("var valueOf=42; function read(){return valueOf} read()");
    check("var hasOwnProperty;typeof hasOwnProperty==='undefined'&&42");
}

#[test]
fn constructor_regexp_code_units() {
    for source in [
        r#"Function("return /[\\uD83D\uDC38]/u")().test("🐸")===false&&42"#,
        r#"Function("a=/[\uD83D\\uDC38]/u","return a")().test("🐸")===false&&42"#,
        r#"Function("return /\uD83D/")().source.length===1&&42"#,
        r#"(function*(){}).constructor("yield /[\\uD83D\uDC38]/u")().next().value.test("🐸")===false&&42"#,
        r#"globalThis.n=0;(async function(){}).constructor("x=(globalThis.n=/\uD83D/.source.length)","")();globalThis.n+41"#,
        r#"Function("p='é'","a=/\uD83D/","return a.source.length + /\uDC38/.source.length + 40")()"#,
        r#"Function("a=1","b=/\uD800/","return ()=>b.source.length+41")()()"#,
        r#"globalThis.n=0;(async function*(){}).constructor("x=(globalThis.n=/\uD83D/.source.length)","")();globalThis.n+41"#,
    ] {
        check(source);
    }
}

#[test]
fn dynamic_raw_template_code_units() {
    for source in [
        r#"eval("String.raw`\uD800`")==="\uD800"&&42"#,
        r#"Function("return String.raw`\uDFFF`")()==="\uDFFF"&&42"#,
        r#"eval("String.raw`é\uD800${2}\uDC00`")==="é\uD8002\uDC00"&&42"#,
        r#"eval("String.raw`a\r\n\uD800\rb`")==="a\n\uD800\nb"&&42"#,
        r#"eval("String.raw`\\uD800\uDC00`")==="\\uD800\uDC00"&&42"#,
        r#"eval("String.raw`\\\uD800`")==="\\\uD800"&&42"#,
        r#"eval("((s)=>s[0]===undefined&&s.raw[0]==='\\\\xZ\uD800')`\\xZ\uD800`")&&42"#,
        r#"Function("a=String.raw`\uD800`","return a+String.raw`\uDFFF`")()==="\uD800\uDFFF"&&42"#,
        r#"eval("String.raw`\uD800`").length+41"#,
    ] {
        check(source);
    }
}

#[test]
fn dynamic_template_site_indices() {
    for source in [
        r#"eval("String.raw`hello`")==="hello"&&42"#,
        r#"Function("return String.raw`abc${3}def`")()==="abc3def"&&42"#,
        r#"eval("((s)=>s.raw[0]+s[1])`ab${3}cd`")==="abcd"&&42"#,
        r#"let f=Function("return ((t)=>t)`xyz`");let g=Function("return ((t)=>t)`xyz`");f()===f()&&f()!==g()&&f()[0]==="xyz"&&42"#,
    ] {
        check(source);
    }
}

#[test]
fn retained_dynamic_source_units() {
    for source in [
        r#"Function("return '\uD800'").toString().includes("\uD800")&&42"#,
        r#"eval("(x=> '\uDC00')").toString()==="x=> '\uDC00'"&&42"#,
        r#"eval("function f(){/*\uD800*/return '\\uD800'}; f").toString()==="function f(){/*\uD800*/return '\\uD800'}"&&42"#,
        r#"Function("x='\uD800'","return ()=>/*\uDFFF*/x")().toString()==="()=>/*\uDFFF*/x"&&42"#,
        r#"eval("(()=> 'é\\\uD800')").toString()==="()=> 'é\\\uD800'"&&42"#,
        r#"eval("(()=>{let a='\uD800';return ()=>a})")().toString()==="()=>a"&&42"#,
    ] {
        check(source);
    }
}
