use Exception::*;
use Value::*;
use ruvex_engine::{
    Error, Exception, Progress, Task, Value, compile_script, evaluate_script, initial_global,
};

fn result(s: &str) -> Result<Value, Error> {
    evaluate_script(s, 100_000, 8192)
}

#[test]
fn global_var_preserves_existing_realm_properties() {
    for src in [
        "var Math; Math.abs(-42)",
        "delete JSON && typeof JSON==='undefined' && 42",
        "x=1;delete x && typeof x==='undefined' && 42",
        "var eval; delete eval; eval=42; globalThis.eval",
        "var Math; delete globalThis.Math; typeof Math==='undefined' && 42",
        "var eval; eval('40+2')",
        "var eval; for ([eval] of [[42]]) {} globalThis.eval",
        "var Array; Array=42; globalThis.Array",
        "var eval; delete eval && typeof eval==='undefined' && !('eval' in globalThis) && 42",
        "var eval; let d=Object.getOwnPropertyDescriptor(globalThis,'eval'); d.configurable&&!d.enumerable&&d.writable&&42",
    ] {
        assert_eq!(result(src), Ok(Number(42.0)), "{src}");
    }
}

#[test]
fn hoisting_and_block_shadowing_are_lexical() {
    for (s, v) in [
        ("x;{var x=42;}", Undefined),
        ("var x=11;{var x;}x", Number(11.)),
        ("{let x=1;}{var x=2;}x", Number(2.)),
        ("{let x=1; x;}var x=42", Number(1.)),
        ("var a=20,b=a+1;{const x=b;a=x*2;} a", Number(42.)),
        (
            "let a=1; { let b=a; { let a=b+1; a; } var z;} let c=3;",
            Number(2.),
        ),
        (
            "let $var=5,_2=9;{let $var=_2; $var}var variable",
            Number(9.),
        ),
        ("let truefalse=1; truefalse", Number(1.)),
        ("(x) = 1; var x; x", Number(1.)),
        ("let a=2; a+(a=42)", Number(44.)),
        ("let x,y; x=y=42; y", Number(42.)),
        ("false ? missing : 42; const missing=4", Number(42.)),
        ("let a=2\n{let a=3\n a = a * 2}\na", Number(2.)),
    ] {
        assert_eq!(result(s), Ok(v), "{s}");
    }
}

#[test]
fn errors_precede_execution_and_preserve_rhs_order() {
    for s in [
        "missing; let a=1; const a=2",
        "var a; {let a; var a;}",
        "{var x;}let x",
        "{let y;{var y;}}",
        "{var a;let a;}",
        "let x, x",
        "const a=2, b;",
        "let let=3",
        "'use strict';let eval=4",
        "'a';'use strict';(arguments)=1",
    ] {
        assert!(
            matches!(evaluate_script(s, 0, 0), Err(Error::Compile(_))),
            "{s}"
        );
    }
    for (s, e) in [
        ("let x=x", ReferenceError),
        ("let x=1;{x;let x;}", ReferenceError),
        ("let a=b,b=1", ReferenceError),
        ("let a=(a=1)", ReferenceError),
        ("let x=1;{x=3;const x=4;}", ReferenceError),
        ("const x=2; x=missing", ReferenceError),
        ("const x=2; x=1n/0n", RangeError),
        ("const x=2; x=3", TypeError),
        ("x=1n/0n; let x", RangeError),
        ("'use strict'; missing=0", ReferenceError),
        ("missing;let NaN", SyntaxError),
        ("'use strict';undefined=1", TypeError),
    ] {
        let p = compile_script(s).unwrap();
        let mut t = Task::start(&p, 8192).unwrap();
        while t.resume(&mut 1) == Progress::Paused {
            t.collect().unwrap();
        }
        assert_eq!(t.collect().unwrap().live_entries, 0);
        let mut fuel = 5;
        assert_eq!(t.resume(&mut fuel), Progress::Thrown(e), "{s}");
        assert_eq!(fuel, 5);
    }
}

#[test]
fn isolated_dynamic_names_and_immutable_globals() {
    for name in ["undefined", "NaN", "Infinity"] {
        assert!(
            result(name)
                .unwrap()
                .same_value(initial_global(name).unwrap())
        );
    }
    for (s, v) in [
        ("var undefined=2;undefined", Undefined),
        ("Infinity=2;Infinity", Number(f64::INFINITY)),
        ("{let Infinity=3;Infinity}", Number(3.)),
        ("true?(x=42):0;x", Number(42.)),
        ("false?(x=1):0;true?42:x", Number(42.)),
        ("x=undefined; x", Undefined),
        ("('use strict'); x=1;x", Number(1.)),
        ("'use\\x20strict'; x=1;x", Number(1.)),
        ("; 'use strict'; x=1;x", Number(1.)),
        ("let = 42;let", Number(42.)),
        ("let Math=2;Math", Number(2.)),
    ] {
        assert_eq!(result(s), Ok(v), "{s}");
    }
    for s in ["x", "false?(x=1):0;x", "x=x", "'a';'use strict';x=1"] {
        assert_eq!(result(s), Err(Error::Thrown(ReferenceError)), "{s}");
    }
    assert_eq!(
        result("this"),
        Err(Error::Unsupported(ruvex_engine::Feature::ObjectTransfer))
    );
    assert_eq!(result("x.y()"), Err(Error::Thrown(ReferenceError)));
    assert_eq!(result("function f(){}"), Ok(Undefined));
    assert_eq!(result("function* f(){}"), Ok(Undefined));
    assert_eq!(result("typeof RegExp==='function'"), Ok(Boolean(true)));
    assert_eq!(result("typeof Date==='function'"), Ok(Boolean(true)));
    assert!(matches!(
        result("function* f(yield){}"),
        Err(Error::Compile(_))
    ));
}

#[test]
fn pauses_trace_aliases_and_completion_across_sibling_register_reuse() {
    for (s, expected) in [
        (
            "let a='A'+'B'; {let b=a; a='Y'+'Z'; b;} {let b='x'+'y';}",
            "AB",
        ),
        (
            "let x=1n<<72n; let y=x; x=x+1n; ''+y; var z=x*2n",
            "4722366482869645213696",
        ),
        ("true ? (a='A'+'B') : 0; let b=a; a='C'+'D'; b+a", "ABCD"),
    ] {
        let p = compile_script(s).unwrap();
        let units: Vec<_> = expected.encode_utf16().collect();
        for recycle in [true, false] {
            let mut task = Task::start(&p, 8192).unwrap();
            task.set_text_reuse(recycle);
            let mut done = false;
            for _ in 0..p.words().len() {
                task.collect().unwrap();
                assert_eq!(task.resume(&mut 0), Progress::Paused);
                match task.resume(&mut 1) {
                    Progress::Paused => continue,
                    Progress::Done(String(v)) => assert_eq!(v, units),
                    other => panic!("{s}: {other:?}"),
                }
                done = true;
                break;
            }
            assert!(done);
            assert_eq!(task.collect().unwrap().live_entries, 1);
            assert_eq!(task.resume(&mut 0), Progress::Done(String(&units)));
        }
    }
}

#[test]
fn flat_expression_length_does_not_consume_native_recursion() {
    let mut s = "let x=0;0".to_owned();
    for _ in 0..1200 {
        s.push_str("+(x=x+1)")
    }
    let p = compile_script(&s).unwrap();
    // x + 1 can reuse the right input as the destination.
    assert_eq!(p.slots(), 3);
    assert_eq!(result(&s), Ok(Number(720600.)));
    assert_eq!(
        result(&("1000".to_owned() + &"-1".repeat(800))),
        Ok(Number(200.))
    );
    assert!(compile_script(&("(".repeat(500) + "0" + &")".repeat(500))).is_err());
}

#[test]
fn binding_windows_fail_closed_at_the_narrow_limit() {
    let s = "{let t=2;t;}".repeat(500);
    assert_eq!(compile_script(&s).unwrap().slots(), 3);
    let mut s = std::string::String::new();
    for i in 0..255 {
        s.push_str(&format!("let x{i};x{i};"))
    }
    assert_eq!(compile_script(&s).unwrap().slots(), 256);
    // Two register operands fit at the boundary. Two computed operands
    // still require a second temporary, which would wrap the u8 index.
    assert_eq!(compile_script(&(s.clone() + "x1+x2")).unwrap().slots(), 256);
    for more in ["let other;other;", "x=3;", "(x1+1)+(x2+2)", "{let y;y;}"] {
        assert!(compile_script(&(s.clone() + more)).is_err());
    }
}

#[test]
fn unused_declarations_do_not_consume_slots_or_skip_initializers() {
    let mut s = std::string::String::new();
    for i in 0..1200 {
        s.push_str(&format!("var x{i};"))
    }
    assert_eq!(compile_script(&s).unwrap().slots(), 1);
    s.push_str("var x2=2; {let tmp=(x2=x2+40);} x2");
    assert_eq!(result(&s), Ok(Number(42.)));
    assert!(matches!(
        result(&(s + ";let x888;")),
        Err(Error::Compile(_))
    ));
    assert_eq!(result("let unused=1n/0n"), Err(Error::Thrown(RangeError)));
    assert_eq!(
        result("'use strict';var Infinity=0"),
        Err(Error::Thrown(TypeError))
    );
}

#[test]
fn sloppy_call_places_throw_after_call_before_rhs() {
    for expr in [
        "f()=rhs()",
        "(f())+=rhs()",
        "++f()",
        "f()--",
        "for(f() in {x:1});",
        "for(f() of [1]);",
    ] {
        let src = format!(
            "let n=0;function f(){{n++;return 1}}function rhs(){{n=1000}}try{{{expr}}}catch(e){{if(e instanceof ReferenceError)n+=41}}n"
        );
        assert_eq!(result(&src), Ok(Number(42.0)), "{expr}");
    }
    assert_eq!(
        result("function f(){throw 42}let n=0;try{f()=1}catch(e){n=e}n"),
        Ok(Number(42.0))
    );
    assert_eq!(
        result("let n=42;function f(){n=1}for(f() of []);n"),
        Ok(Number(42.0))
    );
}
