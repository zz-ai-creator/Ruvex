#[path = "support/stepped.rs"]
mod stepped;
use ruvex_engine::compile_script;
use stepped::check;
#[test]
fn basic() {
    check(r#"`4${2}`==='42'?42:0"#);
}

#[test]
fn nested() {
    check(r#"`${`${4}`}${2}`==='42'?42:0"#);
}

#[test]
fn order() {
    check(
        r#"let s='';let a={toString(){s+='a';return 4},valueOf(){throw 0}};`${a}${(s+='b',2)}`==='42'&&s==='ab'?42:0"#,
    );
}

#[test]
fn hint() {
    check(r#"let a={[Symbol.toPrimitive](h){return h==='string'?42:0}};`${a}`==='42'?42:0"#);
}

#[test]
fn symbol() {
    check(r#"let n=0;try{`${Symbol()}${n++}`}catch(e){if(e instanceof TypeError)n+=42}n"#);
}

#[test]
fn values() {
    check(r#"`${null}${undefined}${false}${42n}${-0}`==='nullundefinedfalse420'?42:0"#);
}

#[test]
fn identity() {
    check(r#"function tag(t){return t}function f(){return tag`a`}f()===f()&&f()!==tag`a`?42:0"#);
}

#[test]
fn frozen() {
    check(
        r#"function f(s){return Object.isFrozen(s)&&Object.isFrozen(s.raw)&&Array.isArray(s)&&Array.isArray(s.raw)?42:0}f`a${0}b`"#,
    );
}

#[test]
fn descriptor() {
    check(
        r#"function tag(s){let d=Object.getOwnPropertyDescriptor(s,'raw');return !d.writable&&!d.configurable&&!d.enumerable&&Object.keys(s).join()==='0,1'?42:0}tag`a${1}`"#,
    );
}

#[test]
fn receiver() {
    check(r#"let o={n:40,t(s,a){return this.n+a}};o.t`${2}`"#);
}

#[test]
fn primitive() {
    check(r#"let k=Symbol();function f(s,v){return v===k?42:0}f`${k}`"#);
}

#[test]
fn invalid() {
    check(
        r#"function t(s){return s[0]===undefined&&s.raw[0]==='\\u{}'&&s[1]==='ok'?42:0}t`\u{}${0}ok`"#,
    );
}

#[test]
fn raw() {
    check(r#"String.raw`\n${4}${2}`==='\\n42'?42:0"#);
}

#[test]
fn escaped() {
    check(r#"`\`\${42}\u{1F601}\uD801`==='`${42}\uD83D\uDE01\uD801'?42:0"#);
}

#[test]
fn proxy() {
    check(r#"let p=new Proxy(function(){},{apply(t,r,a){return a[0].length+a[1]}});p`${40}`"#);
}

#[test]
fn sequence() {
    check(r#"let i=0;`${i++,4}${i+1}`==='42'?42:0"#);
}

#[test]
fn suspend() {
    check(r#"function* f(){return `4${yield 1}`}let g=f();g.next();g.next(2).value==='42'?42:0"#);
}

#[test]
fn constructor() {
    check(r#"function f(){return function(){this.n=42}}new f``().n"#);
}

#[test]
fn tag_chain() {
    check(r#"function f(t){return v=>t[0]+v[0]}f`4``2`==='42'?42:0"#);
}

#[test]
fn factory() {
    check(r#"function make(){return function(){return (t=>t)`x`}}make()()===make()()?42:0"#);
}

#[test]
fn delimiters() {
    check(r#"let f=(x=`)/*${`}`}`)=>x;f()===')/*}'?42:0"#);
}

#[test]
fn revoked() {
    check(
        r#"let p=Proxy.revocable({},{});p.revoke();let n=0;try{`${p.proxy}`}catch(e){n=e instanceof TypeError?42:0}n"#,
    );
}

#[test]
fn conversion_getter() {
    check(
        r#"let n=0;let o={get toString(){n++;return ()=>({})},valueOf(){n++;return 40}};`${o}`==='40'?n+40:0"#,
    );
}

#[test]
fn strict() {
    check(
        r#"'use strict';function f(s){try{s[0]=1}catch(e){return e instanceof TypeError?42:0}}f`a`"#,
    );
}

#[test]
fn newlines() {
    check(
        "function f(s){return s[0]==='a\\nb\\ncd'&&s.raw[0]==='a\\nb\\nc\\\\\\nd'?42:0}f`a\rb\r\nc\\\r\nd`",
    );
}

#[test]
fn grammar() {
    for src in [
        r"`\8`",
        r"`\07`",
        r"`\x0`",
        r"`\u{}`",
        r"`\u{110000}`",
        "`",
        "`${}`",
        "`${1",
        "o?.t`x`",
        "f?.``",
    ] {
        assert!(compile_script(src).is_err(), "{src}");
    }
}

#[test]
fn tagged_argument_list_over_register_window() {
    use ruvex_engine::{Progress, Task, Value};
    let mut s = String::from(
        "function f(s){return s.length===261 && arguments.length===261 && arguments[260]===259?42:0}f`",
    );
    for i in 0..260 {
        s.push_str("${");
        s.push_str(&i.to_string());
        s.push('}');
    }
    s.push('`');
    let program = compile_script(&s).unwrap();
    let mut task = Task::start(&program, 1 << 18).unwrap();
    assert_eq!(
        task.resume(&mut 100_000),
        Progress::Done(Value::Number(42.))
    );
}

#[test]
fn repeated_collections_keep_sites_and_conversion_effects() {
    use ruvex_engine::{Progress, Task, Value};
    let p = compile_script(
        r#"
        let calls=0, previous;
        function tag(s,x){if(previous && s!==previous)throw 0;previous=s;return x}
        function build(x){return tag`a${x}b`}
        let input={toString(){calls++;return 4}};
        for(let i=0;i<3200;i++){
            if(build(`${input}2`)!=='42')throw 1;
        }
        calls===3200?42:0
    "#,
    )
    .unwrap();
    for bytes in [131072, 169044, 204800] {
        let mut task = Task::with_limits(&p, 1 << 18, bytes).unwrap();
        assert_eq!(
            task.resume(&mut 1_000_000),
            Progress::Done(Value::Number(42.))
        );
        assert!(task.heap_stats().collections > 0);
    }
}

#[test]
fn evaluation_order_and_prototype_mutation() {
    check(
        "let log='';let o={get t(){log+='a';return function(s,v){return log==='ab'&&this===o?v:0}}};o.t`${(log+='b',42)}`",
    );
    check(
        "let n=0;Object.defineProperty(Array.prototype,0,{set(v){n++}});function f(s){return s[0]==='abc'&&s.raw[0]==='abc'&&n===0?42:0}f`abc`",
    );
    check("let String=null;`${4}2`==='42'?42:0");
    check("let n=0;try{null`${n=42}`}catch{}n");
}
