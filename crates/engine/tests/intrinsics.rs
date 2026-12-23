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

#[test]
fn stringify_observes_replacement_reentry_and_exotic_receivers() {
    for source in [
        r#"let o={get a(){Object.defineProperty(this,'b',{get(){return 42}});return 1},b:0};
           JSON.stringify(o)==='{"a":1,"b":42}'&&42"#,
        r#"let o={a:1,b:2};let s=JSON.stringify(o,function(k,v){
            if(k==='a'){this.b=40;return 2}return v});
            s==='{"a":2,"b":40}'&&42"#,
        r#"let o={a:{toJSON(k){return k==='a'?42:0}}};
           JSON.stringify(o)==='{"a":42}'&&42"#,
        r#"let a=[1,,3];let p=Object.create(Array.prototype);p[1]=42;
           Object.setPrototypeOf(a,p);JSON.stringify(a)==='[1,42,3]'&&42"#,
        r#"let p=new Proxy({x:1},{get(t,k){return k==='x'?42:t[k]}});
           JSON.stringify(p)==='{"x":42}'&&42"#,
        r#"function f(x){x=42;return JSON.stringify(arguments)}
           f(1)==='{"0":42}'&&42"#,
    ] {
        check(source);
    }
}

#[test]
fn compact_json_prefixes_preserve_escaping_and_key_boundaries() {
    for source in [
        r#"let s='{"":1,"12345678901234567890123456789012x":2}';
           JSON.stringify(JSON.parse(s))===s&&42"#,
        r#"let s='{"x":0,"abcdefghijklmnopqrstuvwx12345678":1,"é":2}';
           JSON.stringify(JSON.parse(s))===s&&42"#,
        r#"let s='{"a\\"b":1,"c\\\\d":2,"\\n":3,"\\ud800":4}';
           JSON.stringify(JSON.parse(s))===s&&42"#,
        r#"let s='{\n  "a": [\n    1,\n    2\n  ],\n  "b": {}\n}';
           JSON.stringify(JSON.parse(s),null,2)===s&&42"#,
        r#"JSON.stringify([{},[],undefined,{"":null}])==='[{},[],null,{"":null}]'&&42"#,
    ] {
        check(source);
    }
}

#[test]
fn json_record_snapshots_keys_before_getters() {
    for source in [
        r#"let o={get a(){delete this.b;this.c=3;return 1},b:2};
           JSON.stringify(o)==='{"a":1}'&&o.c===3&&42"#,
        r#"let o={get a(){Object.defineProperty(this,'b',{enumerable:false});return 1},b:2};
           JSON.stringify(o)==='{"a":1,"b":2}'&&42"#,
        r#"let o={z:0,10:1,2:2,x:3,[Symbol()]:4};
           Object.defineProperty(o,'hidden',{value:5});
           JSON.stringify(o)==='{"2":2,"10":1,"z":0,"x":3}'&&42"#,
        r#"let o=Object.create({hidden:4});o.a=1;
           JSON.stringify(o,['hidden','a'])==='{"hidden":4,"a":1}'&&42"#,
    ] {
        check(source);
    }
}

#[test]
fn json_siblings_reuse_frames_without_sharing_state() {
    for source in [
        r#"let child={x:42};let o=[child,{},[child],child];
           JSON.stringify(o)==='[{"x":42},{},[{"x":42}],{"x":42}]'&&42"#,
        r#"let a={};let b=[{},a];a.loop=b;try{JSON.stringify(b)}catch(e){e instanceof TypeError&&42}"#,
        r#"let o=[{get x(){return JSON.stringify([1,2])}},{x:42}];
           JSON.stringify(o,['x'])==='[{"x":"[1,2]"},{"x":42}]'&&42"#,
    ] {
        check(source);
    }
}

#[test]
fn streamed_json_members_preserve_the_remaining_key_snapshot() {
    for source in [
        r#"let o={a:1,b:2,get c(){delete this.a;delete this.d;this.f=6;return 3},d:4,e:5};
           JSON.stringify(o)==='{"a":1,"b":2,"c":3,"e":5}'&&42"#,
        r#"let o={a:1,b:{toJSON(k){delete o.a;o.c=4;o.d=7;return k}},c:3};
           JSON.stringify(o)==='{"a":1,"b":"b","c":4}'&&42"#,
        r#"let o={x:undefined,y:Symbol(),z:NaN,'a"b':2,v:3};
           JSON.stringify(o)==='{"z":null,"a\\"b":2,"v":3}'&&42"#,
        r#"let o={x:undefined,y:Symbol(),get z(){return 42}};
           JSON.stringify(o)==='{"z":42}'&&42"#,
        r#"let o={a:1,b:2,c:3};let s=JSON.stringify(o,function(k,v){
           if(k==='a'){delete this.b;this.d=4}return v});
           s==='{"a":1,"c":3}'&&42"#,
        r#"let o={a:1,b:2};o.c=o;try{JSON.stringify(o)}catch(e){e instanceof TypeError&&42}"#,
    ] {
        check(source);
    }
}

#[test]
fn stringify_array_indices_are_observable_only_on_the_general_path() {
    for source in [
        r#"let a=[1,undefined,Symbol(),false,NaN,-0,null,'x'];
           JSON.stringify(a)==='[1,null,null,false,null,0,null,"x"]'&&42"#,
        r#"let a=[1,2,{toJSON(k){return k}},4];
           JSON.stringify(a)==='[1,2,"2",4]'&&42"#,
        r#"let a=[1,2,3];let s=JSON.stringify(a,(k,v)=>k===''?v:k);
           s==='["0","1","2"]'&&42"#,
        r#"let a=[1,2,3];Object.defineProperty(a,1,{get(){a.length=2;return 42}});
           JSON.stringify(a)==='[1,42,null]'&&42"#,
        r#"let p=new Proxy([1,2],{get(t,k){return k==='1'?42:t[k]}});
           JSON.stringify(p)==='[1,42]'&&42"#,
    ] {
        check(source);
    }
}

#[test]
fn compact_scalar_array_runs_preserve_text_and_fuel_at_slice_boundaries() {
    let source = r#"let a=[-0,0.25,-1.5,1e-7,1e21,5e-324,1.7976931348623157e308,
        NaN,Infinity,-Infinity,undefined,null,true,false,Symbol(),15,16,17,'end',19];
        let expected='[0,0.25,-1.5,1e-7,1e+21,5e-324,1.7976931348623157e+308,null,null,null,null,null,true,false,null,15,16,17,"end",19]';
        JSON.stringify(a)===expected&&42"#;
    check_json_slices(source);
    check(
        r#"let a=[1,2,3,4];Object.defineProperty(a,2,{get(){a[3]=9;return 8}});
           JSON.stringify(a)==='[1,2,8,9]'&&42"#,
    );
    check(
        r#"let a=[1,2,{toJSON(k){a[3]=42;return k}},0];
           JSON.stringify(a)==='[1,2,"2",42]'&&42"#,
    );
}

#[test]
fn compact_strings_publish_only_complete_escaped_values() {
    for source in [
        r#"let a='x'.repeat(30),b=a+'y',s=JSON.stringify([0,a,b,'',1]);
           s==='[0,"'+a+'","'+b+'","",1]'&&42"#,
        r#"let a='\n'.repeat(15),b=a+'y',t='\\n'.repeat(15);
           JSON.stringify(['ok',a,b,42])==='["ok","'+t+'","'+t+'y",42]'&&42"#,
        r#"let a='\ud800'.repeat(5),b=a+'x',t='\\ud800'.repeat(5);
           JSON.stringify({a,b,c:true})==='{"a":"'+t+'","b":"'+t+'x","c":true}'&&42"#,
        r#"let a='\ud83d\ude42'.repeat(15);
           JSON.stringify([a,'\udfff',a])==='["'+a+'","\\udfff","'+a+'"]'&&42"#,
        r#"let a=['a','b',{toJSON(k){a[3]=k;return undefined}},'c'];
           JSON.stringify(a)==='["a","b",null,"2"]'&&42"#,
    ] {
        check(source);
    }
}

fn check_json_slices(source: &str) {
    check(source);
    let program = compile_script(source).unwrap();
    let mut baseline = None;
    for slice in [10000, 1, 2, 7, 8, 9, 15, 16, 17, 31, 32] {
        let mut task = Task::start(&program, 65536).unwrap();
        let mut spent = 0;
        loop {
            let mut fuel = slice;
            let result = task.resume(&mut fuel);
            spent += slice - fuel;
            assert!(spent < 10000);
            if result == Progress::Paused {
                assert_eq!(fuel, 0);
                continue;
            }
            assert_eq!(result, Progress::Done(Value::Number(42.)));
            break;
        }
        assert_eq!(*baseline.get_or_insert(spent), spent, "slice {slice}");
    }
}

#[test]
fn nested_arrays_preserve_fuel_holes_and_observable_reads() {
    for source in [
        r#"let a=[[],[undefined,Symbol(),null,NaN,false,"x"],[1,2]];
        JSON.stringify(a)==='[[],[null,null,null,null,false,"x"],[1,2]]'&&42"#,
        r#"let calls=0,a=[1,,3];Object.setPrototypeOf(a,{get 1(){calls++;return 42}});
        JSON.stringify([a])==='[[1,42,3]]'&&calls===1&&42"#,
        r#"let calls=0,a=[0,1];Object.defineProperty(a,0,{get(){calls++;a[1]=42;return 2}});
        JSON.stringify([a])==='[[2,42]]'&&calls===1&&42"#,
        r#"let a=[1,2];a.toJSON=k=>[k,true];
        JSON.stringify([[],a])==='[[],["1",true]]'&&42"#,
        r#"let a=[0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15], b=[...a,16];
        JSON.stringify([a,b])==='[[0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15],[0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16]]'&&42"#,
        r#"let s="x".repeat(700);JSON.stringify([[1,s]])==='[[1,"'+s+'"]]'&&42"#,
    ] {
        check_json_slices(source);
    }
}

#[test]
fn array_leaf_records_preserve_budget_hooks_and_atomic_fallback() {
    for source in [
        r#"let a=[{}, {x:undefined,y:Symbol()}, {n:42,s:'hi',b:true,z:null}];
        JSON.stringify(a)==='[{},{},{"n":42,"s":"hi","b":true,"z":null}]'&&42"#,
        r#"let calls=0,o={a:1,get x(){calls++;delete this.y;return 42},y:3};
        let a=[{toJSON(k){calls++;return {key:k}}},o,{z:[1]}];
        JSON.stringify(a)==='[{"key":"0"},{"a":1,"x":42},{"z":[1]}]'&&calls===2&&42"#,
        r#"let a=[{a:1,b:2,c:3,d:4,e:5,f:6,g:7,h:8},{x:1,y:2,z:3,w:4,v:5,t:6,u:7,s:8,r:9}];
        JSON.stringify(a)==='[{"a":1,"b":2,"c":3,"d":4,"e":5,"f":6,"g":7,"h":8},{"x":1,"y":2,"z":3,"w":4,"v":5,"t":6,"u":7,"s":8,"r":9}]'&&42"#,
        r#"let s='a'.repeat(260),a=[{x:1,y:s}];
        JSON.stringify(a)==='[{"x":1,"y":"'+s+'"}]'&&42"#,
    ] {
        check_json_slices(source);
    }
}

#[test]
fn record_batches_preserve_budget_across_omissions_and_callbacks() {
    check_json_slices(
        r#"let a={a:undefined,b:Symbol(),c:undefined,d:undefined,e:undefined,
        f:undefined,g:undefined,h:undefined,i:42};
        JSON.stringify(a)==='{"i":42}'&&42"#,
    );
    check_json_slices(
        r#"let o={a:1,b:'x',c:true,d:null,e:5,f:'\n',g:false,h:8,
        i:'1234567890123456789012345678901',get j(){delete this.k;return 42},k:0};
        JSON.stringify(o)==='{"a":1,"b":"x","c":true,"d":null,"e":5,"f":"\\n","g":false,"h":8,"i":"1234567890123456789012345678901","j":42}'&&42"#,
    );
}

#[test]
fn json_integer_boundaries_preserve_source_and_negative_zero() {
    check_json_slices(
        r#"let seen='';
        let a=JSON.parse('[-0,0,999999999999999,-999999999999999,9007199254740993,1e2,-0.25]',
            (k,v,c)=>{if(k!=='')seen+=c.source+';';return v});
        Object.is(a[0],-0)&&Object.is(a[1],0)&&a[2]===999999999999999&&a[3]===-a[2]
            &&a[4]===9007199254740992&&a[5]===100&&a[6]===-0.25
            &&seen==='-0;0;999999999999999;-999999999999999;9007199254740993;1e2;-0.25;'&&42"#,
    );
    check_json_slices(
        r#"let errors=0;
        for(let s of ['00','-01','+1','1x','1.','1e','2e+','-','0x10','1 2','999999999999999x']){
            try { JSON.parse(s) } catch(e) { if(e instanceof SyntaxError) errors++ }
        }
        errors===11&&42"#,
    );
}

#[test]
fn parsed_names_preserve_duplicates_indices_and_source_records() {
    for source in [
        r#"let o=JSON.parse('{"a":0,"\\u0061":2,"a":42,"":5,"01":7,"1":3}');
            Object.keys(o).join(',')==='1,a,,01'&&o['01']===7&&o.a"#,
        r#"let o=JSON.parse('{"__proto__":{"x":42},"constructor":0}');
            Object.getPrototypeOf(o)===Object.prototype&&o.__proto__.x"#,
        r#"let s='{"abcdefghijklmnopqrstuvwx12345678":1,"abcdefghijklmnopqrstuvwx123456789":2,"a\\"b":39}';
            let o=JSON.parse(s);Object.values(o).reduce((a,b)=>a+b,0)"#,
        r#"let raw='';let o=JSON.parse('{"a":1,"\\u0061":4.20e1}',(k,v,c)=>{
            if(k==='a')raw=c.source;return v});raw==='4.20e1'&&o.a"#,
        r#"let o=JSON.parse('[{},[1,2],-0,4.2e1,1e-100,5e-324]');
            o.length===6&&Object.is(o[2],-0)&&o[5]===Number.MIN_VALUE&&o[3]"#,
        r#"try{JSON.parse('{"a\\q":1}')}catch(e){e instanceof SyntaxError&&42}"#,
        r#"try{JSON.parse('{"a\nb":1}')}catch(e){e instanceof SyntaxError&&42}"#,
    ] {
        check(source);
    }
}

#[test]
fn parse_frames_survive_sibling_reuse_and_collection() {
    check_json_slices(
        r#"let s='[{"a":[1,{"b":42}]},{},{"a":[]},[[{}]],{"c":false}]';
        let a=JSON.parse(s);JSON.stringify(a)===s&&a[0].a[1].b"#,
    );
    check_json_slices(
        r#"let s='{"a":{"b":0},"a":[{},{"b":42}],"c":[],"d":{}}';
        JSON.parse(s).a[1].b"#,
    );
    for source in [
        r#"JSON.parse({toString(){return '{"x":42}'}}).x"#,
        r#"JSON.parse('42',{})"#,
        r#"JSON.parse('1.'+'0'.repeat(75))===1&&42"#,
        r#"try{JSON.parse('[1,{}] false')}catch(e){e instanceof SyntaxError&&42}"#,
        r#"try{JSON.parse('[{"a":42},]')}catch(e){e instanceof SyntaxError&&42}"#,
    ] {
        check(source);
    }
}

#[test]
fn dynamic_assignment_respects_descriptors_and_prototypes() {
    check(
        "let n=0,k='prop'+1;Object.defineProperty(Object.prototype,k,{set(v){n=v}});let o={};o[k]=42;Object.hasOwn(o,k)?0:n",
    );
    check(
        "let k='prop'+2;Object.defineProperty(Object.prototype,k,{value:42});let o={};o[k]=1;o[k]",
    );
    check(
        "let k='prop'+3,o={};Object.defineProperty(o,k,{value:42,configurable:true});o[k]=1;o[k]",
    );
    check("let k='prop'+4,o=Object.preventExtensions({});o[k]=1;Object.hasOwn(o,k)?0:42");
    check("let o=Object.create(null),k='field'+1;o[k]=40;o['field'+2]=2;o[k]+o.field2");
    check("let o={},k='__pro'+'to__';o[k]=1;Object.hasOwn(o,k)?0:42");
    check("let o={},k='key'+1;o[k]=40;o[1+'0']=2;Object.keys(o)[0]==='10'?o.key1+o[10]:0");
}

#[test]
fn wide_record_survives_gc_and_key_reordering() {
    check(
        "let o={};for(let i=0;i<55;i++)o['item'+i]={n:i};let x=o.item42;o['7']=1;delete o.item1;let k=Object.keys(o);k[0]==='7'&&k[2]==='item2'&&o.item42===x?x.n:0",
    );
}

#[test]
fn repeated_literals_keep_independent_values_and_last_definition() {
    check("let a=[];for(let i=0;i<3;i++){a[i]={x:i,b:i,c:i,d:i,e:i}}a[0].x=40;a[0].x+a[2].x");
    check("let i=1,j=42;let o={a:i,b:i,c:i,d:i,a:j};o.a");
    check("let i=42;let o={a:i,b:i,c:i,d:i,0:i};Object.keys(o)[0]==='0'?o[0]:0");
}

#[test]
fn shared_literal_keys_are_independent_after_structural_edits() {
    check(
        "let a=[];for(let i=0;i<3;i++){a[i]={p:i,q:i,r:i,s:i,t:i}}let o=a[0];delete o.p;delete o.s;o.p=40;Object.keys(o).join('')==='qrtp'?o.p+a[2].p:0",
    );
    check(
        "let a=[];for(let i=0;i<3;i++){a[i]={p:i,q:i,r:i,s:i,t:i}}Object.defineProperty(a[0],'r',{get(){return 40}});Object.freeze(a[0]);a[2].r=2;a[0].r+a[2].r",
    );
    check(
        "let a=[];for(let i=0;i<3;i++){a[i]={p:i,q:i,r:i,s:i,t:i}}let o=a[0],k=Symbol();delete o.q;o[k]=40;Reflect.ownKeys(o)[4]===k?o[k]+a[2].q:0",
    );
}

#[test]
fn literal_slots_recheck_layout_presence_and_attributes() {
    check("let i=40,o={a:i,b:i,c:i,d:i};delete o.a;Object.setPrototypeOf(o,{a:2});o.a+o.b");
    check("let i=42,o={a:i,b:i,c:i,d:i};Object.defineProperty(o,'b',{writable:false});o.b=0;o.b");
    check(
        "let i=2,o={a:i,b:i,c:i,d:i};Object.defineProperty(o,'d',{set(v){this.b=v},get(){return this.b}});o.d=40;o.d+o.c",
    );
    check("let i=1,j=41,o={a:i,b:j,c:i,d:i},p={b:i,a:j,d:i,c:i};o.a+p.a");
    check("let i=1,j=41,o={a:i,b:j,c:i,d:i};delete o.a;o.b=42;o.b");
}

#[test]
fn ordinary_reads_resume_at_observable_property_operations() {
    check("let o={x:1,get y(){this.x=40;return 1}};o.x+o.y+o.x");
    check("let o={x:2,set y(v){this.x=v+2}};o.y=o.x*20;o.x");
    check("let o={x:21};Object.freeze(o);o.x=o.x*3;o.x+o.x");
    check("let a={x:2},b={x:20};b.x=a.x*b.x;b.x+a.x");
    check("let o={x:4,y:'2'};Number(o.x+o.y)");
}

#[test]
fn inherited_reads_in_regions_observe_receiver_and_prototype_writes() {
    check("let p={x:0},o=Object.create(p),n=0;for(let i=0;i<7;i++){p.x=i;n+=o.x+o.x}n");
    check("let p={x:1},o=Object.create(p),n=0;for(let i=0;i<7;i++){n+=o.x;o.x=2}n+29");
    check(
        "let p={get x(){return this.y}},o=Object.create(p),n=0;o.y=3;for(let i=0;i<14;i++)n+=o.x;n",
    );
    check("let p={x:2},o=Object.create(p),n=0;for(let i=0;i<21;i++)n+=o.x;n");
}

#[test]
fn getter_registers_preserve_receiver_effects_and_replacement() {
    check("let p={x:1,get y(){return this.x+2}},o=Object.create(p);o.x=40;o.y");
    check(
        "let o={x:20,get y(){return this.x+1}};let n=o.y;Object.defineProperty(o,'y',{get(){return 21}});n+o.y",
    );
    check("let o={x:1,get y(){this.x++;return this.x+40}};o.y===42&&o.x===2?42:0");
    check("let n=0,o={get x(){++n;return 40},get y(){return this.x+1}};o.y+n");
    check("let o={get y(){throw 42}},n=0;try{o.y}catch(e){n=e}n");
    check(
        "let o={x:1,get y(){return this.x+1}},p=new Proxy(o,{get(t,k,r){if(k==='x')return 41;return Reflect.get(t,k,r)}});p.y",
    );
    check("let o={get y(){return this}};o.y===o?42:0");
}

#[test]
fn scalar_getter_preserves_every_suspension_boundary() {
    for source in [
        "(function(){let o={x:20,get y(){return this.x+1}};return o.y+o.y})()",
        "(function(){let o={x:20,get y(){return ++this.x}};return o.y+o.x})()",
        "(function(){let o={x:20,get y(){'use strict';return ++this.x}};return o.y+o.x})()",
    ] {
        check_call_cuts(source, 128);
    }
}

#[test]
fn nested_calls_preserve_budget_and_visible_effects() {
    for source in [
        "(function(){function f(n){if(n<2)return n;return f(n-1)+f(n-2)}return f(5)+37})()",
        "(function(){function f(n){return n<1?18:1+f(n-1)}return f(24)})()",
        "(function(){function f(n){return n<1?-0:f(n-1)*1}return 1/f(4)<0?42:0})()",
        "function f(n,x){if(n===0)return x===undefined?40:0;return f(n-1)+1} f(2,7)",
        "let i=0;function f(n){i++;if(!n)return 39;return f(n-1)} f(2)+i",
        "(function(){function g(n){return n+38}function f(n){return n>0?1+f(n-1):g(n)}return f(4)})()",
        "(function(){let i=0;function g(){return ++i}function f(n){return n>0?1+f(n-1):g()}return f(4)+i+36})()",
        "function f(n){if(!n)throw 40;return f(n-1)+1} let v;try{f(3)}catch(e){v=e+2}v",
    ] {
        check_call_cuts(source, 512);
    }
}

fn check_call_cuts(source: &str, limit: u64) {
    let p = compile_script(source).unwrap();
    let mut step = Task::start(&p, 65536).unwrap();
    for cut in 1..limit {
        let expected = step.resume(&mut 1);
        let mut task = Task::start(&p, 65536).unwrap();
        let mut fuel = cut;
        assert_eq!(task.resume(&mut fuel), expected);
        assert_eq!(fuel, 0);
        if expected == Progress::Done(Value::Number(42.)) {
            return;
        }
        assert_eq!(expected, Progress::Paused);
        assert_eq!(step.position(), task.position());
        task.collect().unwrap();
        assert_eq!(
            task.resume(&mut { limit }),
            Progress::Done(Value::Number(42.))
        );
    }
    panic!("call did not return: {source}")
}

#[test]
fn getter_fallback_invokes_once_with_the_resolved_receiver() {
    check("let n=0,o={x:40,get y(){n++;return this.x+1}};o.y+n");
    check("let n=0,o={x:40,get y(){n++;throw this.x+1}};let v=0;try{v=o.y}catch(e){v=e}v+n");
    check(
        "let n=0,o={x:40};Object.defineProperty(o,'y',{get:new Proxy(function(){return this.x},{apply(f,r){n++;return r.x+1}})});o.y+n",
    );
    check(
        "let o={x:0};Object.defineProperty(o,'y',{get:(function(){return this.x}).bind({x:42})});o.y",
    );
    check("let o={get y(){delete this.y;this.y=40;return 2}};o.y+o.y");
}

#[test]
fn terminal_getter_writes_require_an_ordinary_writable_number() {
    check("let o={x:41,get y(){return ++this.x}};Object.freeze(o);o.y===42&&o.x===41?42:0");
    check(
        "let o={x:41,get y(){'use strict';return ++this.x}};Object.freeze(o);let n=0;try{o.y}catch(e){n=1}n+o.x",
    );
    check("let o={get y(){return ++this.x}};Object.setPrototypeOf(o,{x:41});o.y===42?o.x:0");
    check("let n=0,o={get x(){return 41},set x(v){n+=v},get y(){return ++this.x}};o.y;n");
    check("let o={x:'41',get y(){return ++this.x}};o.y;o.x");
}

#[test]
fn stringify_uses_only_complete_values_at_batch_boundaries() {
    for n in [30, 31, 64, 256, 525, 526, 527, 536, 537, 538, 550] {
        check(&format!(
            r#"let s='x'.repeat({n}),v=[s,42,s,true];
            JSON.stringify(v)==='["'+s+'",42,"'+s+'",true]'?42:0"#
        ));
        check(&format!(
            r#"let s='x'.repeat({n}),v={{a:s,b:42,c:s,d:true}};
            JSON.stringify(v)==='{{"a":"'+s+'","b":42,"c":"'+s+'","d":true}}'?42:0"#
        ));
    }
    check(
        r#"let s='\u0001'.repeat(90), a=[42,s,'\ud800',s];
        JSON.stringify(a)==='[42,"'+'\\u0001'.repeat(90)+'","\\ud800","'+'\\u0001'.repeat(90)+'"]'?42:0"#,
    );
}

#[test]
fn stringify_materializes_index_only_for_observable_hooks() {
    check(
        r#"let reads=0,a=[{}, {get toJSON(){reads++;a[1]=null;
        return function(k){return typeof k+':'+k}}}];
        JSON.stringify(a)==='[{},"string:1"]'&&reads===1?42:0"#,
    );
    check(
        r#"let proto={toJSON(k){return typeof k==='string'?k:'bad'}};
        let a=[Object.create(proto),Object.create(proto)];
        JSON.stringify(a)==='["0","1"]'?42:0"#,
    );
    check(
        r#"let calls=0;let o={toJSON(k){calls++;return k}};
        let a=[o,o];JSON.stringify(a,function(k,v){return k===''?v:k+v})
        ==='["00","11"]'&&calls===2?42:0"#,
    );
    check(
        r#"let seen='';let a=new Proxy([1,2],{get(t,k){
        seen+=k+',';return k==='length'?1:t[k]}});
        JSON.stringify([a])==='[[1]]'&&seen==='toJSON,length,0,'?42:0"#,
    );
    check(
        r#"let a=[{toJSON(k){a.length=1;return k}},2,3];
        JSON.stringify(a)==='["0",null,null]'?42:0"#,
    );
    check(
        r#"let a=[{x:1},[true]];
        JSON.stringify(a,null,1)==='[\n {\n  "x": 1\n },\n [\n  true\n ]\n]'?42:0"#,
    );
    check(
        r#"let a=[];a[0]=a;let v=0;try{JSON.stringify(a)}
        catch(e){if(e instanceof TypeError)v=42}v"#,
    );
}

#[test]
fn stringify_replacer_observes_the_original_root_after_conversion() {
    check(
        r#"let root={toJSON(){return 7}}, count=0;
        let s=JSON.stringify(root,function(k,v){
            if(k==='' && this[k]===root && v===7)count++;
            return v;
        });s==='7'&&count===1?42:0"#,
    );
    check(
        r#"let v={a:1,b:2};let s='{"a":1}';
        JSON.stringify(v,['a'],NaN)===s && JSON.stringify(v,['a'],0.9)===s &&
        JSON.stringify(v,['a'],'')===s?42:0"#,
    );
}

#[test]
fn parsed_strings_survive_inline_boundaries_and_source_reuse() {
    check(
        r#"let s='["","1234567890","12345678901","a\\nb","\\ud800"]';
        let a=JSON.parse(s);s=null;
        a[0]===''&&a[1]==='1234567890'&&a[2]==='12345678901'&&
        a[3]==='a\nb'&&a[4].charCodeAt(0)===55296?42:0"#,
    );
    check(
        r#"let n=0;let a=JSON.parse('{"x":"first","\\u0078":"last"}',
        function(k,v,c){if(k==="x"&&c.source==='"last"')n++;return v});
        a.x==='last'&&n===1?42:0"#,
    );
    check(
        r#"let a=JSON.parse('{"__proto__":"0123456789","constructor":"ordinary"}');
        a.__proto__==='0123456789'&&a.constructor==='ordinary'?42:0"#,
    );
}

#[test]
fn parse_batches_preserve_fuel_on_nested_values_and_syntax_errors() {
    for source in [
        r#"let o=JSON.parse('{"": false, "__proto__": 1, "2": null, "x": [1, 2, 3], "x": 42}');
        o[""]===false&&o.__proto__===1&&o[2]===null&&o.x"#,
        r#"let o=JSON.parse('[ 1, true, null, -0, 3.25, {"a": false}, 42 ]');
        o.length===7&&o[1]&&o[2]===null&&Object.is(o[3],-0)&&o[4]===3.25&&!o[5].a&&o[6]"#,
        r#"let n=0;try{JSON.parse('[1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,{"a": 1e+} ]')}catch(e){if(e instanceof SyntaxError)n=42}n"#,
        r#"let a=JSON.parse('[0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,{"x":[42]}]');a[17].x[0]"#,
        r#"let n=0;try{JSON.parse('[0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,{"x":[42,]}]')}catch(e){if(e instanceof SyntaxError)n=42}n"#,
        r#"let a=JSON.parse('{"x":1,"x":[-0,null,"\\u0041",true,{"n":42}]}');1/a.x[0]<0&&a.x[2]==='A'&&a.x[4].n"#,
    ] {
        check_json_slices(source);
        check_call_cuts(source, 256);
    }
}

#[test]
fn adjacent_json_strings_share_storage_across_yields() {
    let repeated = r#"JSON.parse('["abc","abc","abc","abc"]').length+38"#;
    let distinct = r#"JSON.parse('["abc","abd","abe","abf"]').length+38"#;
    for slice in [1, 2, 7, 8192] {
        let allocations = |source| {
            let p = compile_script(source).unwrap();
            let mut task = Task::start(&p, 65536).unwrap();
            loop {
                let mut fuel = slice;
                match task.resume(&mut fuel) {
                    Progress::Paused => task.collect().map(|_| ()).unwrap(),
                    Progress::Done(Value::Number(42.)) => break task.heap_stats().allocations,
                    other => panic!("{other:?}"),
                }
            }
        };
        let alternating = r#"JSON.parse('["abc","abd","abc","abd"]').length+38"#;
        let baseline = allocations(distinct);
        assert_eq!(allocations(repeated) + 3, baseline);
        assert_eq!(allocations(alternating) + 2, baseline);
    }
    check_json_slices(
        r#"let a=JSON.parse('["a","\u0061","a","\ud800","\ud800","\ud801"]');
        a[0]+='b';a[3]='changed';
        a[0]==='ab'&&a[1]==='a'&&a[2]==='a'&&a[4].charCodeAt(0)===55296&&a[5].charCodeAt(0)===55297&&42"#,
    );
}

#[test]
fn parsed_strings_commit_once_across_frame_and_quota_retries() {
    for source in [
        r#"let a=JSON.parse('["","0123456789","01234567890","a\\nb","\\ud800",{"k":"a","k":"b"}]');
        a.length===6&&a[0]===''&&a[1]==='0123456789'&&a[2]==='01234567890'&&
        a[3]==='a\nb'&&a[4].charCodeAt(0)===55296&&a[5].k==='b'&&42"#,
        r#"let n=0;try{JSON.parse('["a",{"k":"\\u00x0"}]')}catch(e){if(e instanceof SyntaxError)n=42}n"#,
    ] {
        check_json_slices(source);
        check_call_cuts(source, 256);
    }
    let p = compile_script(
        r#"let s='["0123456789","01234567890","a\\tb",{"x":"longer-than-inline","y":"end"}]';
        for(let i=0;i<180;i++){
            let a=JSON.parse(s);
            if(a.length!==4||a[0]!=="0123456789"||a[1]!=="01234567890"||
               a[2]!=="a\tb"||a[3].x!=="longer-than-inline"||a[3].y!=="end")throw i;
        }42"#,
    )
    .unwrap();
    for bytes in [65536, 66053, 1 << 17] {
        let mut task = Task::start(&p, bytes).unwrap();
        assert_eq!(
            task.resume(&mut 1_000_000),
            Progress::Done(Value::Number(42.))
        );
    }
}

#[test]
fn scalar_array_runs_stop_before_observable_boundaries() {
    for source in [
        r#"let a=JSON.parse('[0, 1, -0, true, null,false,4.2e1,"s",{},[1,2],1,2]');
        a.length===12&&Object.is(a[2],-0)&&a[3]&&a[4]===null&&!a[5]&&a[7]==='s'&&a[9][1]===2&&a[6]"#,
        r#"let a=JSON.parse('[1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31,32,42]');
        a.length===33&&a[15]===16&&a[16]===17&&a[32]"#,
        r#"let n=0;try{JSON.parse('[1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,01]')}catch(e){if(e instanceof SyntaxError)n=42}n"#,
    ] {
        check_json_slices(source);
        check_call_cuts(source, 512);
    }
}

#[test]
fn parse_batches_resume_after_heap_pressure_without_appending_twice() {
    let p = compile_script(
        r#"let s='[{"k":"value","k":[1,2,3]},["abcdefghijk",{"v":42}],true]';
        for(let i=0;i<200;i++){
            let a=JSON.parse(s);
            if(a.length!==3||a[0].k.length!==3||a[0].k[2]!==3||
               a[1].length!==2||a[1][0]!=="abcdefghijk"||a[1][1].v!==42||a[2]!==true)throw i;
        }42"#,
    )
    .unwrap();
    for bytes in [65536, 65536 + 517, 1 << 17, 1 << 18] {
        let mut task = Task::start(&p, bytes).unwrap();
        assert_eq!(
            task.resume(&mut 1_000_000),
            Progress::Done(Value::Number(42.)),
            "heap {bytes}"
        );
    }
}

#[test]
fn sibling_records_keep_independent_values_and_descriptor_order() {
    for source in [
        r#"let a=JSON.parse('[{"a":1,"b":2,"c":3,"d":4},{"a":5,"b":6,"c":7,"d":8},{"a":9,"b":10,"c":11,"d":12}]');
        delete a[1].b;a[1].b=42;Object.freeze(a[2]);a[1].d=0;
        a[0].b===2&&a[2].b===10&&a[2].d===12&&Object.keys(a[1]).join()==='a,c,d,b'&&a[1].b"#,
        r#"let a=JSON.parse('[{"a":1,"b":2,"c":3,"d":4},{"a":null,"b":true,"c":-0,"d":42},{"a":9,"b":10,"c":11,"d":1,"d":12}]');
        a[1].a===null&&a[1].b&&Object.is(a[1].c,-0)&&a[2].d===12&&a[1].d"#,
        r#"let a=JSON.parse('[{"a":1,"b":2,"c":3,"d":4},{"a":1,"b":2,"c":3,"d":4},{"a":9,"c":10,"b":11,"d":[42]}]');
        Object.keys(a[2]).join()==='a,c,b,d'&&a[2].d[0]"#,
    ] {
        check_json_slices(source);
        check_call_cuts(source, 512);
    }
}

#[test]
fn parsed_records_preserve_order_independence_and_fuel() {
    for source in [
        r#"let a=JSON.parse('[{"id":1,"ok":true},{"id":2,"ok":false},{"ok":true,"id":3}]');
            delete a[0].id;a[0].ok=0;
            a[1].id===2&&!a[1].ok&&Object.keys(a[2]).join()==='ok,id'?42:0"#,
        r#"let a=JSON.parse('{"id":1,"x":true,"id":42,"3":0,"a":null}');
            Object.keys(a).join()==='3,id,x,a'?a.id:0"#,
        r#"let a=JSON.parse('{"a":-0,"b":1.25,"c":4.2e1,"d":false}');
            1/a.a<0&&a.b===1.25&&a.c"#,
        r#"let v=0;try{JSON.parse('{"id":42,"x":false,}')}catch(e){if(e instanceof SyntaxError)v=42}v"#,
    ] {
        check_json_slices(source);
        check_call_cuts(source, 512);
    }
}

#[test]
fn pending_json_key_spans_preserve_boundaries_and_whitespace() {
    for len in [0, 1, 7, 8, 31, 32, 33, 64] {
        let key = "k".repeat(len);
        check_json_slices(&format!(
            r#"let o=JSON.parse('  {{  "{key}"  :  0 , "{key}" :  {{"x":42}} }}  ');o["{key}"].x"#
        ));
    }
    check_json_slices(r#"let o=JSON.parse('{" A ":1,"\\u0020A ":42}');o[" A "]"#);
}
