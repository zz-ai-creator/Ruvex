#[path = "support/stepped.rs"]
mod stepped;
#[test]
fn script_global_object() {
    for src in [
        "this===globalThis&&this.globalThis===this&&42",
        "var abc=40;globalThis.abc+=2;abc",
        "var a=40;function f(){a+=2;return globalThis.a}f()",
        "let x=2;const y=1;globalThis.x=40;!('y' in globalThis)&&x+globalThis.x",
        "globalThis.zz=40;zz+=2;this.zz",
        "globalThis.zz=42;delete globalThis.zz;typeof zz==='undefined'&&42",
        "var x=42;let d=Object.getOwnPropertyDescriptor(this,'x');d.enumerable&&!d.configurable&&d.writable&&d.value",
        "let d=Object.getOwnPropertyDescriptor(this,'DisposableStack');!d.enumerable&&d.configurable&&d.writable&&this.DisposableStack===DisposableStack&&42",
        "this.Promise===Promise&&this.Math===Math&&Object.hasOwn(globalThis,'JSON')&&42",
        "let g=globalThis;g.globalThis=42;globalThis",
        "let n=0;try{(function(){'use strict';globalThis.Infinity=0})()}catch(e){if(e instanceof TypeError)n=42}n",
        "var x=42;!(delete this.x)&&this.x",
        "let hidden=42;!Object.hasOwn(this,'hidden')&&hidden",
        "this.Array=42;Array",
        "let x=globalThis; x.hasOwnProperty('NaN')&&!x.propertyIsEnumerable('undefined')&&42",
    ] {
        stepped::check(src)
    }
}

#[test]
fn uri_conversions() {
    for src in [
        "decodeURI('%2f%3F')==='%2f%3F'&&decodeURIComponent('%2f%3F')==='/?'&&42",
        "escape('\\uD800')==='%uD800'&&unescape('%uD800')==='\\uD800'&&42",
        "let n=0;for(let s of ['%','%C0%80','%ED%A0%80','%F0%90']){try{decodeURI(s)}catch(e){if(e instanceof URIError)n++}}n===4&&42",
        "let n=0;try{encodeURIComponent('\\uDC00')}catch(e){if(e instanceof URIError)n=42}n",
        "let n=0;encodeURI({toString(){n++;return '\\uD83D\\uDE00/'}})==='%F0%9F%98%80/'&&n===1&&42",
    ] {
        stepped::check(src)
    }
}

#[test]
fn strict_assignment_reference_order() {
    for src in [
        "'use strict';let n=0;try{missing=(this.missing=42)}catch(e){if(e instanceof ReferenceError)n=this.missing}n",
        "'use strict';let n=0;try{missing=(()=>{throw 42})()}catch(e){n=e}n",
        "'use strict';this.present=undefined;present=42;present",
        "'use strict';let n=0;try{later=(n=42)}catch(e){if(!(e instanceof ReferenceError))n=0}let later;n",
        "'use strict';var x; x=function(){};x.name==='x'&&42",
    ] {
        stepped::check(src)
    }
}

#[test]
fn delete_lazy_bindings() {
    for src in [
        "let f=encodeURI;delete this.encodeURI;typeof encodeURI==='undefined'&&!('encodeURI' in this)&&f('a')==='a'&&42",
        "delete this.decodeURI;decodeURI=42;this.propertyIsEnumerable('decodeURI')&&this.decodeURI",
        "'use strict';delete this.Array;let n=0;try{Array=(this.Array=42)}catch(e){if(e instanceof ReferenceError)n=Array}n",
        "let g=globalThis;delete g.globalThis;g.globalThis=42;globalThis",
        "delete this.Math;let n=0;try{Math}catch(e){if(e instanceof ReferenceError)n=42}n",
        "let g=this;delete g.escape;g.escape=42;delete g.escape;!Object.hasOwn(g,'escape')&&42",
    ] {
        stepped::check(src)
    }
}

#[test]
fn numeric_prefixes() {
    for src in [
        "parseFloat===Number.parseFloat&&parseInt===Number.parseInt&&42",
        "let f=parseInt;parseInt=1;Number.parseInt===f&&f('0x2a')",
        "let f=Number.parseFloat;delete Number.parseFloat;f===parseFloat&&parseFloat('42.0e+foo')",
        "Object.is(parseInt('-0x0'),-0)&&Object.is(parseFloat('-.0'),-0)&&42",
        "parseInt('  +101010zz',4294967298)",
        "parseInt('16',36)",
        "Number.isNaN(parseInt('0x'))&&Number.isNaN(parseInt('42',37))&&Number.isNaN(parseFloat('.e1'))&&42",
        "parseFloat('4.2e+1foo')",
        "parseFloat('Infinity!')===Infinity&&parseFloat('0xff')===0&&42",
        "let a='';let n=parseInt({toString(){a+='s';return '52'}},{valueOf(){a+='r';return 8}});a==='sr'&&n",
        "let n=0;try{parseInt(Symbol(),{valueOf(){n=1;return 2}})}catch(e){if(e instanceof TypeError&&n===0)n=42}n",
        "parseInt('20000000000003',16)===9007199254740996&&parseInt('9007199254740993')===9007199254740992&&42",
        "parseInt('1'+'0'.repeat(1024),2)===Infinity&&parseFloat('0'.repeat(100)+'42.0!')",
    ] {
        stepped::check(src)
    }
}
