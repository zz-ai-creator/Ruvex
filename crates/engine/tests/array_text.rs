#[path = "support/stepped.rs"]
mod stepped;
use stepped::check;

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
