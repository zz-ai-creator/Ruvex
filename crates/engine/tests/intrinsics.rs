use ruvex_engine::{
    Error, Exception, Feature, Progress, Task, Value, compile_script, evaluate_script,
};

fn check(s: &str) {
    let p = compile_script(s).unwrap_or_else(|e| panic!("{s}: {e:?}"));
    assert_eq!(
        evaluate_script(s, 10_000, 65536),
        Ok(Value::Number(42.)),
        "{s}"
    );
    let mut task = Task::start(&p, 65536).unwrap();
    task.set_collection_interval(core::num::NonZeroU32::new(1));
    for _ in 0..2048 {
        let pc = task.position();
        assert_eq!(task.resume(&mut 0), Progress::Paused);
        assert_eq!(task.position(), pc);
        task.collect().unwrap();
        match task.resume(&mut 1) {
            Progress::Paused => {}
            Progress::Done(Value::Number(42.)) => return,
            r => panic!("{s}: {pc} {r:?}"),
        }
    }
    panic!("did not finish: {s}")
}

#[test]
fn deferred_members_keep_order_and_per_realm_descriptors() {
    for s in [
        "let d=Object.getOwnPropertyDescriptor(Object,'prototype');!d.writable&&!d.enumerable&&!d.configurable&&d.value===Object.prototype&&d.value.constructor===Object&&42",
        "let k=Object.getOwnPropertyNames(TypeError);k[0]==='length'&&k[1]==='name'&&k[2]==='prototype'&&TypeError.prototype.constructor===TypeError&&TypeError.length===1&&42",
        "let d=Object.getOwnPropertyDescriptor(Array.prototype,'join');d.writable&&!d.enumerable&&d.configurable&&d.value===Array.prototype.join&&d.value.name==='join'&&d.value.length===1&&42",
        "let f=String.fromCharCode;let n=Object.getOwnPropertyNames(f);n.length===2&&n[0]==='length'&&n[1]==='name'&&f(42)==='*'&&42",
        "let a=Object.getOwnPropertyNames(JSON).join();let f=JSON.rawJSON;let b=Object.getOwnPropertyNames(JSON).join();a===b&&JSON.isRawJSON(f(0))&&42",
        "delete JSON.stringify;JSON.stringify=42;let k=Object.getOwnPropertyNames(JSON);k[k.length-1]==='stringify'&&JSON.stringify",
        "Object.freeze(JSON);let f=JSON.stringify;JSON.stringify=0;JSON.stringify===f&&!delete JSON.stringify&&+f(42)",
        "let f=String.prototype.trimLeft;let g=String.prototype.trimStart;delete String.prototype.trimStart;f===g&&f.name==='trimStart'&&+f.call(' 42')",
        "let f=String.prototype.trimStart;f===String.prototype.trimLeft&&f.length===0&&42",
    ] {
        check(s);
    }
}

#[test]
fn raw_json_identity_and_reflection() {
    for s in [
        "let a=JSON.rawJSON('4.20e1');JSON.isRawJSON(a)&&JSON.stringify(a)==='4.20e1'&&+a.rawJSON",
        "let a=JSON.rawJSON(42);a.rawJSON='3';a.x=4;!('x' in a)&&+a.rawJSON",
        "let a=JSON.rawJSON(true);Object.getPrototypeOf(a)===null&&!JSON.isRawJSON({...a})&&42",
        "let i=0;let a=JSON.rawJSON({toString(){i++;return '41'}});i+(+a.rawJSON)",
        "try{JSON.rawJSON(' 42')}catch(e){e instanceof SyntaxError&&42}",
        "let a=JSON.rawJSON(null);Object.getOwnPropertyNames(a)[0]==='rawJSON'&&Object.getOwnPropertySymbols(a).length+42",
        "Object.is(-0,-0)&&!Object.is(-0,0)&&Object.is(NaN,NaN)&&42",
        "Object.getOwnPropertyNames('abc')[3]==='length'&&Object.getOwnPropertyNames([])[0]==='length'&&42",
        "Object.getPrototypeOf('')===String.prototype&&Object.getPrototypeOf(()=>0)===Function.prototype&&42",
    ] {
        check(s);
    }
}
#[test]
fn callable_prototypes_errors_and_parameter_environments() {
    for s in [
        "function f(){}try{f.caller=3}catch(e){e instanceof TypeError&&42}",
        "let f=()=>0;try{f.arguments}catch(e){Error.isError(e)&&42}",
        "let f=()=>1;Object.defineProperty(f,'caller',{value:42});f.caller",
        "function f(){}f.constructor===Function&&f instanceof Function&&42",
        "Function.prototype()===undefined&&typeof Function.prototype==='function'&&42",
        "let f=Object.keys;try{f.caller}catch(e){e instanceof TypeError&&42}",
        "let f=()=>0;Object.hasOwn(Function.prototype,'arguments')&&!Object.hasOwn(f,'arguments')&&42",
        "Error.isError(Error())&&Error.isError(new TypeError())&&!Error.isError(Error.prototype)&&42",
        "!Error.isError({__proto__:Error.prototype})&&!Error.isError(null)&&!Error.isError()&&42",
        "let v;function f(x=v=arguments){let arguments=1;return arguments}f()+v.length+41",
        "let v;function f(x=v=arguments){function arguments(){return 40}return arguments()}f(undefined,0)+v.length",
        "function f(x=arguments,y=x[1]){let arguments;return x.length+x[1]}f(undefined,40)",
    ] {
        check(s);
    }
}

#[test]
fn string_conversion_and_json_primitive_results() {
    for s in [
        "String()===''&&String(undefined)==='undefined'&&42",
        "String(-0)==='0'&&String(-42n)==='-42'&&String(null)==='null'&&42",
        "String(Infinity)==='Infinity'&&String(NaN)==='NaN'&&42",
        "let n=0;let x={get toString(){n++;return function(){n++;return '40'}}};+String(x)+n",
        "try{String({toString(){throw 42}})}catch(e){e}",
        "let s=String;String=0;s(false)==='false'&&42",
        "let j=JSON.stringify;JSON=0;j('a')==='\"a\"'&&42",
        r#"JSON.stringify('\ud800\ud83d\ude42\udc00')==='"\\ud800\ud83d\ude42\\udc00"'&&42"#,
        r#"JSON.stringify('\n\t"\\')==='"\\n\\t\\"\\\\"'&&42"#,
        "JSON.stringify(-0)==='0'&&JSON.stringify(NaN)==='null'&&42",
        "JSON.stringify(undefined)===undefined&&JSON.stringify(false)==='false'&&42",
        "try{JSON.stringify(1n)}catch(e){e instanceof TypeError&&42}",
    ] {
        check(s)
    }
    for s in [
        "JSON.stringify({})==='{}'&&42",
        "JSON.stringify(42,()=>0)==='0'&&42",
        "JSON.stringify(1,null,{})==='1'&&42",
    ] {
        check(s)
    }
}

#[test]
fn text_methods_use_utf16_code_units_and_correct_endpoint_rules() {
    for s in [
        r#"String.fromCharCode(-1,65536,65578.9)==='\uffff\0*'&&42"#,
        r#"String.fromCodePoint(128578).length===2&&'\ud83d\ude42'.codePointAt()===128578&&42"#,
        r#"let s=String.fromCodePoint(0xd800);s.charCodeAt(0)===0xd800&&s.codePointAt(0)===0xd800&&42"#,
        "''.charAt(1)===''&&''.at(0)===undefined&&'x'.codePointAt(-1)===undefined&&42",
        "let n='abc'.charCodeAt(-1);n!==n&&'abc'.charAt(1)==='b'&&42",
        "String.prototype.valueOf()===''&&'x'.toString()==='x'&&42",
        "'abc'.at(-1)==='c'&&'abc'.at(-4)===undefined&&42",
        "'abc'.slice(-2)==='bc'&&'abc'.slice(2,0)===''&&42",
        "'abc'.substring(2,0)==='ab'&&'abc'.substring(-9)==='abc'&&42",
        "try{String.fromCodePoint(0x110000)}catch(e){e instanceof RangeError&&42}",
        "try{String.fromCodePoint(0.2)}catch(e){e instanceof RangeError&&42}",
        "try{String.fromCharCode(1n)}catch(e){e instanceof TypeError&&42}",
        "String.prototype.at=()=>42;'abc'.at(0)",
        "String.prototype[2]=42;'a'[2]",
        "String.prototype[0]=42;'a'[0]==='a'&&42",
    ] {
        check(s)
    }
}

#[test]
fn ordinary_lookup_and_shadowing() {
    for s in [
        "let a=[];let f=Array.isArray;Array=null;f(a)&&42",
        "let a=[];Array.prototype[0]=42;a[0]",
        "let f=Object.keys;Object.keys=null;f({x:1,y:2}).length+40",
        "let x={};let f=()=>Object;Object=x;f()===x&&42",
        "function f(Array){return Array.isArray}f({isArray:42})",
        "Object.prototype.__proto__===null&&42",
        "let a=new Array(...[41,1]);a[0]+a[1]",
        "let a=Array(42);!(0 in a)&&a.length",
        "let x={};new Object(x)===x&&42",
        "let a={};let b=[];Object.prototype.x=42;a.x===b.x&&a.x",
        "let a=[];a.constructor===Array&&a.__proto__===Array.prototype&&42",
        "let a=[,];let n=Object.keys(a).length;Object.hasOwn(a,'length')&&!Object.hasOwn(a,0)&&n+42",
        "typeof missing==='undefined'&&typeof Array==='function'&&typeof null==='object'&&42",
        "typeof 1n==='bigint'&&typeof (()=>1)==='function'&&42",
        "let f=Array.isArray;delete Array.isArray;typeof Array.isArray==='undefined'&&f([])&&42",
        "let o={x:42};let a=Object.keys(o);o[a.pop()]",
    ] {
        check(s)
    }
    // A second invocation cannot see edits to the previous realm.
    check("Array.isArray([])&&Object.keys({}).length+42");
    assert_eq!(
        evaluate_script("typeof x; let x", 1000, 8192),
        Err(Error::Thrown(Exception::ReferenceError))
    );
}

#[test]
fn key_conversion_and_mutation_suspend_without_repeating_callbacks() {
    for s in [
        "let i=0;let a={};let d={get enumerable(){i++;return true},get value(){i++;return '4'+'0'}}; Object.defineProperty(a,'x',d); +a.x+i",
        "let a={};let i=0;let d={get value(){i++;return 41}};Object.defineProperty(a,'x',{__proto__:d});a.x+i",
        "let a={};let i=0;let d={get get(){i++;return function(){return 41}}};Object.defineProperty(a,'x',d);a.x+i",
        "let d={get value(){delete this.writable;return 42}, writable:true};let a={};Object.defineProperty(a,'x',d);a.x=1;a.x",
        "let i=0;let k={get toString(){i++;return function(){i++;return 'x'}}};Object.hasOwn({x:1},k)&&40+i",
        "let n=0;let k={toString(){n++;return this},valueOf(){n++;return 'x'}};let a={};Object.defineProperty(a,k,{value:40});a.x+n",
        "let i=0;let a={get length(){i++;return 1},set length(v){i+=v},get 0(){i++;return '4'+'0'},pop:[].pop};+a.pop()+i",
        "let i=0;let a={set 0(v){i+=v},set length(v){i+=v},push:[].push};a.push(41);i",
        "let a=[1,2];let n=0;Object.defineProperty(a,'1',{get(){n++;return Object.keys({x:1}).length+40}});a.pop()+n",
        "let i=0;let a=Object.freeze({set x(v){i+=v}});a.x=42;i",
        "function f(x){Object.freeze(arguments);x=0;return arguments[0]}f(42)",
        "let a=[1,2,3];Object.defineProperty(a,'length',{value:0,writable:false});a[0]=9;a.length+42",
        "let a={};Object.defineProperty(a,'x',{value:'4'+'2'});Object.defineProperty(a,'x',{value:'42'});+a.x",
        "let a=[1];a.push(...[2,3]);a.pop()*14",
    ] {
        check(s)
    }
}

#[test]
fn errors_precede_wrong_results() {
    for s in [
        "let a={};Object.defineProperty(a,'x',{value:-0});Object.defineProperty(a,'x',{value:0})",
        "let a=Object.freeze([]);a.push()",
        "let a=Object.freeze([1]);a.pop()",
        "let a={};Object.defineProperty(a,'x',{get(){return 1}});Object.defineProperty(a,'x',{value:1})",
        "Object.hasOwn(null,{toString(){return missing}})",
        "Object.defineProperty({},'x',{get:1,get set(){return missing}})",
        "new Object.keys({})",
    ] {
        assert_eq!(
            evaluate_script(s, 5000, 65536),
            Err(Error::Thrown(Exception::TypeError)),
            "{s}"
        )
    }
    assert_eq!(
        evaluate_script("Array(-1)", 5000, 65536),
        Err(Error::Thrown(Exception::RangeError))
    );
    assert_eq!(
        evaluate_script("Object.entries({}).length", 5000, 65536),
        Ok(Value::Number(0.))
    );
    let p = compile_script("Array.isArray([])").unwrap();
    let mut vm = ruvex_vm::Task::start(&p, 65536).unwrap();
    assert_eq!(
        vm.resume(&mut 100),
        Progress::Unsupported(Feature::ObjectPrototype)
    );
    let mut tiny = Task::with_limits(&p, 65536, 256).unwrap();
    assert!(matches!(
        tiny.resume(&mut 100),
        Progress::Failed(ruvex_heap::StorageError::Limit)
    ));
    assert_eq!(tiny.collect().unwrap().live_entries, 0);
}

#[test]
fn object_integrity_and_argument_aliases() {
    for src in [
        "Object.isFrozen(undefined)&&Object.isSealed(null)&&!Object.isExtensible(1)&&Object.preventExtensions(42)",
        "Object.seal(21)+Object.freeze(21)",
        "let a=Object.preventExtensions({});Object.isFrozen(a)&&Object.isSealed(a)&&42",
        "let a=Object.preventExtensions({x:1});a.y=1;a.x=41;!Object.hasOwn(a,'y')&&delete a.x&&42",
        "let a=Object.seal({x:1});a.x=42;Object.isSealed(a)&&!Object.isFrozen(a)&&!delete a.x&&a.x",
        "let a=Object.seal({get x(){throw 0}});Object.isFrozen(a)&&42",
        "let a=Object.seal([]);Object.isSealed(a)&&!Object.isFrozen(a)&&Object.isFrozen(Object.freeze(a))&&42",
        "let a=Object.seal([1]);a[0]=42;try{a.push(0)}catch(e){e instanceof TypeError&&a[0]}",
        "function f(x){Object.seal(arguments);x=42;return Object.isSealed(arguments)&&arguments[0]}f(1)",
        "function f(x){Object.seal(arguments);arguments[0]=42;Object.freeze(arguments);x=1;return Object.isFrozen(arguments)&&arguments[0]}f(0)",
        "let a=Object.seal(Array.prototype);Object.isSealed(a)&&!Object.isFrozen(a)&&a.push.name==='push'&&42",
        "let a=Object.preventExtensions({});try{Object.defineProperty(a,'x',{value:0})}catch(e){e instanceof TypeError&&42}",
    ] {
        check(src)
    }
}

// ECMA-262 edition 17, clauses 19–28. Each row names an owner expression
// and own properties. A suffix /n gives the callable length, @ denotes
// a well-known symbol, and get= or set= selects one accessor. A colon
// denotes the length of a global constructor or factory function.
#[test]
fn standard_own_properties_and_callable_metadata() {
    for row in include_str!("support/es2026-properties.txt").lines() {
        let (owner, fields) = row.split_once(" | ").unwrap();
        for field in fields.split_ascii_whitespace() {
            if let Some((key, length)) = field.split_once(':') {
                let parent = match key {
                    "AggregateError" | "EvalError" | "RangeError" | "ReferenceError"
                    | "SyntaxError" | "TypeError" | "URIError" => "Error",
                    k if k.ends_with("Array") && k != "Array" => {
                        "Object.getPrototypeOf(Uint8Array)"
                    }
                    _ => "Function.prototype",
                };
                let js = format!(
                    r#"
                    let k='{key}',d=Object.getOwnPropertyDescriptor(globalThis,k),f=d.value;
                    if(d.enumerable||!d.configurable||!d.writable||f.name!==k||f.length!=={length})throw 1;
                    if(Object.getPrototypeOf(f)!=={parent})throw 2;
                    let p=Object.getOwnPropertyDescriptor(f,'prototype');
                    if(k==='Proxy'?p!==undefined:(!p||p.enumerable||p.writable||p.configurable||p.value.constructor!==f))throw 3;
                    42
                "#
                );
                assert_eq!(
                    evaluate_script(&js, 20_000, 1 << 19),
                    Ok(Value::Number(42.)),
                    "{field}"
                );
                continue;
            }
            let (key, arity) = field
                .split_once('/')
                .map_or((field, None), |(k, n)| (k, Some(n)));
            let (kind, key) = key.split_once('=').unwrap_or(("value", key));
            let (property, name) = match key.strip_prefix('@') {
                Some(sym) => (format!("Symbol.{sym}"), format!("[Symbol.{sym}]")),
                None => (format!("'{key}'"), key.to_owned()),
            };
            let mut js = format!(
                "let o={owner},k={property},d=Object.getOwnPropertyDescriptor(o,k);if(!d||d.enumerable)throw 1;"
            );
            if let Some(n) = arity {
                let name = match (owner, key, kind) {
                    ("Map.prototype", "@iterator", _) => "entries".to_owned(),
                    ("Set.prototype", "keys" | "@iterator", _)
                    | (
                        "Array.prototype" | "Object.getPrototypeOf(Uint8Array).prototype",
                        "@iterator",
                        _,
                    ) => "values".to_owned(),
                    (_, _, "value") => name,
                    _ => format!("{kind} {name}"),
                };
                js.push_str(&format!("let f=d.{kind};if(typeof f!=='function'||f.name!=='{name}'||f.length!=={n})throw 2;"));
                js.push_str("for(let p of ['name','length']){let a=Object.getOwnPropertyDescriptor(f,p);if(!a||a.writable||a.enumerable||!a.configurable)throw 3;}");
                js.push_str("if(Object.getPrototypeOf(f)!==Function.prototype||Object.hasOwn(f,'prototype'))throw 4;");
                js.push_str("let rejected=false;try{Reflect.construct(Object,[],f)}catch(e){rejected=e instanceof TypeError}if(!rejected)throw 5;");
            }
            if kind == "value" && arity.is_some() {
                let frozen = format!(
                    "let o={owner},k={property};Object.freeze(o);let f=o[k],d=Object.getOwnPropertyDescriptor(o,k);typeof f==='function'&&f===d.value&&!d.configurable&&!d.writable&&42"
                );
                assert_eq!(
                    evaluate_script(&frozen, 20_000, 1 << 19),
                    Ok(Value::Number(42.)),
                    "freeze {owner} {field}"
                );
            }
            js.push_str("42");
            assert_eq!(
                evaluate_script(&js, 20_000, 1 << 19),
                Ok(Value::Number(42.)),
                "{owner} {field}"
            );
        }
    }
}

#[test]
fn builtin_aliases_retain_identity_after_replacement() {
    for (a, b) in [
        ("Number.parseFloat", "globalThis.parseFloat"),
        ("Number.parseInt", "globalThis.parseInt"),
        (
            "Object.getPrototypeOf(Uint8Array).prototype.toString",
            "Array.prototype.toString",
        ),
        ("Map.prototype.entries", "Map.prototype[Symbol.iterator]"),
        ("Set.prototype.keys", "Set.prototype.values"),
        ("Set.prototype[Symbol.iterator]", "Set.prototype.values"),
        ("Array.prototype[Symbol.iterator]", "Array.prototype.values"),
        (
            "Object.getPrototypeOf(Uint8Array).prototype[Symbol.iterator]",
            "Object.getPrototypeOf(Uint8Array).prototype.values",
        ),
    ] {
        for (first, second) in [(a, b), (b, a)] {
            check(&format!(
                "let old={first};{first}=null;old==={second}&&{first}===null&&42"
            ));
        }
    }
}
