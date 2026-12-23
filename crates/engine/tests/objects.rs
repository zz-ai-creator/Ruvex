use Value::{Boolean, Number, String as Text};
use ruvex_engine::{
    Error, Exception, Feature, Progress, Task, Value, compile_script, evaluate_script,
};
fn run(s: &str) -> Result<Value, Error> {
    evaluate_script(s, 100_000, 8192)
}

#[test]
fn recursive_power_and_updates() {
    for s in [
        "2 ** 3 ** 2 === 512",
        "2*3**2 === 18",
        "(-2)**3 === -8",
        "2 ** -2 === 0.25",
        "let a=2; a**=3**2; a===512",
        "let a={x:2n}; a.x**=70n; a.x>>60n === 1024n",
        "let i=0, a={0:3}; a[i++]**=2; i===1 && a[0]===9",
        "let a=2; ++a**2===9 && a++**2===9 && a===4",
        "2n**3n**2n === 512n",
        "1 / ((-0)**3) === -Infinity",
        "(-1n)**(1n<<200n)===1n",
        "NaN**0===1",
        "let a='3'; a**=2; a===9",
    ] {
        assert_eq!(run(s), Ok(Boolean(true)), "{s}");
    }
    for s in ["-2**2", "!2**2", "2**-2**2", "delete a.x ** 2"] {
        assert!(matches!(run(s), Err(Error::Compile(_))), "{s}");
    }
    assert_eq!(run("2n**(-1n)"), Err(Error::Thrown(Exception::RangeError)));
    assert_eq!(run("3**2n"), Err(Error::Thrown(Exception::TypeError)));
    assert!(matches!(run("2n**(1n<<100n)"), Err(Error::Storage(_))));
}
#[test]
fn member_evaluation_preserves_references_and_order() {
    for src in [
        "let a={}; let b=a; a[(a={}) && 'k']=42; b.k",
        "let a={0:40}; let i=0; a[i++] += 1; a[0]+i",
        "let a={x:1}; let b=a; a.x+=(a={x:41}).x; b.x",
        "let a={x:'21'}; a.x++ + --a.x",
        "let a={x:39}; let b={...a,x:40}; ++b.x; b.x+1",
        "let a={x:5}; let b={__proto__:a}; b.x=42; b.x",
        "let a={x:42}; let b={__proto__:a,x:5}; delete b.x; b.x",
        "let a={__proto__:null}; a.__proto__=42; a.__proto__",
        "let a={['__proto__']:42}; ({...a}).__proto__",
        "let a=0; false && (a=4); ({} || missing) && (42+a)",
        "let a=41; let b=41; a\n++b",
        "let x=42; let a={x}; ({...null,...undefined,...a}).x",
        "let a={[-0]:1,[0n]:42}; a['0']",
        "let a={x:42}; let b={__proto__:a}; ('x' in b && !('x' in {...b})) && b.x",
    ] {
        assert_eq!(run(src), Ok(Number(42.)), "{src}");
    }
    assert_eq!(run("let a={x:3n}; (a.x++)+(++a.x)===8n"), Ok(Boolean(true)));
    assert_eq!(run(r"let s={...'\u{1F642}'}; s[1]"), Ok(Text(vec![0xde42])));
}

#[test]
fn errors_and_unavailable_features_do_not_alias() {
    for src in [
        "({__proto__:1, __proto__:2})",
        r"({__proto__:1, '\u005f_proto__':2})",
        "'use strict'; let a={}; delete a",
    ] {
        assert!(matches!(run(src), Err(Error::Compile(_))), "{src}");
    }
    for src in [
        "const a=1; ++a",
        "'use strict'; 'a'[0]='b'",
        "let a={}; a.__proto__=a",
        "'use strict'; delete 'A'.length",
        "'x' in 1",
    ] {
        assert_eq!(run(src), Err(Error::Thrown(Exception::TypeError)), "{src}");
    }
    assert_eq!(
        run("({})"),
        Err(Error::Unsupported(Feature::ObjectTransfer))
    );
    assert_eq!(run("({}).constructor === Object"), Ok(Boolean(true)));
    assert_eq!(
        run("({}).toLocaleString() === '[object Object]'"),
        Ok(Boolean(true))
    );
    assert_eq!(
        run("({}).__defineGetter__('x', function(){})"),
        Ok(Value::Undefined)
    );
    assert_eq!(
        run("({}).__defineGetter__('x', undefined)"),
        Err(Error::Thrown(Exception::TypeError))
    );
    assert_eq!(run("~({})"), Ok(Number(-1.)));
    assert_eq!(
        run("let a={}; a.x=missing"),
        Err(Error::Thrown(Exception::ReferenceError))
    );
}

#[test]
fn spread_steps_survive_pauses_retracing_and_empty_resumes() {
    let p =
        compile_script("let a={x:20,y:21}; a.self=a; let b={...a,...'1'}; b.x+b.y+ +b[0]").unwrap();
    // Three own keys and one UTF-16 code unit, plus a completion step for each Spread.
    let cost = p.words().len() as u64 + 4;
    for split in 0..cost {
        let mut t = Task::start(&p, 8192).unwrap();
        let mut budget = split;
        assert_eq!(t.resume(&mut budget), Progress::Paused);
        assert_eq!(budget, 0);
        let pc = t.position();
        t.collect().unwrap();
        assert_eq!(t.resume(&mut 0), Progress::Paused);
        assert_eq!(t.position(), pc);
        for _ in split..cost - 1 {
            assert_eq!(t.resume(&mut 1), Progress::Paused);
            t.collect().unwrap();
        }
        assert_eq!(t.resume(&mut 1), Progress::Done(Number(42.)));
        assert_eq!(t.collect().unwrap().live_entries, 0);
    }
}
#[test]
fn only_references_from_dynamic_records_keep_temporaries_alive() {
    let src = format!(
        "let a={{key:'A'+'B',n:1n+2n}};a.self=a;{}a.self.key+a.n",
        "('C'+'D');".repeat(80)
    );
    let p = compile_script(&src).unwrap();
    for reuse in [true, false] {
        for interval in [None, core::num::NonZeroU32::new(1)] {
            let mut task = Task::with_limits(&p, 8192, 1024).unwrap();
            task.set_text_reuse(reuse);
            task.set_collection_interval(interval);
            assert_eq!(
                task.resume(&mut 10_000),
                Progress::Done(Text(&[65, 66, 51]))
            );
            assert!(task.heap_stats().collections > 1);
            assert_eq!(task.collect().unwrap().live_entries, 1);
        }
    }
}

#[path = "support/stepped.rs"]
mod stepped;

#[test]
fn property_reads_observe_each_descriptor_transition() {
    for source in [
        "let o={v:1};let s=o.v;Object.defineProperty(o,'v',{get(){return 41}});o.v+s",
        "let n=0;let o={get v(){n++;Object.defineProperty(this,'v',{value:41});return 0}};o.v+o.v+n",
        "let o={__proto__:{v:2},v:40};let s=o.v;delete o.v;s+o.v",
        "let o={v:1};let name='v';o[name]=42;o.v",
        "let o={'\\uD800':42};o['\\uD800']",
        "function f(x){x++;return arguments['0']}f(41)",
        "let a=[1];a.length=41;a.length+a[0]",
        "let o={x:39,m(){return this.x+3}};o.m()",
        "let o={x:'a'+'b'};let a=o.x;delete o.x;a==='ab'?42:0",
        "let f=Object.hasOwn;f===Object.hasOwn&&42",
    ] {
        stepped::check(source)
    }
}
