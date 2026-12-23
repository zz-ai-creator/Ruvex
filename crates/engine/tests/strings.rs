#[path = "support/stepped.rs"]
mod stepped;
use stepped::check;

#[test]
fn literal_appends_preserve_snapshots_and_fuel() {
    use ruvex_engine::{Progress, Task, Value, compile_script};
    let source = r"(function(){
        let s='', saved='';
        for(let i=0;i<128;i++){
            s+='x';
            if(i===17) saved=s;
        }
        let fork=saved+'!';
        return saved.length===18 && fork[18]==='!' && s[18]==='x' && s.length===128 && 42;
    })()";
    check(source);
    let program = compile_script(source).unwrap();
    let mut remaining = None;
    for reuse in [false, true] {
        let mut task = Task::start(&program, 65536).unwrap();
        task.set_text_reuse(reuse);
        let mut fuel = 20000;
        assert_eq!(task.resume(&mut fuel), Progress::Done(Value::Number(42.)));
        assert_eq!(*remaining.get_or_insert(fuel), fuel);
    }
}

#[test]
fn concatenation_preserves_shared_prefixes_across_callbacks() {
    check(
        r"let a='x'.repeat(63)+'\ud800',b=a+'\udc00',c=a+'!',d=b+b[63];a.length===64&&b.codePointAt(63)===65536&&c[64]==='!'&&d.charCodeAt(65)===55296&&42",
    );
    check(
        "let a='x'.repeat(512),b=a+a,box=Object(b),f=()=>b,c=b+b,d=c+b,e=b+'y'.repeat(8);f().length===1024&&box.length===1024&&box[1023]==='x'&&c.length===2048&&d.length===3072&&e[1024]==='y'&&42",
    );
    check(
        "let a='a'.repeat(512),b=a+a,arr=[b];for(let i=0;i<8;i++)arr.push(arr[i]+String(i));arr[0]===b&&arr[7].slice(-7)==='0123456'&&arr[8].length===1032&&42",
    );
}

#[test]
fn exotic_properties_and_identity() {
    for s in [
        "let x=new String('42');typeof x==='object'&&x instanceof String&&x.length===2&&+x",
        "let x=Object('42');Object(x)===x&&Object.prototype.toString.call(x)==='[object String]'&&+x.valueOf()",
        "let x=new String('4'+'2');let y=x[0];x=null;+(y+'2')",
        "let x=new String('42');let a=Object.getOwnPropertyDescriptor(x,0);!a.writable&&!a.configurable&&a.enumerable&&+(a.value+x[1])",
        "let x=Object('42');x[0]='3';x.length=1;!(delete x[1])&&+(x[0]+x[1])",
        "'use strict';let x=Object('42');try{x[0]='4'}catch(e){e instanceof TypeError&&+x}",
        "let x=Object('42');Object.defineProperty(x,'0',{value:'4'});try{Object.defineProperty(x,'1',{value:'4'})}catch(e){e instanceof TypeError&&+x}",
        "let x=Object('42');try{Object.defineProperty(x,'0',{get(){return 4}})}catch(e){e instanceof TypeError&&+x}",
        "let x=Object('42');x[8]=1;x['01']=0;let a=Object.getOwnPropertyNames(x);a[0]==='0'&&a[1]==='1'&&a[2]==='8'&&a[3]==='length'&&a[4]==='01'&&42",
        "let x=Object('42');x.a=1;Object.freeze(x);Object.isFrozen(x)&&Object.keys(x).length===3&&+x",
        "let x=Object('42');Object.setPrototypeOf(x,null);+String.prototype.valueOf.call(x)",
        "let x=Object('42');let o={...x};x=null;!Object.hasOwn(o,'length')&&+(o[0]+o[1])",
        "function f(){return this instanceof String&&this===this&&+this[0]*10+(+this[1])}f.call('42')",
        "function f(){'use strict';return this==='42'&&42}f.call('42')",
        "let f=String.bind(null,42);let s=new f();s instanceof f&&s instanceof String&&+s",
        "let k=0;let s=new String({toString(){k++;return 41}});+s+k",
        "let x=Object('x');x.toString=()=>42;JSON.stringify(x)==='\"42\"'&&42",
        "try{String.prototype.valueOf.call(Object.create(String.prototype))}catch(e){e instanceof TypeError&&42}",
        "let i=0;Object.defineProperty(String.prototype,'p',{set:function(v){'use strict';if(this==='x')i=v}});'x'.p=42;i",
        "let x=Object('42');let y=Object(x[0]);x=null;+(y[0]+'2')",
        "let x=Object('42');+(x['0']+x['1'])",
        "function f(x){x='42';return +arguments['0']}f('41')",
        "let count=0;let a={get x(){count++;return '41'}};let b=+a.x;count+b",
        r#"let x=Object('\uD800\uDF00');x[0].charCodeAt()===0xd800&&x[1].charCodeAt()===0xdf00&&42"#,
    ] {
        check(s)
    }
}

#[test]
fn generic_conversion_and_utf16() {
    for s in [
        r#"'\ufeff\u2000 42\u2029\u00a0'.trim()==='42'&&42"#,
        r#"'\u0085\u180ex'.trim().length===3&&42"#,
        "let p=String.prototype;p.trimStart===p.trimLeft&&p.trimEnd===p.trimRight&&' x '.trimLeft()==='x '&&' x '.trimEnd()===' x'&&42",
        "String.prototype.trim.call(42)==='42'&&String.prototype.at.call(false,-1)==='e'&&42",
        "let i=0;let x={get toString(){i++;return ()=>{i++;return ' 40 '}}};+String.prototype.trim.call(x)+i",
        "let i='';let x={toString(){i+='s';return 'abcd'}};let v=String.prototype.substring.call(x,{valueOf(){i+='a';return 3}},{valueOf(){i+='b';return 1}});i==='sab'&&v==='bc'&&42",
        "let x={toString(){return {}},valueOf(){return '42'}};+String.prototype.slice.call(x,{valueOf(){return 0}})",
        "try{String.prototype.trim.call(null)}catch(e){e instanceof TypeError&&42}",
        "let i=0;try{'42'.slice({valueOf(){throw 42}},{valueOf(){i++;return 1}})}catch(e){i+e}",
        "'abcde'.substr(-4,2)==='bc'&&'abcde'.substr(1,-1)===''&&42",
        r#"'\ud800a\udfff'.toWellFormed()==='\ufffda\ufffd'&&'\ud800\udfff'.isWellFormed()&&42"#,
        r#"let s='\ud800\ud800\udc00\udc00';!s.isWellFormed()&&s.toWellFormed()==='\ufffd\ud800\udc00\ufffd'&&42"#,
    ] {
        check(s)
    }
}

#[test]
fn positions_split_and_observable_argument_order() {
    for s in [
        "'ababa'.lastIndexOf('aba')===2&&'ababa'.lastIndexOf('aba',1)===0&&'ababa'.lastIndexOf('a',NaN)===4&&42",
        "'abc'.indexOf('',9)===3&&'abc'.lastIndexOf('',-1)===0&&'abc'.indexOf('b',Infinity)===-1&&42",
        "let s='abc';s.includes('b',1)&&s.startsWith('bc',1)&&s.endsWith('ab',2)&&s.endsWith('',0)&&42",
        "let a='';let s={toString(){a+='s';return 'abc'}};let pat={toString(){a+='p';return 'b'}};let pos={valueOf(){a+='i';return 1}};String.prototype.indexOf.call(s,pat,pos)===1&&a==='spi'&&42",
        "let n=0;let a={toString(){n++;return '1'}};let x='a1a'.indexOf(a,{valueOf(){n++;return 0}});39+n+x",
        "let s='   42   '.split('  ');s.length===3&&s[0]===''&&s[1]===' 42'&&s[2]===' '&&42",
        "let a='';let x={toString(){a+='x';return 'a,b,c'}};let sep={toString(){a+='s';return ','}};let lim={valueOf(){a+='l';return 2}};let r=String.prototype.split.call(x,sep,lim);a==='xls'&&r.length===2&&r[1]==='b'&&42",
        "let n=41;let a='a'.split({toString(){n++;return 'a'}},0);!a.length&&n",
        "let s='42';let r=s.split(undefined);r[0]===s&&r.length===1&&s.split('',-1).length===2&&42",
        "'x,x,'.split(',')[2]===''&&''.split(',').length===1&&''.split('').length===0&&42",
        r#"let a='\ud800\udfff'.split('');a.length===2&&a[0].charCodeAt()===0xd800&&a[1].charCodeAt()===0xdfff&&42"#,
        "let a='4,2'.split({toString(){return ','}});+(a[0]+a[1])",
        "let a='';let o={toString(){a+='o';return 'x'}};try{'abc'.split(o,{valueOf(){throw 42}})}catch(e){a===''&&e}",
    ] {
        check(s)
    }
}

#[test]
fn builders_and_resource_limits() {
    use ruvex_engine::{Progress, Task, compile_script};
    for s in [
        "'x'.repeat(42.9).length",
        "''.repeat(1e30)===''&&'abc'.repeat(-0.5)===''&&42",
        "try{''.repeat(Infinity)}catch(e){e instanceof RangeError&&42}",
        "try{'x'.repeat(-1)}catch(e){e instanceof RangeError&&42}",
        "'x'.padStart(6,'ab')==='ababax'&&'x'.padEnd(4,'ab')==='xaba'&&'x'.padEnd(2)==='x '&&42",
        "let n=42;let a={toString(){n++;return 'x'}};'abc'.padStart(3,a);n",
        "let n=40;let a='1'.padStart({valueOf(){n++;return 2}},{toString(){n++;return '4'}});a==='41'&&n",
        "let n=40;let a={toString(){n++;return '2'}};'4'.concat(a,a)==='422'&&n",
        "let i=0;try{'x'.concat({toString(){throw 42}},{toString(){i++;return ''}})}catch(e){i+e}",
        r#"let a=''.padEnd(3,'\ud800\udfff');a.length===3&&!a.isWellFormed()&&42"#,
    ] {
        check(s)
    }
    for s in ["'a'.repeat(10000000)", "'a'.padStart(10000000)"] {
        let p = compile_script(s).unwrap();
        let mut t = Task::with_limits(&p, 1 << 16, 1 << 18).unwrap();
        assert_eq!(
            t.resume(&mut 100),
            Progress::Failed(ruvex_heap::StorageError::Limit)
        );
    }
}

#[test]
fn template_and_code_conversions_resume_once() {
    for s in [
        "String.raw({raw:'42'})==='42'&&42",
        "String.raw({raw:['4','2']})==='42'&&String.raw({raw:['4','2']},undefined)==='4undefined2'&&42",
        "let n=0;let x={get raw(){n++;return {get length(){n++;return {valueOf(){n++;return 1}}},get 0(){n++;return {toString(){n++;return '37'}}}}}};+String.raw(x)+n",
        "let r=['4','3'];let x={toString(){r[1]='2';return ''}};+String.raw({raw:r},x)",
        "let k=0;let x={toString(){k++;return 'x'}};String.raw({raw:[]},x)===''&&String.raw({raw:['42']},x)==='42'&&k+42",
        "let k=0;try{String.raw({raw:['a','b']},{toString(){k++;throw 41}})}catch(e){k+e}",
        "try{String.raw({raw:null})}catch(e){e instanceof TypeError&&42}",
        "let k=0;let x={valueOf(){k++;return 52}};let r=String.fromCharCode(x,x);r==='44'&&k+40",
        "let s=String.fromCodePoint.apply(null,[0,65535,65536,1114111,55296]);s.length===7&&s.codePointAt(4)===1114111&&s.charCodeAt(6)===55296&&42",
        "String.fromCodePoint(65536,'1114111',false).length===5&&42",
        "try{String.fromCodePoint(Symbol(),1114112)}catch(e){e instanceof TypeError&&42}",
        "try{String.fromCodePoint(65536,65536.5)}catch(e){e instanceof RangeError&&42}",
        "let k=0;let a={get valueOf(){k++;return function(){k++;return 128578}}};String.fromCodePoint(a).length===2&&k+40",
        "let i=0;try{String.fromCodePoint(-1,{valueOf(){i++;return 0}})}catch(e){e instanceof RangeError&&i+42}",
        "let i=0;try{String.fromCharCode({valueOf(){i++;throw 41}},42)}catch(e){i+e}",
    ] {
        check(s);
    }
}

#[test]
fn nested_json_survives_allocation_retries() {
    use ruvex_engine::{Progress, Task, Value, compile_script};
    let p=compile_script(r#"let data={a:[1,{b:[2,3]}],c:{d:4}};let expected='{"a":[1,{"b":[2,3]}],"c":{"d":4}}';let pretty=JSON.stringify(data,null,2);
    for(let i=0;i<200;i++){if(JSON.stringify(data)!==expected||JSON.stringify(data,null,2)!==pretty)throw i}42"#).unwrap();
    for bytes in [1 << 18, (1 << 18) + 517, 1 << 19] {
        let mut task = Task::start(&p, bytes).unwrap();
        assert_eq!(
            task.resume(&mut 1_000_000),
            Progress::Done(Value::Number(42.)),
            "heap {bytes}"
        );
    }
}

#[test]
fn unicode_casing() {
    for src in [
        "'stra\\u00DFe'.toUpperCase()==='STRASSE'&&42",
        "'\\u0130'.toLowerCase()==='i\\u0307'&&42",
        "'A\\u0301\\u03A3'.toLowerCase()==='a\\u0301\\u03C2'&&42",
        "'A\\u03A3\\u0301Z'.toLowerCase()==='a\\u03C3\\u0301z'&&42",
        "'\\uD800a\\uDC00'.toUpperCase()==='\\uD800A\\uDC00'&&42",
        "'\\uD801\\uDC00'.toLowerCase()==='\\uD801\\uDC28'&&42",
        "let k=0;String.prototype.toUpperCase.call({toString(){k++;return 'a'}})==='A'&&k===1&&42",
        "let n=0;try{String.prototype.toLowerCase.call(null)}catch(e){if(e instanceof TypeError)n=42}n",
    ] {
        check(src)
    }
}

#[test]
fn search_protocol() {
    for src in [
        "'abc'.search('b')===1&&'abc'.search()===0&&'abc'.search(/x/)===-1&&42",
        "let r=/b/g;r.lastIndex=19;'abc'.search(r)===1&&r.lastIndex===19&&42",
        "let r=/a/y;r.lastIndex=-0;'abc'.search(r)===0&&Object.is(r.lastIndex,-0)&&42",
        "let x={};String.prototype.search.call(x,{[Symbol.search](v){return v===x?42:0}})",
        "let o={lastIndex:{},exec(){this.lastIndex=3;return {index:42}}};let x=o.lastIndex;RegExp.prototype[Symbol.search].call(o,'')===42&&o.lastIndex===x&&42",
        "let r=/a/;r.lastIndex=4;r.exec=function(){this.lastIndex=42;throw 1};try{'a'.search(r)}catch(e){r.lastIndex}",
        "let r=/a/;r.exec=null;r.lastIndex=5;'a'.search(r)===0&&r.lastIndex===5&&42",
        "let log='';let n=1;let r={get lastIndex(){log+='g';return n},set lastIndex(v){log+='s';n=v},exec(){log+='e';return {get index(){log+='i';return 42}}}};RegExp.prototype[Symbol.search].call(r,'x')===42&&log==='gsegsi'&&n===1&&42",
        "let r={lastIndex:1,exec(){return 2}};try{RegExp.prototype[Symbol.search].call(r,'')}catch(e){e instanceof TypeError&&r.lastIndex===0&&42}",
    ] {
        check(src)
    }
}

#[test]
fn replacement_protocol() {
    for src in [
        "'aba'.replace('a','x')==='xba'&&42",
        "'aba'.replaceAll('a','x')==='xbx'&&42",
        "'ab'.replaceAll('','|')==='|a|b|'&&42",
        "'abc'.replace('b',\"$$-$&-$`-$'-$1\")==='a$-b-a-c-$1c'&&42",
        "let log='';let a='aba'.replaceAll('a',(m,i,s)=>{log+=i;return {toString(){return s.length}}});log==='02'&&a==='3b3'&&42",
        "let x={};String.prototype.replace.call(x,{[Symbol.replace](v,r){return v===x?r:0}},42)",
        "let n=0;try{'x'.replaceAll(/x/,'')}catch(e){if(e instanceof TypeError)n=42}n",
        "let n=0;'x'.replace('z',{toString(){n=42;return ''}});n",
        "let n=0;let a='aaa'.replaceAll('aa',()=>{n++;return '$&'});n===1&&a==='$&a'&&42",
        "'ab'.replaceAll('',(m,i)=>i)==='0a1b2'&&42",
        "let x={[Symbol.match]:true,get flags(){return {toString(){return 'g'}}},[Symbol.replace](){return 42}};'x'.replaceAll(x,'')",
    ] {
        check(src)
    }
}

#[test]
fn regex_replacement() {
    for src in [
        "'abc'.replace(/(b)/,\"$$-$&-$`-$'-$01-$10-$2\")==='a$-b-a-c-b-b0-$2c'&&42",
        "'aba'.replaceAll(/a/g,'x')==='xbx'&&42",
        "'ab'.replace(/(?:)/g,'-')==='-a-b-'&&42",
        "'\\uD83D\\uDE00'.replace(/(?:)/gu,'-')==='-\\uD83D\\uDE00-'&&42",
        "'ab'.replace(/(?<letter>a)(x)?/,'$<letter>-$2-$<none>')==='a--b'&&42",
        "let n=0;let x='aba'.replace(/(?<a>a)(b)?/g,(v,a,b,i,s,g)=>{n+=g.a===a&&s==='aba'?1:0;return i});n===2&&x==='02'&&42",
        "let r=/a/g;let i=0;let log='';r.exec=()=>{log+='e';return i++?null:{0:'a',length:1,index:0}};let s='a'.replace(r,()=>{log+='r';return 'b'});s==='b'&&log==='eer'&&42",
        "let r=/a/;r.exec=()=>({0:'a',index:0,length:1,groups:{get x(){return {toString(){return 'b'}}}}});'a'.replace(r,'$<x>')==='b'&&42",
        "let n=0;try{'abc'.replace(/b/,()=>{throw 42})}catch(e){n=e}n",
    ] {
        check(src)
    }
}

#[test]
fn regexp_iterators_and_splitting() {
    for src in [
        "'a,b,c'.split(/,/).join('-')==='a-b-c'&&42",
        "'a,b;c'.split(/([,;])/g,4).join('')==='a,b;'&&42",
        "'a'.split(/(b)?a/)[1]===undefined&&''.split(/a/).length===1&&''.split(/(?:)/).length===0&&42",
        "'\\uD83D\\uDE00x'.split(/(?:)/u).length===2&&42",
        "let a='aba'.matchAll(/a/g);a.next().value.index===0&&a.next().value.index===2&&a.next().done&&a.next().done&&42",
        "let r=/a/g;r.lastIndex=1;let a='aba'.matchAll(r);a.next().value.index===2&&r.lastIndex===1&&42",
        "let a='abc'.matchAll('b');a.next().value.index===1&&a.next().done&&42",
        "let a=/a/[Symbol.matchAll]('aa');!a.next().done&&a.next().done&&42",
        "let n=0;try{'a'.matchAll(/a/)}catch(e){if(e instanceof TypeError)n=42}n",
        "let r=/a/;let f='';r.constructor={[Symbol.species]:function(x,flags){f=flags;return /a/y}};'a'.split(r).length===2&&f==='y'&&42",
        "let r=/a/g;let i=0;r.constructor={[Symbol.species]:function(){return {exec(){return i++?null:{0:'a',index:42}}}}};let a='a'.matchAll(r);a.next().value.index===42&&a.next().done&&42",
        "let a='\\uD83D\\uDE00'.matchAll(/(?:)/gu);a.next().value.index===0&&a.next().value.index===2&&a.next().done&&42",
    ] {
        check(src)
    }
}

#[test]
fn global_coercion_observes_script_bindings_and_accessors() {
    for source in [
        "var toString=function(){return this===globalThis?'42':'0'};+String(globalThis)",
        "var valueOf=function(){return 42};+globalThis",
        "let toString=()=>0;String(globalThis)==='[object Object]'&&42",
        "let n=0;Object.defineProperty(globalThis,'toString',{get(){n++;return function(){return this===globalThis?'41':'0'}}});+String(globalThis)+n",
        "var toString=0,valueOf=function(){return 42};+String(globalThis)",
        "var toString=function(){throw 42};try{String(globalThis)}catch(e){e}",
    ] {
        check(source);
    }
}

#[test]
fn short_results_survive_escape_and_width_changes() {
    for source in [
        r"let a='123456789'+'\ud800', b=a+'\udc00'; a.length===10&&a.charCodeAt(9)===55296&&b.length===11&&b.codePointAt(9)===65536&&42",
        r"let s='A\ud800\udc00Z', left=s.slice(0,2), right=s.slice(2);left+right===s&&left.charCodeAt(1)===55296&&right.charCodeAt(0)===56320&&42",
        "let a=''+(-12345678n), b=''+false, c=''+null, d=''+undefined; a==='-12345678'&&b==='false'&&c==='null'&&d==='undefined'&&42",
        "let a=''+(-0), b=''+Infinity, c=''+NaN; a==='0'&&b==='Infinity'&&c==='NaN'&&42",
        "let s='p'+1, a={[s]:42}, f=()=>s; for(let i=0;i<50;i++){let t='p'+i; if(i!==1)a[t]=0} a[f()]",
        "let a='0123456789'+'x', b=a.slice(0,10), c=a.slice(1); b==='0123456789'&&c==='123456789x'&&a===b+'x'&&42",
    ] {
        check(source);
    }
}

#[test]
fn bulk_code_arguments_preserve_reads_errors_and_utf16() {
    for src in [
        "let a=[0,0,0,0,0,0,Symbol(),-1];try{String.fromCodePoint.apply(null,a)}catch(e){e instanceof TypeError&&42}",
        "let a=[0,0,0,0,0,0,NaN,Symbol()];try{String.fromCodePoint.apply(null,a)}catch(e){e instanceof RangeError&&42}",
        "let a=[1,2,3,4,5,6,0x1f600,42];String.fromCodePoint.apply(null,a).charCodeAt(8)",
        "let a=[0,0,0,0,0,0,0,42];Object.defineProperty(a,6,{get(){a[7]=41;return 1}});let s=String.fromCodePoint.apply(null,a);s.charCodeAt(6)+s.charCodeAt(7)",
        "let a=[-1,2,3,4,5,6,7,8];Object.defineProperty(a,7,{get(){throw 42}});try{String.fromCodePoint.apply(null,a)}catch(e){e}",
        "let a=[1,2,3,4,5,6,7,1114112];try{String.fromCodePoint.apply(null,a)}catch(e){e instanceof RangeError&&42}",
        "let a=[1,2,3,4,5,6,{valueOf(){a[7]=1;return 0}},42];String.fromCharCode.apply(null,a).charCodeAt(7)",
        "let a=[Infinity,-Infinity,NaN,2**90,65536,-65536,0,-65494.75];let s=String.fromCharCode.apply(null,a);s.slice(0,7)==='\\0'.repeat(7)&&s.charCodeAt(7)",
        "let a=[1,2,3,4,5,6,7,,];Array.prototype[7]=42;String.fromCharCode.apply(null,a).charCodeAt(7)",
    ] {
        check(src);
    }
}

#[test]
fn html_wrappers_preserve_code_units_and_coercion_order() {
    for src in [
        r#""x".anchor('a"b&<')==='<a name="a&quot;b&<">x</a>'&&42"#,
        r#""x".big('a"b&<')==='<big>x</big>'&&42"#,
        r#""x".blink('a"b&<')==='<blink>x</blink>'&&42"#,
        r#""x".bold('a"b&<')==='<b>x</b>'&&42"#,
        r#""x".fontcolor('a"b&<')==='<font color="a&quot;b&<">x</font>'&&42"#,
        r#""x".fontsize('a"b&<')==='<font size="a&quot;b&<">x</font>'&&42"#,
        r#""x".fixed('a"b&<')==='<tt>x</tt>'&&42"#,
        r#""x".italics('a"b&<')==='<i>x</i>'&&42"#,
        r#""x".link('a"b&<')==='<a href="a&quot;b&<">x</a>'&&42"#,
        r#""x".small('a"b&<')==='<small>x</small>'&&42"#,
        r#""x".strike('a"b&<')==='<strike>x</strike>'&&42"#,
        r#""x".sub('a"b&<')==='<sub>x</sub>'&&42"#,
        r#""x".sup('a"b&<')==='<sup>x</sup>'&&42"#,
        r#"let s='',v={toString(){s+='v';return '<&"'}},a={toString(){s+='a';return '"x"'}};String.prototype.link.call(v,a)==='<a href="&quot;x&quot;"><&"</a>'&&s==='va'&&42"#,
        r#"let a={toString(){throw 1}};let n=0;try{String.prototype.anchor.call(null,a)}catch(e){if(e instanceof TypeError)n=42};'x'.big(a)==='<big>x</big>'&&n"#,
        r#"'\ud800'.fontcolor()==='<font color="undefined">\ud800</font>'&&42"#,
    ] {
        check(src);
    }
}

#[test]
fn dense_code_points_keep_order_across_buffer_boundaries() {
    for count in [8, 255, 256, 257] {
        check(&format!(
            r#"let a=new Array({count}).fill(0x10ffff);
            a[0]=-0; a[1]=0xd800; a[2]=0xffff; a[3]=0x10000;
            let s=String.fromCodePoint.apply(null,a);
            s.length===2*{count}-3 && s.charCodeAt(0)===0 &&
            s.charCodeAt(1)===0xd800 && s.charCodeAt(2)===0xffff &&
            s.codePointAt(3)===65536 && s.codePointAt(s.length-2)===0x10ffff && 42"#
        ));
    }
}

#[test]
fn invalid_dense_point_does_not_need_an_output_buffer() {
    use ruvex_engine::{Progress, Task, Value, compile_script};
    let program = compile_script(
        "let a=new Array(8192).fill(65536);a[8191]=-1;try{String.fromCodePoint.apply(null,a)}catch(e){e instanceof RangeError&&42}"
    ).unwrap();
    // The list fits, but creating an unused 16K-unit string can exhaust
    // the remaining heap before the last argument raises RangeError.
    let mut task = Task::with_limits(&program, 1 << 18, 560 << 10).unwrap();
    assert_eq!(
        task.resume(&mut 1_000_000),
        Progress::Done(Value::Number(42.))
    );
}

#[test]
fn numeric_code_reads_preserve_utf16_conversion_and_overrides() {
    check(
        r#"let s="A\uD83D\uDE00\uD800", k=0;
        let i={valueOf(){k++;return 1}};
        s.charCodeAt(NaN)===65 && s.charCodeAt(-0.9)===65 &&
        s.codePointAt(1.9)===128512 && s.codePointAt(2)===0xde00 &&
        s.codePointAt(3)===0xd800 && s.codePointAt(Infinity)===undefined &&
        Number.isNaN(s.charCodeAt(-1)) && s.codePointAt(i)===128512 && k===1 && 42"#,
    );
    check(
        r#"let old=String.prototype.charCodeAt;
        String.prototype.charCodeAt=function(i){return i+8};
        "abc".charCodeAt(2)===10 && old.call("abc",1)===98 && 42"#,
    );
}

#[test]
fn primitive_length_counts_utf16_and_preserves_observable_reads() {
    for src in [
        r"let t='\u{1f642}\ud800',s=0;for(let i=0;i<14;i++)s+=t.length;s",
        r"let t='a'+'\udfff',k='len'+'gth',s=0;for(let i=0;i<21;i++)s+=t[k];s",
        "let hits=0,k={toString(){hits++;return 'length'}};let n='ab'[k];hits*40+n",
        "let t='a',s=0;for(let i=0;i<21;i++){if(i===14)t={get length(){return 4}};s+=t.length}s",
        "let t='',s=0;for(let i=0;i<6;i++){t+='ab';s+=t.length}s",
    ] {
        check(src);
    }
}

#[test]
fn primitive_method_reads_revalidate_prototype_and_receiver() {
    for src in [
        "let s='abc',n=0;String.prototype.f=1;for(let i=0;i<28;i++){if(i===14)String.prototype.f=2;n+=s.f}n",
        "let s='abc';String.prototype.f=1;let n=s.f;Object.defineProperty(String.prototype,'f',{get(){'use strict';return this===s?41:0}});n+s.f",
        "String.prototype[0]='x';'a'[0]==='a'&&''[0]==='x'?42:0",
        "let s='*';s.charCodeAt(0);String.prototype.charCodeAt=()=>21;s.charCodeAt(0)*2",
        "Object.prototype.f=42;String.prototype.f=1;let s='a';s.f;delete String.prototype.f;s.f",
    ] {
        check(src);
    }
}
