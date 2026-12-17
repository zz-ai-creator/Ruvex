#[path = "support/stepped.rs"]
mod stepped;
use stepped::check;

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
        "let k=0;let a={get valueOf(){k++;return function(){k++;return 128578}}};String.fromCodePoint(a).length===2&&k+40",
        "let i=0;try{String.fromCodePoint(-1,{valueOf(){i++;return 0}})}catch(e){e instanceof RangeError&&i+42}",
        "let i=0;try{String.fromCharCode({valueOf(){i++;throw 41}},42)}catch(e){i+e}",
    ] {
        check(s);
    }
}
