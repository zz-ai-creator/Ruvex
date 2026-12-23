use ruvex_engine::{Value, evaluate_script};

#[test]
fn regexp_literals() {
    for src in [
        "let r=/x/g,n=0;Object.defineProperty(r,'exec',{get(){n++;return n===1?RegExp.prototype.exec:()=>null}});'xx'.replace(r,'y')==='yx'&&n===2",
        "let r=/a/g;r.exec=function(){throw 42};let x=0;try{'a'.replace(r,'b')}catch(e){x=e}x===42",
        "let f=function(m,i,s){'use strict';return this===undefined&&arguments.length===3&&s==='abc'?i:'bad'};'abc'.replace(/./g,f)==='012'",
        "let f=new Proxy(()=>0,{apply(t,v,a){return v===undefined?a[1]:'bad'}});'abc'.replace(/./g,f)==='012'",
        "let r=/x/ymig; r.flags==='gimy'",
        "let r=/a/g,n=0;Object.defineProperty(r,'hasIndices',{configurable:true,get(){delete this.hasIndices;n++;return true}});r.flags==='dg'&&n===1",
        "let r=/a/g;Object.defineProperty(RegExp.prototype,'global',{get(){return false}});r.flags===''",
        "let r=/a/g;Object.defineProperty(r,'unicode',{get(){throw 42}});let x=0;try{r.flags}catch(e){x=e}x===42",
        "let r=/a/dgimsuy;r.hasIndices&&r.global&&r.ignoreCase&&r.multiline&&r.dotAll&&r.unicode&&!r.unicodeSets&&r.sticky",
        "let r=/a/g;Object.defineProperty(r,'global',{value:false});r.flags===''",
        "let g=Object.getOwnPropertyDescriptor(Object.getPrototypeOf(/x/),'flags').get;g.call({sticky:1,global:true})==='gy'",
        "let r=/a/yg;r.source==='a'&&r.flags==='gy'&&r.toString()==='/a/gy'",
        "let ok=false;try{'abc'.includes(/a/)}catch(e){ok=e instanceof TypeError}ok",
        "let r=/a/;r[Symbol.match]=false;'/a/'.includes(r)",
        "let r=/a/;r.exec=()=>null;!r.test('a')",
        "let r=/a/;r.exec=function(s){return this===r&&s==='12'?{}:null};r.test(12)",
        "let r=/a/;r.exec=()=>1;let ok=false;try{r.test('x')}catch(e){ok=e instanceof TypeError}ok",
        "let r=/a/;let o={exec(s){return {}}};r.test.call(o,'x')",
        "function f(){return /x/g} let r=f();r.lastIndex=7;f()!==r&&f().lastIndex===0",
        "let r=/a/g;r.test('aab')&&r.lastIndex===1&&r.test('aab')&&r.lastIndex===2&&!r.test('aab')&&r.lastIndex===0",
        "let r=/b/y;r.lastIndex=1;r.test('ab')&&r.lastIndex===2",
        "let r=/b/;r.lastIndex=10;r.test('ab')&&r.lastIndex===10",
        "let r=/a+/g;let m=r.exec('baa');m.index===1&&m.input==='baa'&&m[0]==='aa'&&m.length===1&&m.groups===undefined&&r.lastIndex===3&&r.exec('baa')===null&&r.lastIndex===0",
        "let d=Object.getOwnPropertyDescriptor(/x/,'lastIndex');d.writable&&!d.enumerable&&!d.configurable",
        "let r=/x/g;Object.freeze(r);let ok=false;try{r.test('x')}catch(e){ok=e instanceof TypeError}ok",
        "let r=/./gu;r.test('🚀')&&r.lastIndex===2",
        r"/^(a|b)+\d$/.test('aab3')",
    ] {
        assert_eq!(
            evaluate_script(src, 100000, 8192),
            Ok(Value::Boolean(true)),
            "{src}"
        );
    }
}

#[test]
fn numbered_captures() {
    for src in [
        "let m=/(a(b)?)+/d.exec('aba');m.length===3&&m[1]==='a'&&m[2]===undefined&&2 in m&&m.indices[2]===undefined&&2 in m.indices&&m.indices[1][0]===2",
        "let m=/(a|ab)(c)/d.exec('zabc');m[1]==='ab'&&m[2]==='c'&&m.indices[0][0]===1&&m.indices[2][1]===4",
        "let m=/(a)?()/d.exec('');m[1]===undefined&&m[2]===''&&m.indices[2][0]===m.indices[2][1]&&'groups' in m.indices",
        "let r=/(🚀)(.)/dgu;let m=r.exec('🚀!');m[1]==='🚀'&&m.indices[1][1]===2&&m.indices[2][0]===2&&r.lastIndex===3",
        "let m=/(?:a(b)|(c))+/d.exec('abc');m[1]===undefined&&m[2]==='c'&&m.indices[2][1]===3",
        "let m=/(a+?)(a*)/.exec('aaa');m[1]==='a'&&m[2]==='aa'&&!('indices' in m)",
        "let r=/(a)|(b)/dg;let x=r.exec('ab');let y=r.exec('ab');x[1]==='a'&&y[1]===undefined&&y[2]==='b'&&x.indices!==y.indices",
        "let m=/a/d.exec('a');m.indices.length===1&&m.indices[0][0]===0&&m.indices[0][1]===1",
    ] {
        assert_eq!(
            evaluate_script(src, 100000, 8192),
            Ok(Value::Boolean(true)),
            "{src}"
        );
    }
}

#[test]
fn named_captures() {
    for src in [
        "let m=/(?<head>a)(b)(?<tail>c)?/d.exec('ab');m.groups.head==='a'&&m.groups.tail===undefined&&'tail' in m.groups&&m.indices.groups.head===m.indices[1]&&m.indices.groups.tail===undefined",
        "let m=/(?<__proto__>x)(?<constructor>y)/d.exec('xy');Object.getPrototypeOf(m.groups)===null&&Object.getPrototypeOf(m.indices.groups)===null&&m.groups.__proto__==='x'&&m.groups.constructor==='y'",
        "let m=/(?<x>a)|(?<y>b)(?<x>c)/d.exec('bc');m.groups.x==='c'&&m.indices.groups.x===m.indices[3]&&Object.keys(m.groups).join()==='x,y'",
        "let m=/(?<x>a)|(?<x>b)/d.exec('a');m.groups.x==='a'&&m.indices.groups.x===m.indices[1]",
        r"let m=/(?<\u0061>a)(?<\uD801\uDC00>b)/u.exec('ab');m.groups.a==='a'&&m.groups['𐐀']==='b'",
        "let r=/(?<x>a)?/g;let a=r.exec('a');let b=r.exec('a');a.groups.x==='a'&&b.groups.x===undefined&&a.groups!==b.groups",
        "let m=/(?:(?<x>a)|(?<y>b))+/d.exec('ab');m.groups.x===undefined&&m.groups.y==='b'&&m.indices.groups.y[0]===1",
    ] {
        assert_eq!(
            evaluate_script(src, 100000, 8192),
            Ok(Value::Boolean(true)),
            "{src}"
        );
    }
}

#[test]
fn backreferences() {
    for src in [
        r"/^(a|ab)\1$/.test('abab')&&!/^(a|ab)\1$/.test('aba')",
        r"let m=/^(a+)\1$/d.exec('aaaa');m[1]==='aa'&&m.indices[1][1]===2",
        r"/^\1(a)$/.test('a')&&/^(a\1)$/.test('a')",
        r"/^\k<x>(?<x>a)$/u.test('a')",
        r"/^(?:(?<x>a)|(?<x>b))\k<x>$/.test('bb')",
        r"/^(?:(a)|(b))+\1$/.test('ab')",
        r"let r=/(?<\u0061>🚀)\k<a>/dgu;let m=r.exec('!🚀🚀');m.index===1&&r.lastIndex===5&&m.indices.groups.a[1]===3",
        r"/^(a)?\1*$/.test('')&&/^(a)?\1*$/.test('aaaa')",
        r"let m=/^(a(b)?)+\2$/d.exec('aba');m[2]===undefined&&m.indices[2]===undefined",
        r"/^(a)(b)(c)(d)(e)(f)(g)(h)(i)(j)\10$/.test('abcdefghijj')",
    ] {
        assert_eq!(
            evaluate_script(src, 100000, 8192),
            Ok(Value::Boolean(true)),
            "{src}"
        );
    }
}

#[test]
fn lookahead() {
    for src in [
        r"!/(.)x\1/u.test('\uD834x\uD834\uDC00') && /(.)x\1/.test('\uD834x\uD834\uDC00')",
        r"let m=/(?=(a+))a*b\1/d.exec('baabac');m.index===2&&m[0]==='aba'&&m[1]==='a'&&m.indices[1][0]===2",
        r"let m=/(?!a(b))a\1/d.exec('ac');m[0]==='a'&&m[1]===undefined&&m.indices[1]===undefined",
        r"let r=/(?<x>a)(?=\k<x>)/g;r.test('baa')&&r.lastIndex===2",
        r"let m=/(?=(?<x>ab))a/d.exec('abc');m.indices.groups.x[1]===2&&m[0]==='a'",
        r"/^(?!(?!a))a$/.test('a')&&!/^(?!(?!a))a$/.test('b')",
        r"let m=/(?:(?=(a))b|a)/d.exec('a');m[1]===undefined",
        r"let r=/(?=a)/g;r.test('ba')&&r.lastIndex===1",
        r"let m=/(?=(a|aa))\1b/.exec('aab');m.index===1&&m[0]==='ab'",
    ] {
        assert_eq!(
            evaluate_script(src, 100000, 8192),
            Ok(Value::Boolean(true)),
            "{src}"
        );
    }
}

#[test]
fn lookbehind() {
    for src in [
        r"let m=/(?<=([ab]+)([bc]+))$/d.exec('abc');m[1]==='a'&&m[2]==='bc'&&m.indices[2][0]===1",
        r"let r=/(?<=a(?=b))b/g;r.test('ab')&&r.lastIndex===2",
        r"let m=/(?<=(a|ba))x/.exec('bax');m[1]==='a'",
        r"let m=/(?<!(a))b/d.exec('cb');m.indices[1]===undefined&&!/(?<!a)b/.test('ab')",
        r"let m=/(?<=\k<x>(?<x>.))b/du.exec('🚀🚀b');m.index===4&&m.indices.groups.x[0]===2",
        r"!/(?<=\1(a))b/.test('ab')&&/(?<=(a)\1)b/.test('ab')",
        r"let m=/(?:(?<=(a))c|b)/.exec('ab');m[1]===undefined",
        r"/(?<=🚀+)b/.test('🚀\uDE80b')&&!/(?<=🚀+)b/u.test('🚀\uDE80b')",
        r"let m=/(?<=^([ab])+)c/.exec('ababc');m[1]==='a'",
    ] {
        assert_eq!(
            evaluate_script(src, 100000, 8192),
            Ok(Value::Boolean(true)),
            "{src}"
        );
    }
}

#[test]
fn counted_captures() {
    for src in [
        r"let m=/^(a?){2,4}/d.exec('a');m[1]===''&&m.indices[1][0]===1",
        r"let m=/(?:(a)|(b)){2}/d.exec('ab');m[1]===undefined&&m[2]==='b'&&m.indices[2][0]===1",
        r"let m=/(?<=(a{1,2})(a{1,3}))b/.exec('aaaab');m[1]==='a'&&m[2]==='aaa'",
        r"let m=/(a){0,2}a\1/.exec('aa');m[0]==='a'&&m[1]===undefined",
        r"let m=/((a){1,2}){2,3}?b/.exec('aaab');m[1]==='a'&&m[2]==='a'",
        r"let m=/(?=a){2}a/.exec('ab');m[0]==='a'",
    ] {
        assert_eq!(
            evaluate_script(src, 100000, 8192),
            Ok(Value::Boolean(true)),
            "{src}"
        );
    }
}

#[test]
fn string_match() {
    for src in [
        r"Object.defineProperty(String.prototype,Symbol.match,{get(){throw 1}});'subject'.match('sub').index===0",
        r"Object.defineProperty(Number.prototype,Symbol.match,{get(){throw 1}});'a42'.match(42).index===1",
        r"let i=0;let r={get flags(){return {toString(){i++;return 'g'}}},exec(){return i++===1?{0:{toString(){return 'a'}}}:null}};let m=/a/[Symbol.match].call(r,'a');m[0]==='a'&&i===3",
        r"/\xa/.test('xa')&&/\u/.test('u')&&/[\x]/.test('x')",
        r"/^\u{1F680}$/u.test('🚀')&&/^\uD83D\uDE80+$/u.test('🚀🚀')",
        r"let x=0;let r={get flags(){return 'gu'},set lastIndex(n){x=x*10+n},get lastIndex(){return 0},exec(){return x===0?{0:''}:null}};let m=/a/[Symbol.match].call(r,'🚀');m.length===1&&x===2",
        r"let x='';let r={get [Symbol.match](){x+='a';return function(v){return v===s}}};let s={toString(){x+='b'}};String.prototype.match.call(s,r)&&x==='a'",
        r"let r=/a/g;Object.defineProperty(r,'lastIndex',{writable:false});let ok=false;try{'a'.match(r)}catch(e){ok=e instanceof TypeError}ok",
        r"let m='abc'.match(/(?<x>a)(b)/d);m.index===0&&m.groups.x==='a'&&m.indices[2][1]===2",
        r"let r=/a/g;r.lastIndex=2;let m='aba'.match(r);m.length===2&&m[1]==='a'&&r.lastIndex===0",
        r"let r=/(?:)/gu;'🚀b'.match(r).length===3&&r.lastIndex===0",
        r"'🚀b'.match(/(?:)/g).length===4",
        r"'abc'.match(/z/g)===null&&'abc'.match()[0]===''",
        r"'abc'.match('(b)')[1]==='b'",
        r"let x={};let p={[Symbol.match](s){return s===x&&this===p}};String.prototype.match.call(x,p)",
        r"let r=/a/;r.exec=()=>({a:1});'abc'.match(r).a===1",
        r"let r=/b/;r.exec=null;'ab'.match(r).index===1",
        r"let i=0;let obj={flags:'gu',exec(){return ++i===1?{0:''}:null}};let m=/a/[Symbol.match].call(obj,'🚀');m.length===1&&obj.lastIndex===2",
        r"let r=/a/g;r.exec=()=>3;let ok=false;try{'a'.match(r)}catch(e){ok=e instanceof TypeError}ok",
        r"let r=/a/g;let m='aaa'.match(r);m[0]==='a'&&m.length===3",
    ] {
        assert_eq!(
            evaluate_script(src, 100000, 8192),
            Ok(Value::Boolean(true)),
            "{src}"
        );
    }
}

#[test]
fn construct_regexp() {
    for src in [
        r"let n=0;for(let f of ['u','v'])for(let p of ['\\a','\\01','[\\c0]','[\\d-z]','\\'+'\n'])try{RegExp(p,f)}catch(e){if(e instanceof SyntaxError)n++}n===10",
        r"RegExp('[\\d-z]').test('-')&&RegExp('[a-\\s]').test(' ')",
        r"RegExp('\\a').test('a')&&RegExp('[\\-]','u').test('-')&&RegExp('\n','u').test('\n')",
        r"let s='\ud800';let r=RegExp(s,'u');r.source===s&&r.test(s)&&!r.test('😀')",
        r"let s='\udfff';RegExp('['+s+']').test(s)&&RegExp(s,'v').test(s)",
        r"let s='\ud800';RegExp('\\'+s).test(s)&&RegExp('\\\\'+s,'u').test('\\'+s)",
        r"let n=0;for(let f of ['','u','v'])try{RegExp('(?<a\ud800>x)',f)}catch(e){if(e instanceof SyntaxError)n++}n===3",
        r"let ok=false;try{RegExp('\\'+'\ud800','u')}catch(e){ok=e instanceof SyntaxError}ok",
        r"let r=RegExp('b{9007199254740991}','u');!r.test('b')",
        r"let ok=false;try{RegExp('b{9007199254740991,9007199254740990}')}catch(e){ok=e instanceof SyntaxError}ok",
        r"let r=RegExp.escape('a+b-c/ d');r==='\\x61\\+b\\x2dc\\/\\x20d'&&new RegExp(r).test('a+b-c/ d')",
        r"RegExp.escape('\uD800🚀\n')==='\\ud800🚀\\n'",
        r"class R extends RegExp{};let r=new R('a');r instanceof R&&r instanceof RegExp&&r.test('a')",
        r"RegExp.prototype[Symbol.match]=function(s){return this.source==='ab'&&s==='a'};'a'.match('ab')",
        r"let r=new RegExp('a+','gd');r.flags==='dg'&&r.exec('baa').indices[0][1]===3&&r.lastIndex===3",
        r"let r=/b/g;r.lastIndex=2;let t=new RegExp(r);t!==r&&RegExp(r)===r&&t.lastIndex===0&&r.lastIndex===2",
        r"let a=RegExp('a','g');let b=new RegExp(a,'y');a.test('ba')&&!b.test('ba')&&b.sticky&&!b.global",
        r"let r=RegExp('a/b\n');r.source==='a\\/b\\n'&&r.test('a/b\n')",
        r"let r=RegExp();r.source==='(?:)'&&r.test('')&&r instanceof RegExp",
        r"let r=RegExp('(?<x>b)');r.exec('ab').groups.x==='b'",
        r"let ok=false;try{new RegExp('x','gg')}catch(e){ok=e instanceof SyntaxError}ok",
        r"let ok=false;try{RegExp('(')}catch(e){ok=e instanceof SyntaxError}ok",
        r"let a=RegExp('a'),b=RegExp('b');a.test('a')&&b.test('b')&&!a.test('b')&&!b.test('a')",
        r"let t='';let x={[Symbol.match]:true,get source(){t+='s';return {toString(){t+='S';return 'a'}}},get flags(){t+='f';return {toString(){t+='F';return 'g'}}}};let r=RegExp(x);t==='sfSF'&&r.global&&r.test('a')",
        r"let r=new RegExp('abc');r[Symbol.match]=false;RegExp(r)!==r",
        r"RegExp.prototype[Symbol.match].call(/a/g,'aba').length===2",
    ] {
        assert_eq!(
            evaluate_script(src, 100000, 8192),
            Ok(Value::Boolean(true)),
            "{src}"
        );
    }
}

#[test]
fn dynamic_source_survives_collection() {
    use ruvex_engine::{Progress, Task, compile_script};
    let p=compile_script(r"let a=RegExp('ab'+'c','g');let b=new RegExp(a);a=null;let x={toString(){return 'abc'}};b.test(x)&&b.lastIndex===3&&b.source==='abc'").unwrap();
    for reuse in [true, false] {
        let mut task = Task::start(&p, 8192).unwrap();
        task.set_text_reuse(reuse);
        let mut done = false;
        for _ in 0..512 {
            task.collect().unwrap();
            match task.resume(&mut 1) {
                Progress::Paused => continue,
                Progress::Done(Value::Boolean(true)) => {
                    done = true;
                    break;
                }
                other => panic!("{other:?}"),
            }
        }
        assert!(done);
    }
}

#[test]
fn legacy_statics() {
    for src in [
        r"let r=/(b)(c)/;r.test('abcd')&&!r.test('xx')&&RegExp.input==='abcd'&&RegExp.lastMatch==='bc'&&RegExp.$1==='b'&&RegExp.$2==='c'&&RegExp.lastParen==='c'&&RegExp.leftContext==='a'&&RegExp.rightContext==='d'",
        r"RegExp.$1===''&&RegExp.$_===''",
        r"/(a)/.exec('a');RegExp.input=42;RegExp.$_==='42'&&RegExp.$1==='a'",
        r"/(a)/.test('a');/b/.test('b');RegExp.$1===''&&RegExp['$&']==='b'&&RegExp['$+']===''",
        r"let f=Object.getOwnPropertyDescriptor(RegExp,'$1').get;Object.defineProperty(f,'name',{value:'x'});/(a)/.test('a');f.call(RegExp)==='a'",
        r"let ok=false;class R extends RegExp{};try{R.input}catch(e){ok=e instanceof TypeError}ok",
    ] {
        assert_eq!(
            evaluate_script(src, 100000, 8192),
            Ok(Value::Boolean(true)),
            "{src}"
        );
    }
}
#[test]
fn legacy_dynamic_subject_survives_collection() {
    use ruvex_engine::{Progress, Task, compile_script};
    let p=compile_script(r"let s='start'+'abcd';/(a)(b)/.test(s);s=null;RegExp.input='new'+'er';RegExp.$1==='a'&&RegExp.input==='newer'&&RegExp.rightContext==='cd'").unwrap();
    let mut task = Task::start(&p, 8192).unwrap();
    for _ in 0..512 {
        task.collect().unwrap();
        match task.resume(&mut 1) {
            Progress::Paused => continue,
            Progress::Done(Value::Boolean(true)) => return,
            other => panic!("{other:?}"),
        }
    }
    panic!("no completion");
}

#[test]
fn ignore_case() {
    for src in [
        r"/[a-z]/iu.test('K')&&!/[a-z]/i.test('K')",
        r"/^\b\w+\b$/iu.test('ſK')&&!/\w/i.test('ſ')&&!/\W/iu.test('ſ')",
        r"/[Σ]/i.test('ς')&&/σ/iu.test('ς')&&/µ/i.test('Μ')",
        r"/ß/iu.test('ẞ')&&!/ß/i.test('ẞ')&&!/ß/iu.test('ss')",
        r"!/i/iu.test('İ')&&!/I/i.test('ı')&&!/ﬃ/iu.test('ffi')",
        r"/^(?<a>𐐀)\k<a>$/iu.test('𐐀𐐨')&&!/𐐀/i.test('𐐨')",
        r"let m=/(?<=\1(.))/idu.exec('Σς');m.index===2&&m[1]==='ς'&&m.indices[1][0]===1",
        r"let r=RegExp('k','igy');r.test('K')&&r.lastIndex===1&&!r.test('kK')&&r.lastIndex===0",
        r"/^[^a-z]+$/i.test('ſK')&&!/^[^a-z]+$/iu.test('ſK')",
        r"/\uD801\uDC00/iu.test('𐐨')&&/\uD800/iu.test('\uD800')",
    ] {
        assert_eq!(
            evaluate_script(src, 100000, 8192),
            Ok(Value::Boolean(true)),
            "{src}"
        );
    }
}

#[test]
fn unicode_property_escapes() {
    for src in [
        r"/^\p{L}+\p{Decimal_Number}$/u.test('Ab猫١')",
        r"/^\p{General_Category=Letter}$/u.test('𐐨')&&!/\p{gc=L}/u.test('🚀')",
        r"/^\p{scx=Hira}$/u.test('ー')&&!/\p{Script=Hiragana}/u.test('ー')",
        r"/\p{Script_Extensions=Katakana}/u.test('ー')&&/\p{sc=Grek}/u.test('Σ')",
        r"/^\p{Extended_Pictographic}$/u.test('🚀')&&/[\p{Emoji}]/u.test('🚀')",
        r"/\p{Lowercase_Letter}/iu.test('A')&&/\P{Lowercase_Letter}/iu.test('a')&&!/[^\p{Lowercase_Letter}]/iu.test('a')",
        r"/\p{Cs}/u.test('\ud800')&&!/\p{Cs}/u.test('🚀')",
        r"/\p{Unassigned}/u.test('\u0378')&&!/\p{Assigned}/u.test('\u0378')",
        r"let m=/(?<=\p{Script=Han})(\P{ASCII}+)/du.exec('中🚀');m.indices[1][0]===1&&m.indices[1][1]===3",
        r"let r=new RegExp('\\p{Lu}','iu');r.test('ς')",
        r"let ok=false;try{RegExp('\\p{gc=Emoji}','u')}catch(e){ok=e instanceof SyntaxError}ok",
        r"let a='';let x={get source(){a+='s';return {toString(){a+='S';return 'b'}}},get flags(){a+='f';return 'ig'}};RegExp.prototype.toString.call(x)==='/b/ig'&&a==='sSf'",
    ] {
        assert_eq!(
            evaluate_script(src, 100000, 8192),
            Ok(Value::Boolean(true)),
            "{src}"
        );
    }
}

#[test]
fn unicode_sets() {
    for src in [
        r"let r=/[[a-z]--[a-k]]+/iv;r.unicodeSets&&!r.unicode&&r.test('Z')&&!r.test('K')",
        r"/^[\p{Letter}&&\p{ASCII}]+$/v.test('Ax')&&!/^[\p{Letter}&&\p{ASCII}]+$/v.test('Σx')",
        r"/[\p{scx=Hira}--\p{sc=Hira}]/v.test('ー')",
        r"/\P{Lowercase_Letter}/iu.test('a')&&!/\P{Lowercase_Letter}/iv.test('a')",
        r"/[^\p{Lowercase_Letter}]/iv.test('1')&&!/[\P{Lowercase_Letter}]/iv.test('A')",
        r"/[[[a-z]--a]--b]/v.test('c')&&!/[[[a-z]--a]--b]/v.test('b')",
        r"/[\-\&\!]/v.test('!')&&/[\-\&\!]/v.test('&')&&/[\-\&\!]/v.test('-')",
        r"let r=/(?<=([a-z]))[\p{L}&&\p{ASCII}]\1/ivd;let m=r.exec('AbA');m[1]==='A'&&m.indices[0][0]===1",
        r"let m='🚀'.match(/[^]/vg);m.length===1&&m[0]==='🚀'",
        r"!/[]/v.test('a')&&/[[^]--a]/v.test('b')",
    ] {
        assert_eq!(
            evaluate_script(src, 100000, 8192),
            Ok(Value::Boolean(true)),
            "{src}"
        );
    }
}

#[path = "support/stepped.rs"]
mod stepped;

#[test]
fn recompile_keeps_identity_and_orders_observable_updates() {
    for src in [
        r#"let r=/x/g;r.lastIndex=4;let s=r.compile('a','i');s===r&&r.lastIndex===0&&r.test('A')&&42"#,
        r#"let r=/x/g;r.lastIndex=4;try{r.compile('[')}catch(e){if(!(e instanceof SyntaxError))throw e};r.source==='x'&&r.lastIndex===4&&42"#,
        r#"let r=/x/;Object.defineProperty(r,'lastIndex',{value:5,writable:false});try{r.compile('z');throw 1}catch(e){if(!(e instanceof TypeError))throw e};r.lastIndex===5&&r.source==='z'&&42"#,
        r#"let r=/x/,s=/y/i;s[Symbol.match]=false;r.compile(s);s.compile('a');r.test('Y')&&s.test('a')&&42"#,
        r#"let r=/x/,s=new RegExp('a','i');r.compile(s);s.compile('z');r.test('A')&&42"#,
        r#"let r=/x/,log='';r.compile({toString(){log+='p';return 'a'}},{toString(){log+='f';return 'g'}});log==='pf'&&r.global&&r.test('a')&&42"#,
        r#"let r=new RegExp('x'),t=new Proxy(function(){},{get(o,k){if(k==='prototype'){r.compile('b');return RegExp.prototype}return o[k]}});let s=Reflect.construct(RegExp,[r],t);s.source==='x'&&r.source==='b'&&42"#,
        r#"class D extends RegExp{}let d=new D('x'),r=/a/;Object.setPrototypeOf(d,RegExp.prototype);try{d.compile('y');throw 1}catch(e){if(!(e instanceof TypeError))throw e};r.compile(d);r.test('x')&&42"#,
    ] {
        stepped::check(src);
    }
}

#[test]
fn repeated_captures_preserve_prior_results_and_update_statics() {
    let src = r#"
        let r = /(?<left>a)|(?<right>b)/d;
        let first = r.exec("a");
        let second = r.exec("xb");
        let miss = r.test("x");
        let saved = !miss && RegExp.$1 === "" && RegExp.$2 === "b";
        saved && r.test("a") && RegExp.$1 === "a" && RegExp.$2 === "" &&
        first.groups.left === "a" && first.groups.right === undefined &&
        first.indices.groups.left[0] === 0 && first.indices.groups.right === undefined &&
        second.groups.left === undefined && second.groups.right === "b" &&
        second.indices.groups.right[0] === 1 && second.indices.groups.right[1] === 2
    "#;
    assert_eq!(evaluate_script(src, 100000, 8192), Ok(Value::Boolean(true)));
}

#[test]
fn regexp_exec_and_test_observable_order() {
    for src in [
        "let r=/a/;r.exec({toString(){r.compile('b');return 'b'}})[0]==='b'",
        "let n=0,ok=false;try{RegExp.prototype.exec.call({},{toString(){n++;throw 42}})}catch(e){ok=e instanceof TypeError}ok&&n===0",
        "let n=0,ok=false;try{RegExp.prototype.exec.call(new Proxy(/a/,{}),{toString(){n++;return 'a'}})}catch(e){ok=e instanceof TypeError}ok&&n===0",
        "let s='',r={get exec(){s+='g';delete this.exec;return function(x){s+='c';return this===r&&x==='42'?{}:null}}};RegExp.prototype.test.call(r,{toString(){s+='s';return '42'}})&&s==='sgc'",
        "let n=0,r={get exec(){n++;throw 42}},ok=false;try{RegExp.prototype.test.call(r,{toString(){throw 23}})}catch(e){ok=e===23}ok&&n===0",
        "let r=/x/g;r.exec=0;r.test('ax')&&r.lastIndex===2",
        "let r={exec(){return false}},ok=false;try{RegExp.prototype.test.call(r,'x')}catch(e){ok=e instanceof TypeError}ok",
        "let r=/x/g,n=0;r.lastIndex={valueOf(){n++;return 1}};r.test('xx')&&n===1&&r.lastIndex===2",
    ] {
        assert_eq!(
            evaluate_script(src, 100000, 8192),
            Ok(Value::Boolean(true)),
            "{src}"
        );
    }
}

#[test]
fn last_index_conversion_survives_mutation_and_collection() {
    use ruvex_engine::{Progress, Task, compile_script};
    for src in [
        "let r=/a/g;r.lastIndex={valueOf(){r.lastIndex=7;return 1}};let m=r.exec('aa');m!==null&&m.index===1&&r.lastIndex===2",
        "let r=/a/g;r.lastIndex={valueOf(){r.lastIndex=0;return {}},toString(){return '1'}};r.test('aa')&&r.lastIndex===2",
        "let r=/a/y;r.lastIndex={get valueOf(){r.lastIndex={valueOf(){throw 123}};return function(){return this.n}},n:1};r.test('ba')&&r.lastIndex===2",
        "let r=/a/g;r.lastIndex={valueOf(){r.lastIndex=2;throw 42}};let ok=false;try{r.exec('aa')}catch(e){ok=e===42}ok&&r.lastIndex===2",
        "let r=/a/;r.lastIndex={valueOf(){r.lastIndex=7;return 9}};r.test('a')&&r.lastIndex===7",
        "let r=/./uy;r.lastIndex=1;let m=r.exec('🚀');m.index===0&&m[0]==='🚀'&&r.lastIndex===2",
        "let r=/./ug;r.lastIndex=Infinity;r.exec('🚀')===null&&r.lastIndex===0",
        "let r=/./y;r.lastIndex=1.9;let m=r.exec('🚀');m.index===1&&m[0].length===1&&r.lastIndex===2",
        "let r=/a/y;r.exec=null;r.lastIndex={valueOf(){r.lastIndex=0;return 1}};'aa'.replace(r,'b')==='ab'&&r.lastIndex===2",
        "let r=/a/y;r.exec=null;r.lastIndex={valueOf(){r.lastIndex=0;return 1}};'aa'.match(r).index===1&&r.lastIndex===2",
        "let r=/a/g;r.exec=null;let old={valueOf(){throw 42}};r.lastIndex=old;'ba'.search(r)===1&&r.lastIndex===old",
        "let r=/a/g;r.exec=null;'aaa'.replace(r,'b')==='bbb'&&r.lastIndex===0",
        "let r=/a/g;r.exec=null;'aaa'.match(r).length===3&&r.lastIndex===0",
    ] {
        let program = compile_script(src).unwrap();
        let mut task = Task::start(&program, 8192).unwrap();
        let mut remaining = 2048;
        loop {
            assert!(remaining > 0, "{src}");
            remaining -= 1;
            task.collect().unwrap();
            match task.resume(&mut 1) {
                Progress::Paused => continue,
                Progress::Done(Value::Boolean(true)) => break,
                other => panic!("{src}: {other:?}"),
            }
        }
    }
}
