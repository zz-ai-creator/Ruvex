#[path = "support/stepped.rs"]
mod stepped;

use ruvex_engine::{Value, compile_script, compile_scripts, execute};
use stepped::check;

#[test]
fn multiple_scripts_keep_independent_ranges() {
    let p=compile_scripts(&[
        "/*top level*/ function a(){return () => 42}",
        "let b=class B{static m(){}};",
        "String(a())==='() => 42' && String(b.m)==='m(){}' && String(b)==='class B{static m(){}}'?42:0"
    ]).unwrap();
    let source = p.function_text().unwrap();
    assert_eq!(
        source.text,
        "function a(){return () => 42}class B{static m(){}}"
    );
    assert_eq!(p.function_source(0), None);
    assert_eq!(execute(&p, 10000, 1 << 18), Ok(Value::Number(42.)));
}

#[test]
fn function_text_is_shared_and_can_be_discarded() {
    let body = "function x(){return (a=>b=>a+b)}";
    let p = compile_script(&format!(
        "{body};[x,x(),x()(1)].every(v=>String(v).indexOf('[native code]')>=0)?42:0"
    ))
    .unwrap();
    assert_eq!(p.function_text().unwrap().text.matches("a+b").count(), 1);
    let stripped = p.without_function_text();
    assert!(stripped.function_text().is_none());
    assert_eq!(execute(&stripped, 10000, 1 << 18), Ok(Value::Number(42.)));
}

#[test]
fn no_function_text_for_plain_code() {
    assert!(
        compile_script("let k=1;k+2")
            .unwrap()
            .function_text()
            .is_none()
    );
}

#[test]
fn function_body() {
    check(
        "function f(a){ /*inside*/ return a; }\nf.toString()==='function f(a){ /*inside*/ return a; }'?42:0",
    );
}

#[test]
fn arrow_scope() {
    check(r#"let a=x => x+1; a.toString()==='x => x+1'?42:0"#);
}

#[test]
fn arrow_group() {
    check(r#"let a=( x ) => (x*3);a.toString()==='( x ) => (x*3)'?42:0"#);
}

#[test]
fn generator_method() {
    check(r#"let p={*g(){yield 1}};p.g.toString()==='*g(){yield 1}'?42:0"#);
}

#[test]
fn generator_syntax() {
    check(r#"let g=function* (a){yield a};g.toString()==='function* (a){yield a}'?42:0"#);
}

#[test]
fn object_method() {
    check(
        r#"let o={/****/get size(){return 42}};let f=Object.getOwnPropertyDescriptor(o,'size').get;f.toString()==='get size(){return 42}'?42:0"#,
    );
}

#[test]
fn computed_method() {
    check(r#"let key='a',o={[key](){return 42}};o.a.toString()==='[key](){return 42}'?42:0"#);
}

#[test]
fn class_text() {
    check(
        r#"class A{constructor(){this.v=3}test(){}} A.toString()==='class A{constructor(){this.v=3}test(){}}'?42:0"#,
    );
}

#[test]
fn class_default() {
    check(r#"let C=class /* C */ { };C.toString()==='class /* C */ { }'?42:0"#);
}

#[test]
fn static_method() {
    check(r#"class A{static /*tag*/ m () {}} A.m.toString()==='m () {}'?42:0"#);
}

#[test]
fn private_method() {
    check(r#"class A{#x(){} m(){return this.#x}}new A().m().toString()==='#x(){}'?42:0"#);
}

#[test]
fn anonymous() {
    check(r#"let f=(function  () { });f.toString()==='function  () { }'?42:0"#);
}

#[test]
fn unicode() {
    check(r#"let f=function π(){return 'λ'};f.toString()==="function π(){return 'λ'}"?42:0"#);
}

#[test]
fn unicode_escape() {
    check(r#"let f=function \u0061(){};f.toString()==='function \\u0061(){}'?42:0"#);
}

#[test]
fn nested() {
    check(
        r#"function outer(){return function (){return 42}}outer().toString()==='function (){return 42}'?42:0"#,
    );
}

#[test]
fn nested_arrow() {
    check(r#"let f=x=>y=>x+y;f(1).toString()==='y=>x+y'?42:0"#);
}

#[test]
fn inner_whitespace() {
    check(
        "function f(){\r\n  return 1;\n}f.toString()==='function f(){\\r\\n  return 1;\\n}'?42:0",
    );
}

#[test]
fn frozen_name() {
    check(
        r#"function f(){}Object.defineProperty(f,'name',{value:'other'});f.toString()==='function f(){}'?42:0"#,
    );
}

#[test]
fn builtin_name() {
    check(
        r#"["$&", "$+", "$`", "$'"].every(k=>{
        const g=Object.getOwnPropertyDescriptor(RegExp,k).get;
        if(g.name!=="get "+k)return false;
        Object.defineProperty(g,"name",{value:"renamed"});
        return String(g)==='function get ["'+k+'"]() { [native code] }';
    })&&42"#,
    );
    check(
        r#"let f=Array.prototype.join;Object.defineProperty(f,'name',{value:'other'});let t=Function.prototype.toString.call(f);t.indexOf('join')>=0&&t.indexOf('[native code]')>=0?42:0"#,
    );
}

#[test]
fn bound_native() {
    check(r#"let b=(function x(){}).bind(1);b.toString().indexOf('[native code]')>=0?42:0"#);
}

#[test]
fn proxy_native() {
    check(
        r#"let r=Proxy.revocable(function t(){},{});r.revoke();Function.prototype.toString.call(r.proxy).indexOf('[native code]')>=0?42:0"#,
    );
}

#[test]
fn non_callable() {
    check(
        r#"let n=0;try{Function.prototype.toString.call({})}catch(e){n=e instanceof TypeError?42:0}n"#,
    );
}

#[test]
fn function_bitwise() {
    check(r#"let f=function(){};((f|0)===0&&+f!==+f)?42:0"#);
}

#[test]
fn as_string() {
    check(r#"let f=()=>42;String(f)==='()=>42'?42:0"#);
}

#[test]
fn outer_arrow() {
    check(r#"let a=x=>y=>x+y /*trailing*/ ;a.toString()==='x=>y=>x+y'?42:0"#);
}

#[test]
fn before_comma() {
    check(r#"let f=(x=>x   /*drop*/),g=3;f.toString()==='x=>x'?42:0"#);
}

#[test]
fn arrow_assign() {
    check(r#"let a=x=>x=1  ;a.toString()==='x=>x=1'?42:0"#);
}

#[test]
fn arrow_conditional() {
    check(r#"let f=x=>x? 1 : 2 /*e*/;String(f)==='x=>x? 1 : 2'?42:0"#);
}

#[test]
fn member_arrow() {
    check(r#"let f=x=>x.a .b /*trailing*/;String(f)==='x=>x.a .b'?42:0"#);
}

#[test]
fn class_field() {
    check(r#"class A{f= x=> x*2 /*end*/ ;}String(new A().f)==='x=> x*2'?42:0"#);
}

#[test]
fn default_param() {
    check(r#"function f(a=()=>1 /*end*/){return a} String(f())==='()=>1'?42:0"#);
}

#[test]
fn overlap() {
    check(r#"let o={ [(()=> 'k')()](){} }; String(o.k)==="[(()=> 'k')()](){}"?42:0"#);
}

#[test]
fn class_derived() {
    check(
        r#"class A extends Object { x = 1; } String(A)==='class A extends Object { x = 1; }'?42:0"#,
    );
}

#[test]
fn static_generator() {
    check(r#"class A {static * /*c*/ x(){yield 1}} String(A.x)==='* /*c*/ x(){yield 1}'?42:0"#);
}

#[test]
fn setter() {
    check(
        r#"let f=Object.getOwnPropertyDescriptor({set /*a*/ x(b){}},'x').set;String(f)==='set /*a*/ x(b){}'?42:0"#,
    );
}

#[test]
fn never_read_name() {
    check(
        r#"let f=Array.prototype.map;Object.defineProperty(f,'name',{get(){throw 1}});let s=String(f);s.indexOf('map')>=0?42:0"#,
    );
}

#[test]
fn never_read_proxy() {
    check(
        r#"let p=new Proxy(()=>1,{get(){throw 1}});Function.prototype.toString.call(p).indexOf('[native code]')>=0?42:0"#,
    );
}

#[test]
fn symbol_name() {
    check(
        r#"let f=Function.prototype[Symbol.hasInstance];delete f.name;String(f).indexOf('[Symbol.hasInstance]')>=0?42:0"#,
    );
}

#[test]
fn descriptor() {
    check(
        r#"let d=Object.getOwnPropertyDescriptor(Function.prototype,'toString');d.writable&&!d.enumerable&&d.configurable&&d.value.length===0&&d.value.name==='toString'?42:0"#,
    );
}

#[test]
fn source_utf16() {
    check(r#"let a=()=> '🌐';String(a)==="()=> '🌐'"?42:0"#);
}

#[test]
fn extended_class_source_survives_reflection_with_explicit_embedded_limits() {
    use ruvex_engine::{compile_script_with_large_functions, compile_scripts_with_large_functions};
    let class = format!(
        "class C {{/*{}*/ #x=42; read(){{return this.#x}} }}",
        "λ".repeat(34000)
    );
    let expected = class.encode_utf16().count();
    let check = format!("String(C).length==={expected} && new C().read()");
    let script = format!("{class};{check}");
    assert!(
        ruvex_engine::CompileLimits::embedded()
            .script(&script)
            .is_err()
    );
    assert!(compile_script(&script).is_ok());
    assert!(compile_script_with_large_functions(&script, script.len() - 1).is_err());
    for p in [
        compile_script_with_large_functions(&script, script.len()).unwrap(),
        compile_scripts_with_large_functions(&[&class, &check], class.len()).unwrap(),
    ] {
        assert!(p.function_text().unwrap().text.contains(&class));
        assert_eq!(execute(&p, 20000, 1 << 20), Ok(Value::Number(42.)));
    }
}

#[test]
fn extended_source_decodes_large_literals_within_the_admitted_span() {
    use ruvex_engine::compile_script_with_limit;
    let prefix = "a".repeat(65537);
    for script in [
        format!(r#"let s='{prefix}\x2a';s.charCodeAt(65537)"#),
        format!(r#"let s=`{prefix}\u002a`;s.charCodeAt(65537)"#),
        format!(
            r#"function tag(t){{return t[0]===undefined && t.raw[0].length===65539 && 42}}tag`{prefix}\8`"#
        ),
        format!(r#"let x={{'{prefix}':42}};x['{prefix}']"#),
    ] {
        assert!(
            ruvex_engine::CompileLimits::embedded()
                .script(&script)
                .is_err()
        );
        assert!(compile_script(&script).is_ok());
        assert!(compile_script_with_limit(&script, script.len() - 1).is_err());
        let p = compile_script_with_limit(&script, script.len()).unwrap();
        assert_eq!(execute(&p, 20000, 1 << 20), Ok(Value::Number(42.)));
    }
}

#[test]
fn extended_raw_template_preserves_unpaired_surrogates_and_line_endings() {
    use ruvex_engine::compile_script_utf16_with_large_functions;
    let mut src: Vec<u16> = "function tag(t){return t.raw[0].length===65539 && t.raw[0].charCodeAt(65538)===55296 && 42}tag`".encode_utf16().collect();
    src.extend(core::iter::repeat_n(97, 65537));
    src.extend([13, 10, 0xd800, 96]);
    let p = compile_script_utf16_with_large_functions(&src, 256 << 10).unwrap();
    assert_eq!(execute(&p, 20000, 1 << 20), Ok(Value::Number(42.)));
}

#[test]
fn standard_and_custom_compilation_boundaries() {
    use ruvex_engine::CompileLimits;
    let limits = CompileLimits::default();
    assert_eq!(
        (
            limits.source_bytes(),
            limits.function_bytes(),
            limits.total_bytes()
        ),
        (16 << 20, 4 << 20, 64 << 20)
    );
    let mut source = " ".repeat((16 << 20) - 2);
    source.push_str("42");
    let program = compile_script(&source).unwrap();
    assert_eq!(execute(&program, 1000, 1 << 18), Ok(Value::Number(42.)));
    source.push(' ');
    assert!(compile_script(&source).is_err());
    let head = "function f(){/*";
    let tail = "*/return 42}";
    let mut body = format!(
        "{head}{}{tail}",
        "a".repeat((4 << 20) - head.len() - tail.len())
    );
    let p = compile_script(&body).unwrap();
    assert_eq!(p.function_source(1), Some(body.as_str()));
    body.insert(head.len(), 'a');
    assert!(compile_script(&body).is_err());
    let custom = CompileLimits::custom(6, 6, 8);
    assert!(custom.scripts(&["123456", "42"]).is_ok());
    assert!(custom.scripts(&["123456", " 42"]).is_err());
    assert!(custom.script_utf16(&[97; 7]).is_err());
    assert!(custom.script("1234567").is_err());
}
