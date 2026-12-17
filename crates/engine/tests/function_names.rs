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
