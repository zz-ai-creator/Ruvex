#[path = "support/stepped.rs"]
mod stepped;
use stepped::check;

#[test]
fn operands_preserve_the_left_result_during_right_callbacks() {
    for s in [
        "let i=0;let a={valueOf(){return ++i}};a+a+39",
        "let i=0;let a={get valueOf(){i++;return function(){return ++i}}};a+a+36",
        "let a={valueOf(){return '4'+''}};let b={valueOf(){return ''+'2'}};+(a+b)",
        "let a={valueOf(){return 20n*2n}};let b={valueOf(){return 2n}};a+b===42n&&42",
        "let i=0;let a={valueOf(){i++;return 40}};let b={valueOf(){return a+1}};a+b-i-37",
        "let i=0;let a={valueOf(){i=i*10+4;return 2}};let b={valueOf(){i=i*10+2;return 1}};a>b&&i",
        "let i=0;let a={valueOf(){i++;return i}};let b={valueOf(){return 1}};a<=b&&i+41",
        "let a={valueOf(){return 6}};a*a+a",
        "let a={valueOf(){return '4'}};a+2==='42'&&42",
        "function f(x){return x+1}let s=38;f({valueOf(){return ++s}},s+=2)",
        "function f(x){return x+1}let g=f;let s=38;g({valueOf(){return ++s}},s+=2)",
    ] {
        check(s)
    }
}

#[test]
fn lookup_fallback_and_abrupt_completions_are_observable() {
    for s in [
        "let a={valueOf(){return this},toString(){return '42'}};+a",
        "let a={get valueOf(){this.toString=()=>42;return 0}};+a",
        "let a={x:42,valueOf(){return this.x+arguments.length}};a*1",
        "let a={get valueOf(){return function(){return this.x+arguments.length}},x:42};+a",
        "let a={__proto__:{valueOf(){return this.x}},x:42};a|0",
        "let a={__proto__:null};try{+a}catch(e){e instanceof TypeError&&42}",
        "let i=42;try{({get valueOf(){throw 0}})+{valueOf(){i++}}}catch(e){i}",
        "let i=0;try{({valueOf(){return ++i}})+{valueOf(){throw 40}}}catch(e){i+e+1}",
        "let a={valueOf(){return 1n}};try{+a}catch(e){e instanceof TypeError&&42}",
        "let i=0;let a={valueOf(){i++;return 1n}};try{a+1}catch(e){e instanceof TypeError&&i+41}",
        "let i=42;let a={valueOf(){i--;return 1}};a===1||a==null||a!={ }&&a===a&&i",
        "let a={valueOf(){return 42}};a==42&&'42'==a&&42",
        "let a={};a+''==='[object Object]'&&42",
        "let a={valueOf(){return 41}};a++;a",
    ] {
        check(s)
    }
}

#[test]
fn numeric_and_converted_operands_agree_including_signed_zero() {
    use ruvex_engine::{Value, evaluate_script};
    fn run(src: &str) -> Value {
        evaluate_script(src, 2_000, 1 << 16).unwrap_or_else(|e| panic!("{src}: {e:?}"))
    }
    let inputs = ["0", "-0", "1", "-3.5", "1/0", "-1/0", "0/0"];
    for a in inputs {
        for b in inputs {
            for op in ["+", "-", "*", "/", "%", "<", ">", "<=", ">=", "==", "!="] {
                let direct = format!("let a={a},b={b};a{op}b");
                let converted = format!("let a={{valueOf(){{return {a}}}}},b={b};a{op}b");
                match (run(&direct), run(&converted)) {
                    (Value::Number(x), Value::Number(y)) if x.is_nan() && y.is_nan() => {}
                    (Value::Number(x), Value::Number(y)) => {
                        assert_eq!(x.to_bits(), y.to_bits(), "{direct}")
                    }
                    (Value::Boolean(x), Value::Boolean(y)) => assert_eq!(x, y, "{direct}"),
                    other => panic!("unexpected result types in {direct}: {other:?}"),
                }
            }
        }
    }
    assert_eq!(run("let x=0/0;x!==x&&0===-0"), Value::Boolean(true));
}

#[test]
fn numeric_loops_preserve_postfix_results_and_conversion_exits() {
    for src in [
        "function f(){let i=0,k=0;while(i<200)k+=i++;return k===19900&&42};f()",
        "function f(){let i=0,k=0;while(i<200){if(i%2===0)k+=i++;else i++}return k===9900&&42};f()",
        "function f(){let i=0,k=0,c=0;while(i<150){if(i===75)i={valueOf(){c++;return 75}};k+=i++}return c===1&&k===11175&&42};f()",
        "function f(){let i=0n,k=0n;while(i<100n)k+=i++;return k===4950n&&42};f()",
        "function f(){let a=[],n=0,i=0;while(i<100)a[n++]=-i++;return Object.is(a[0],-0)&&a[99]===-99&&42};f()",
        "function f(){let a=[],i=0;while(i<100)a[i]=+i++;return a[42]};f()",
        "function f(){let i=0,k=0;try{while(i<120){if(i===90)i=Symbol();k+=i++}}catch(e){return e instanceof TypeError&&typeof i==='symbol'&&k===4005&&42}};f()",
        "function f(){let i=120,k=0;while(i>0){if(i===90)i='90';k+=i--}return k===7260&&42};f()",
    ] {
        check(src);
    }
}
