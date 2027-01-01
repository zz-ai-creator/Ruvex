#[path = "support/stepped.rs"]
mod stepped;
use stepped::check;

#[test]
fn joined_segments_keep_units_across_coercion_and_collection() {
    for src in [
        r"let s=String.fromCharCode(97,0xd800,98);[s,s[1],s[2]].join('|')==='a\ud800b|\ud800|b'&&42",
        "let x='xy';let a=[{toString(){x+='z';return x}},true,123456789012345678901n,-0];a.join('/')==='xyz/true/123456789012345678901/0'&&42",
        "let n=0;try{['x',{toString(){n++;return Symbol()}},'y'].join()}catch(e){e instanceof TypeError&&n===1&&42}",
    ] {
        check(src);
    }
}

#[test]
fn generic_join_and_implicit_conversions() {
    for src in [
        "let n=0,a=[];a.join=null;let p=new Proxy(a,{get(t,k,r){n++;return Reflect.get(t,k,r)}});Array.prototype.toString.call(p)==='[object Array]'&&n===2&&42",
        "let p=Proxy.revocable([],{get(){p.revoke();return null}});try{Array.prototype.toString.call(p.proxy)}catch(e){e instanceof TypeError&&42}",
        "[42].join.length===1 && [42].toString.length===0 && [42].join.name==='join' && [42].toString.name==='toString' && 42",
        "[].join()===''&&[null,,undefined,0,-0,true,42n].join()===',,,0,0,true,42'&&42",
        "[4,,2].join('')==='42'&&[4,2].join(undefined)==='4,2'&&42",
        "[4,2].join(null)==='4null2'&&[4,2].join(42n)==='4422'&&42",
        r"['\ud83d','\ude00'].join('')==='\ud83d\ude00'&&['x',,'y'].join('\ud800')==='x\ud800\ud800y'&&42",
        "Array.prototype.join.call('abc','.')==='a.b.c'&&42",
        "Array.prototype.join.call(42)===''&&Array.prototype.join.call(false)===''&&42",
        "Array.prototype.join.call({0:4,1:2,length:2.8},'')==='42'&&42",
        "Array.prototype.join.call({0:1,length:-1})===''&&42",
        "function f(){return +Array.prototype.join.call(arguments,'')} f(4,2)",
        "let a=[4,,];Array.prototype[1]=2; +a.join('')",
        "let a={__proto__:{1:2},0:4,length:'2'};+Array.prototype.join.call(a,'')",
        "let a=[42];a+''==='42'&&+a===42&&a==42&&42",
        "Number([42n])===42&&BigInt([42n])===42n&&42",
        "BigInt.asIntN([0],1n)===0n&&BigInt.asIntN([],1n)===0n&&BigInt.asUintN([7],[42])===42n&&42",
        "BigInt.asIntN(4,[12345678901234567890003n])===3n&&42",
        "try{Array.prototype.join.call(null)}catch(e){e instanceof TypeError&&42}",
        "try{Array.prototype.toString.call(undefined)}catch(e){e instanceof TypeError&&42}",
        "try{Array.prototype.join.call({length:2n})}catch(e){e instanceof TypeError&&42}",
    ] {
        check(src);
    }
}

#[test]
fn inherited_reads_stop_at_the_first_descriptor_or_proxy() {
    for src in [
        "let n=0;let p=new Proxy({0:4},{get(t,k,r){n++;return t[k]+r.d}});let a={__proto__:p,length:1,d:38};Array.prototype.join.call(a)==='42'&&n===1&&42",
        "let p=new Proxy({},{get(){throw 0}});let b={__proto__:p,get 0(){return this.x}};let a={__proto__:b,x:42,length:1};Array.prototype.join.call(a)==='42'&&42",
        "let p=Proxy.revocable({},{});p.revoke();let a={__proto__:p.proxy,length:2,0:4};try{Array.prototype.join.call(a)}catch(e){e instanceof TypeError&&42}",
        "let n=0;let a={length:2,get 0(){Object.setPrototypeOf(this,new Proxy({1:2},{get(t,k){n++;return t[k]}}));return 4}};Array.prototype.join.call(a,'')==='42'&&n===1&&42",
    ] {
        check(src);
    }
}

#[test]
fn observable_access_and_conversion_order() {
    for src in [
        "let n=0;let a={get length(){n=n*10+1;return {valueOf(){n=n*10+2;return 1}}},get 0(){n=n*10+4;return {toString(){n=n*10+5;return '42'}}}};let sep={toString(){n=n*10+3;return ''}};Array.prototype.join.call(a,sep)==='42'&&n===12345&&42",
        "let n=41;[].join({toString(){n++;return ''}});n",
        "let a=[1,2,3];let s={toString(){a.length=1;return '_'}};a.join(s)==='1__'&&42",
        "let a={get 0(){delete this[0];this.length=0;this[1]=2;return 4},length:2};+Array.prototype.join.call(a,'')",
        "let a=[{toString(){a[1]=2;return '4'}},99];+a.join('')",
        "let n=0;let a={get 0(){n++;return {get toString(){n++;return function(){n++;return '39'}}}},length:1};+Array.prototype.join.call(a)+n",
        "let a=[{toString(){return {}},valueOf(){return 42}}];+a.join()",
        "let k=42;try{Array.prototype.join.call({get length(){throw k}},{toString(){k=0}})}catch(e){e===k&&k}",
        "let n=42;try{Array.prototype.join.call({get 0(){n=0},length:1},{toString(){throw 1}})}catch(e){n}",
        "let k=42;try{Array.prototype.join.call({get 0(){throw 1},get 1(){k=0},length:2})}catch(e){k}",
        "let a={length:9007199254740991,get 0(){throw 42}};try{Array.prototype.join.call(a)}catch(e){e}",
    ] {
        check(src);
    }
}

#[test]
fn to_string_uses_the_current_join_and_ignores_arguments() {
    for src in [
        "let a=[42];a.join=function(){return this[0]+arguments.length};a.toString(2)",
        "let x={};let a=[];a.join=function(){return x};a.toString()===x&&42",
        "let a=[42];a.join=null;a.toString()==='[object Array]'&&42",
        "let a=[];delete Array.prototype.join;Object.prototype.toString=function(){return 'wrong'};a.toString()==='[object Array]'&&42",
        "Array.prototype.toString.call({})==='[object Object]'&&42",
        "let x={get join(){delete this.join;return function(){return this.n}},n:42};Array.prototype.toString.call(x)",
        "let a=[4,2];a.join=a.join.bind(a,'');+a.toString()",
        "let a=[42];a.join=function(){return this[0]};+a",
        "let a=[1];a.join=Number; a.toString(99)===0&&42",
        "let n=41;let x={get join(){n++;throw 1}};try{Array.prototype.toString.call(x)}catch(e){n}",
    ] {
        check(src);
    }
}

#[test]
fn nested_aliases_cycles_and_unwinding() {
    for src in [
        "[[4],[2]].join('')==='42'&&[[4,2],3].join('|')==='4,2|3'&&42",
        "let a=[];a[0]=a;a.join()===''&&a.toString()===''&&42",
        "let a=[1,2];a[1]=a;a[2]=3;a.join('-')==='1--3'&&42",
        "let a=[4];let b=[a,2];a[1]=b;a.join('')==='4,2'&&42",
        "let a=[4,2];[a,a].join('|')==='4,2|4,2'&&42",
        "let a=[{toString(){return a.join('')+'42'}}];+a.join()",
        "let a=[1];a[0]={toString(){a[0]=42;throw 1}};try{a.join()}catch(e){}+a.join()",
        "let a=[1];a[0]={toString(){a[0]=42;throw 1}};try{Number(a)}catch(e){}+a",
        "let a=[1];a[0]={toString(){a[0]=42;throw 1}};try{''+a}catch(e){}+a",
        "let a={length:1,get 0(){return [4,2]}};Array.prototype.join.call(a)==='4,2'&&42",
        "let a={length:1,get 0(){return {toString(){return ['4','2'].join('')}}}};+Array.prototype.join.call(a)",
        "let a=[{toString:Array.prototype.join,length:1,0:42}];+a.join()",
        "let a=[42];let x={};Object.defineProperty(x,'p',{get:Array.prototype.join});x.length=1;x[0]=a;+x.p",
        "let x={length:1,0:'42'};Object.defineProperty(x,'v',{get:Array.prototype.toString});x.join=Array.prototype.join;+x.v",
        "let a=[42];let b={valueOf:Array.prototype.join,length:1,0:a};+b",
        "let a=[42];let b={valueOf:Array.prototype.join,length:1,0:a};b+''==='42'&&42",
    ] {
        check(src);
    }
}

#[test]
fn large_lengths_yield_and_output_respects_the_heap_budget() {
    use ruvex_engine::{Progress, Task, compile_script};
    use ruvex_heap::StorageError;

    let p = compile_script("Array.prototype.join.call({length:9007199254740991}, '')").unwrap();
    let mut task = Task::with_limits(&p, 1 << 16, 1 << 18).unwrap();
    for _ in 0..8 {
        let mut fuel = 1024;
        assert_eq!(task.resume(&mut fuel), Progress::Paused);
        assert_eq!(fuel, 0);
        task.collect().unwrap();
    }

    let p = compile_script("let a=[]; a.length=1000000; a.join('1234567890')").unwrap();
    let mut task = Task::with_limits(&p, 1 << 16, 1 << 17).unwrap();
    assert_eq!(
        task.resume(&mut 100000),
        Progress::Failed(StorageError::Limit)
    );
    assert!(task.heap_stats().peak_bytes <= 1 << 17);

    // A chain of native calls runs through resumable records, even with no
    // intervening guest call. Exhaustion must be a host failure.
    let p = compile_script("let a=1;for(let i=0;i<1500;i++)a=[a];+a").unwrap();
    let mut task = Task::with_limits(&p, 1 << 16, 1 << 23).unwrap();
    assert_eq!(
        task.resume(&mut 200000),
        Progress::Failed(StorageError::Limit)
    );
}

#[test]
fn canonical_string_order_is_consistent() {
    for src in [
        r"Object.is('é'.localeCompare('e\u0301'),0)&&42",
        r"let a='é',b='e\u0301';a.localeCompare('f')===b.localeCompare('f')&&a.localeCompare('f')<0&&42",
        r"let s='';let a={toString(){s+='a';return 'x'}},b={toString(){s+='b';return 'x'}};String.prototype.localeCompare.call(a,b)===0&&s==='ab'&&42",
        r"'\ud800'.localeCompare('\ud801')<0&&'\ud801'.localeCompare('\ud800')>0&&42",
    ] {
        check(src)
    }
}

#[test]
fn normalization_and_default_case_conversion() {
    for src in [
        r"'\ud800e\u0301\udfff'.normalize()==='\ud800\u00e9\udfff'&&42",
        r"'\u1100\u1161\u11a8'.normalize('NFC')==='\uac01'&&42",
        r"'\ufb03'.normalize('NFKD')==='ffi'&&42",
        r"'\u0315\u0301'.repeat(40).normalize('NFD')==='\u0301'.repeat(40)+'\u0315'.repeat(40)&&42",
        r"let s='';let x={toString(){s+='x';return 'A'}};let f={toString(){s+='f';return 'NFC'}};String.prototype.normalize.call(x,f)==='A'&&s==='xf'&&42",
        r"try{'a'.normalize('nfc')}catch(e){e instanceof RangeError&&42}",
        r"let o={toString(){throw 1}};'A'.toLocaleLowerCase(o)==='a'&&'ß'.toLocaleUpperCase()==='SS'&&42",
        r"String.prototype.toLowerCase!==String.prototype.toLocaleLowerCase&&42",
    ] {
        check(src);
    }
}

#[test]
fn lazy_intrinsic_tags_are_visible_before_symbol_lookup() {
    check(
        "var toString=Object.prototype.toString;let p=new Promise(()=>{});let before=toString.call(p);delete Promise.prototype[Symbol.toStringTag];before==='[object Promise]'&&toString.call(p)==='[object Object]'&&42",
    );
}

#[test]
fn legacy_numeric_and_string_literals() {
    for src in [
        "052",
        "00042 + 08",
        "0o52",
        "+'042'",
        "({052:42})[42]",
        r"'\052'.charCodeAt(0)",
        r"'\400'===' 0' && '\89'==='89' && 42",
        r"((s)=>s[0]===undefined&&s.raw[0]==='\\052'&&42)`\052`",
        r#"try{eval("'\\052';'use strict'")}catch(e){e instanceof SyntaxError&&42}"#,
    ] {
        check(src);
    }
}

#[test]
fn indexed_store_exits_preserve_receiver_and_post_increment() {
    check(
        "let a=[],i=0,n=0;Object.defineProperty(Array.prototype,'35',{set(v){if(this===a)n=v+i},configurable:true});while(i<100)a[i++]=i;delete Array.prototype[35];n===72&&a.length===100&&!(35 in a)&&a[99]===100&&42",
    );
    check(
        "'use strict';let a=[],i=0;Object.defineProperty(a,'35',{value:1});try{while(i<100)a[i++]=i}catch(e){if(!(e instanceof TypeError))throw e}i===36&&a[34]===35&&a[35]===1&&42",
    );
}

#[test]
fn local_updates_preserve_aliases_and_evaluation_order() {
    for src in [
        "function f(){let a=[],i=0;a[i++]=42;return i===1&&a[0]}f()",
        "function f(){let a=[],i=43;a[0]=--i;return a[0]}f()",
        "function f(){let a=[],i=0;a[i]=++i;return i===1&&a[0]===1&&42}f()",
        "function f(){let a={valueOf(){return 1}},old=a;a[a++]=42;return a===2&&old[1]}f()",
        "function f(){let a=[],old=a,i={valueOf(){a=[];return 0}};a[i++]=42;return a.length===0&&old[0]}f()",
        "function f(){let a=[],i=1n;a[i--]=42;return i===0n&&a[1]}f()",
        "function f(){let a=21;return a+a++}f()",
        "function f(){let a=21,b=21;return a+b++}f()",
    ] {
        check(src);
    }
}

#[test]
fn indexed_sequences_stop_at_inherited_elements_and_receiver_changes() {
    for src in [
        "let a=[],n=0;Object.defineProperty(Object.prototype,'67',{set(v){n=v},configurable:true});for(let i=0;i<150;i++)a[i]=i;delete Object.prototype[67];n===67&&!Object.hasOwn(a,67)&&a[149]===149&&42",
        "let a=[];Object.defineProperty(Array.prototype,'80',{value:23,configurable:true});for(let i=0;i<160;i++)a[i]=i;let x=a[80];delete Array.prototype[80];x===23&&!Object.hasOwn(a,80)&&a[159]===159&&42",
        "'use strict';let a=[],caught=false;Object.defineProperty(Object.prototype,'55',{value:23,configurable:true});try{for(let i=0;i<160;i++)a[i]=i}catch(e){caught=e instanceof TypeError}delete Object.prototype[55];caught&&a.length===55&&42",
        "let a=[],b=[];for(let i=0;i<160;i++){a[i]=i;b[i]=i+1};b[41]===42&&a[42]",
        "let a=[];for(let i=0;i<120;i++){a[i]=i;a[i]=i+1};a.length===120&&a[41]",
        "let a=[];for(let i=0;i<120;i++)a[2*i]=i;!(1 in a)&&a.length===239&&a[84]",
        "let a=new Uint8ClampedArray(100);for(let i=0;i<200;i++)a[i]=i+0.5;a[41]===42&&a[42]",
    ] {
        check(src);
    }
}

#[test]
fn indexed_updates_preserve_partial_exits_and_fuel() {
    use ruvex_engine::{Progress, Task, Value, compile_script};
    for source in [
        "function f(){let a=[],i=0;while(i<100)a[i++]=i;i=100;while(i>0)a[i--]=i;return a[43]}f()",
        "function f(){let a=[],i=0;while(i<100)a[i++]=i;i=0;while(i<100)a[i++]=i;return a[41]}f()",
        "function f(){'use strict';let a=[],i=0;while(i<90)a[i++]=0;Object.defineProperty(a,'41',{writable:false});i=0;try{while(i<90)a[i++]=i}catch(e){return e instanceof TypeError&&a[41]===0&&i}}f()",
        "function f(){let a=[],i=0,n=0;while(i<90)a[i++]=0;Object.defineProperty(a,'41',{set(v){n=v}});i=0;while(i<90)a[i++]=i;return n}f()",
        "function f(){let a=[],i=0,n=0;while(i<90)a[i++]=0;delete a[41];Object.defineProperty(Array.prototype,'41',{set(v){n=v},configurable:true});i=0;while(i<90)a[i++]=i;delete Array.prototype[41];return n}f()",
        "function f(){let a=[],i=0;while(i<200){a[i++]=i;if(i===42)break}return a[41]}f()",
        "function f(){let a=[],i=100;while(i>0){a[i--]=i;if(i===42)break}return a[43]}f()",
        "function f(){let a=[],i=0,n=0;while(i<160){a[i++]=i;if(i===42)n=a[41]}return n}f()",
        "function f(){let a=[],i=0;Object.defineProperty(a,'41',{set(x){if(x!==42)throw 1}});while(i<42)a[i++]=i;return i}f()",
    ] {
        let program = compile_script(source).unwrap();
        let mut cost = None;
        for slice in [1u64, 128, 137, 263, 10000] {
            let mut task = Task::start(&program, 1 << 18).unwrap();
            let mut used = 0;
            loop {
                let mut fuel = slice;
                let state = task.resume(&mut fuel);
                used += slice - fuel;
                match state {
                    Progress::Paused => {
                        assert!(used < 10000 && fuel < slice);
                        task.collect().unwrap();
                    }
                    Progress::Done(Value::Number(42.)) => break,
                    other => panic!("{source}: {other:?}"),
                }
            }
            assert_eq!(*cost.get_or_insert(used), used, "{source} at {slice}");
        }
    }
}

#[test]
fn locale_case_handles_context_and_validates_every_tag() {
    for src in [
        r"'I\u0323\u0307I'.toLocaleLowerCase('TR-latn-tr')==='i\u0323ı'&&42",
        r"'i'.toLocaleUpperCase(['Az-AZ','en'])==='İ'&&42",
        r"'J\u0301'.toLocaleLowerCase('lt-u-ca-gregory')==='j\u0307\u0301'&&42",
        r"'i\u0307'.toLocaleUpperCase('lit')==='I'&&42",
        r"'i'.toLocaleUpperCase('tr-z-ab-t-en-us-h0-hybrid-x-t')==='İ'&&42",
        r"'i'.toLocaleUpperCase(['und','tr'])==='I'&&42",
        r"let log='';let x={toString(){log+='R';return 'i'}};let l={get length(){log+='L';return 3},get 1(){log+='G';return {toString(){log+='T';return 'tr'}}},get 2(){log+='E';return 'az'}};String.prototype.toLocaleUpperCase.call(x,l)==='İ'&&log==='RLGTE'&&42",
        r"try{''.toLocaleLowerCase(['tr','bad_locale'])}catch(e){e instanceof RangeError&&42}",
        r"try{'a'.toLocaleUpperCase(['en',null])}catch(e){e instanceof TypeError&&42}",
        r"try{'a'.toLocaleLowerCase(null)}catch(e){e instanceof TypeError&&42}",
        r"let n=0; for(let tag of ['en-u','en-x','en-U-ca-u-nu','en-t-abc-z0','de-1996-1996','abcd','en-u-00','tr--TR','und-123456789']){try{'x'.toLocaleLowerCase(tag)}catch(e){if(e instanceof RangeError)n++}}n===9&&42",
    ] {
        check(src);
    }
}
