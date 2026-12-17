"""Produce an image set once, then execute those exact bytes on each consumer."""
import argparse
import hashlib
import json
from pathlib import Path
import platform
import subprocess
import tempfile

CASES = {
    "symbol-species": ("let b=new ArrayBuffer(1),r;new Uint8Array(b)[0]=42;b.constructor={[Symbol.species]:function(n){return r=new ArrayBuffer(n+1)}};b.slice()===r&&r.byteLength===2&&new Uint8Array(r)[0]", "42"),
    "symbol-reentrant": ("let i=Array.prototype.values.call({get length(){if(!k++){i.next();return 1}return 0},0:42}),k=0;i.next().value", "42"),
    "symbol-property": ("let k=Symbol('key');let o={[k]:42};o[Object.getOwnPropertySymbols(o)[0]]", "42"),
    "symbol-registry": (r"let k=Symbol.for('\ud800');Symbol.keyFor(k)==='\ud800'&&42", "42"),
    "symbol-reference": ("let k=Symbol(),n=0,o={[k]:40},key={[Symbol.toPrimitive](){n++;return k}};o[key]++;o[k]+n", "42"),
    "symbol-callback": ("let o={get [Symbol.toPrimitive](){return function(h){return h==='number'?42:0}}};+o", "42"),
    "symbol-array-iterator": ("let v=[10,42].values();v.next();[...v][0]", "42"),
    "symbol-string-iterator": (r"let i='\ud83c\udf31'[Symbol.iterator]();i.next().value.length+40", "42"),
    "symbol-custom-iterator": ("let a={[Symbol.iterator](){return [40,2].values()}};function f(a,b){return a+b}f(...a)", "42"),
    "symbol-instance": ("let a={[Symbol.hasInstance](v){return v===1}};1 instanceof a&&42", "42"),
    "symbol-split": ("let a={[Symbol.split](v,n){return n}};'abc'.split(a,42)", "42"),
    "typed-set-shared": ("let a=new Uint8Array([4,2,0]);a.set(a.subarray(0,2),1);a[1]*10+a[2]", "42"),
    "typed-set-grow": ("let b=new ArrayBuffer(2,{maxByteLength:2}),a=new Uint8Array(b);a.set([{valueOf(){b.resize(0);return 1}},{valueOf(){b.resize(2);return 42}}]);a[1]", "42"),
    "typed-set-box": ("let a=new Uint8Array(2);a.set('42');a[0]*10+a[1]", "42"),
    "typed-set-long": ("let a=new Uint8Array(8200);a[7]=4;a[4103]=2;a.subarray(1).set(a.subarray(0,-1));a[8]*10+a[4104]", "42"),
    "typed-within-shared": ("let a=new Uint8Array([0,4,2]);a.copyWithin(0,1);a[0]*10+a[1]", "42"),
    "typed-within-long": ("let a=new Uint8Array(8200);a[4096]=4;a[8192]=2;a.copyWithin(0,1);a[4095]*10+a[8191]", "42"),
    "typed-within-shrink": ("let b=new ArrayBuffer(4,{maxByteLength:4});let a=new Uint8Array(b);a[1]=42;a.copyWithin(0,1,{valueOf(){b.resize(2);return 4}});a[0]", "42"),
    "indexed-length": ("new Uint8Array(42).length", "42"),
    "indexed-byte": ("let a=new Uint8Array(1);a[0]=-214;a[0]", "42"),
    "indexed-copy": ("let a=new Uint8Array([1,42]);new Uint8Array(a)[1]", "42"),
    "indexed-brand": ("let f=Object.getOwnPropertyDescriptor(Object.getPrototypeOf(Uint8Array.prototype),'length').get;f.call(new Uint8Array(42))", "42"),
    "indexed-negative-zero": ("let a=new Uint8Array([42]);a['-0']=0;a[-0]", "42"),
    "indexed-descriptor": ("let a=new Uint8Array(1);Object.defineProperty(a,'0',{value:42});a[0]", "42"),
    "indexed-offset": ("let b=new ArrayBuffer(3);new Uint8Array(b,1)[0]=42;new DataView(b).getUint8(1)", "42"),
    "indexed-growth": ("let b=new ArrayBuffer(0,{maxByteLength:1});let a=new Uint8Array(b);a[0]={valueOf(){b.resize(1);return 42}};a[0]", "42"),
    "indexed-hex": ("Uint8Array.fromHex('2a')[0]", "42"),
    "indexed-hex-form": ("new Uint8Array([42]).toHex()==='2a'&&42", "42"),
    "indexed-base64": ("Uint8Array.fromBase64('Kg==')[0]", "42"),
    "indexed-base64-form": ("new Uint8Array([42]).toBase64()==='Kg=='&&42", "42"),
    "indexed-hex-set": ("let a=new Uint8Array(1);a.setFromHex('2aff');a[0]", "42"),
    "indexed-base64-set": ("let a=new Uint8Array(3);a.setFromBase64('Kioq');a[1]", "42"),
    "indexed-prefix": ("let a=new Uint8Array(2);try{a.setFromHex('2Axy')}catch(e){e instanceof SyntaxError&&a[0]}", "42"),
    "indexed-strict": ("try{Uint8Array.fromBase64('Kh==',{lastChunkHandling:'strict'})}catch(e){e instanceof SyntaxError&&42}", "42"),
    "buffer-size": ("new ArrayBuffer(42).byteLength", "42"),
    "buffer-static": ("ArrayBuffer.isView(new DataView(new ArrayBuffer(2)))&&42", "42"),
    "buffer-offset": ("new DataView(new ArrayBuffer(43),1).byteLength", "42"),
    "buffer-typed": ("let v=new DataView(new ArrayBuffer(8));v.setInt8(1,-214);v.getUint8(1)", "42"),
    "buffer-signed": ("let v=new DataView(new ArrayBuffer(8));v.setUint16(1,65535);v.getInt16(1)+43", "42"),
    "buffer-order": ("let v=new DataView(new ArrayBuffer(8));v.setInt32(1,0x2a000000);v.getUint32(1,true)", "42"),
    "buffer-half": ("let v=new DataView(new ArrayBuffer(8));v.setFloat16(3,42.015625,true);v.getFloat16(3,true)", "42"),
    "buffer-single": ("let v=new DataView(new ArrayBuffer(8));v.setFloat32(1,-0);Object.is(v.getFloat32(1),-0)&&42", "42"),
    "buffer-double": ("let v=new DataView(new ArrayBuffer(9));v.setFloat64(1,42);v.getFloat64(1)", "42"),
    "buffer-large": ("let v=new DataView(new ArrayBuffer(9));v.setBigUint64(1,18446744073709551658n);v.getBigInt64(1)===42n&&42", "42"),
    "buffer-slice": ("let a=new ArrayBuffer(8);new DataView(a).setUint8(7,42);new DataView(a.slice(-1)).getUint8(0)", "42"),
    "buffer-transfer": ("let a=new ArrayBuffer(9);let b=a.transfer(42);a.detached&&b.byteLength", "42"),
    "buffer-fixed": ("let a=new ArrayBuffer(1,{maxByteLength:2});a.transferToFixedLength(42).byteLength", "42"),
    "buffer-grow": ("let a=new ArrayBuffer(0,{maxByteLength:42}),v=new DataView(a);a.resize(42);v.byteLength", "42"),
    "buffer-shrink": ("let a=new ArrayBuffer(2,{maxByteLength:2}),v=new DataView(a,1);a.resize(0);try{v.getInt8(0)}catch(e){e instanceof TypeError&&42}", "42"),
    "buffer-zero": ("let a=new ArrayBuffer(2,{maxByteLength:2}),v=new DataView(a);v.setInt16(0,3);a.resize(0);a.resize(2);42-v.getInt16(0)", "42"),
    "buffer-bounds": ("try{new DataView(new ArrayBuffer(2)).getFloat32(0)}catch(e){e instanceof RangeError&&42}", "42"),
    "buffer-brand": ("try{DataView.prototype.getUint8.call({},0)}catch(e){e instanceof TypeError&&42}", "42"),
    "math-extrema": ("Math.max(-4,Math.min(42,43))", "42"),
    "math-imul": ("Math.imul(4294967302,7)", "42"),
    "math-root": ("Math.sqrt(1764)", "42"),
    "math-pow": ("Math.pow(2,5)+Math.log2(1024)", "42"),
    "math-f16": ("Math.f16round(42.015625)", "42"),
    "math-signed": ("Object.is(Math.round(-0.5),-0)&&42", "42"),
    "math-hypot": ("Math.hypot(3,4)+37", "42"),
    "math-angle": ("Math.round(Math.sin(Math.PI/2)*42)", "42"),
    "math-conversion": ("isNaN('na')&&isFinite('42')&&42", "42"),
    "math-sum": ("Math.sumPrecise([1e300,42,-1e300])", "42"),
    "math-sum-cancel": ("Math.sumPrecise([1e308,1e308,42,-1e308,-1e308])", "42"),
    "math-sum-zero": ("Object.is(Math.sumPrecise([]),-0)&&42", "42"),
    "math-random": ("let v=Math.random();v>=0&&v<1&&42", "42"),
    "fold-accumulate": ("[40,,1,1].reduce((a,b)=>a+b)", "42"),
    "fold-backward": ("let a=Array(4294967295);a[2]=42;a.reduceRight((a,b)=>0)", "42"),
    "fold-boxed": ("Array.prototype.reduce.call('42',(x,y)=>10*x+ +y,0)", "42"),
    "fold-bound": ("[20,20].reduce(function(k,x,y){return k+x+y}.bind(null,2))", "42"),
    "fold-undefined": ("[42].reduce((x,y)=>x===undefined?y:0,undefined)", "42"),
    "fold-inherited": ("let a=[1,,40];a.reduceRight((x,y,i)=>{if(i===2)Array.prototype[1]=1;return x+y},0)", "42"),
    "fold-empty": ("let k=0;try{Array(2).reduce(()=>1)}catch(e){if(e instanceof TypeError)k=42}k", "42"),
    "fold-arguments": ("let a=[42,2];a.reduceRight(function(){return arguments[3]===a?arguments[1]:0})", "42"),
    "visit-for-each": ("let k=0;[20,,22].forEach(x=>k+=x);k", "42"),
    "visit-every": ("[42,,42].every(x=>x===42)&&42", "42"),
    "visit-some": ("Array.prototype.some.call({length:500001,500000:42},x=>x===42)&&42", "42"),
    "visit-find": ("[1,42,43].find(x=>x>10)", "42"),
    "visit-find-index": ("[0,,42].findIndex(x=>x===undefined)+41", "42"),
    "visit-find-last": ("[42,43,42].findLast(x=>x>0)", "42"),
    "visit-find-last-index": ("[0,42,42].findLastIndex(x=>x===42)+40", "42"),
    "visit-mutate": ("let a=[41,,0],k=0;a.forEach(x=>{k+=x;a[1]=1});k", "42"),
    "visit-throw": ("let k=0;try{[42,20].forEach(x=>{throw x})}catch(e){k=e}k", "42"),
    "enumeration-prototype": ("let s='';for(let k in {__proto__:{y:1,x:0},x:1})s+=k;s==='xy'&&42", "42"),
    "enumeration-shadow": ("let a=Object.create({x:3,y:1});Object.defineProperty(a,'x',{value:1});for(var k in a)k==='y'&&42", "42"),
    "enumeration-global": ("let s='';for(const k in this)s+=k;var last;s==='last'&&42", "42"),
    "enumeration-empty": ("let s='';for(var k in {'':0,x:0})s+=':'+k;s==='::x'&&42", "42"),
    "enumeration-string": (r"let s='';for(let k in '\ud83c\udf31')s+=k;s==='01'&&42", "42"),
    "enumeration-closures": ("let a=[];for(let k in {x:1,y:1})a.push(()=>k);a[0]()==='x'&&a[1]()==='y'&&42", "42"),
    "enumeration-continue": ("let n=0;for(var k in {x:0,y:1}){try{continue}finally{n+=21}}n", "42"),
    "enumeration-nested": ("let n=0;for(const k in {a:0,b:0})for(const j in {c:1})n+=21;n", "42"),
    "enumeration-order": ("let s='';for(var k in {x:1,9:0,3:1})s+=k;s==='39x'&&42", "42"),
    "enumeration-deletion": ("let n=0;let a={x:1,y:2};for(var k in a){n+=42;delete a.y}n", "42"),
    "enumeration-property": ("let a={};for(a.k in {z:1}){}a.k==='z'&&42", "42"),
    "enumeration-null": ("let n=42;for(let k in null)n--;n", "42"),
    "join-holes": ("[4,,2].join('-')==='4--2'&&42", "42"),
    "join-units": (r"['\ud83d','\ude00'].join('')==='\ud83d\ude00'&&42", "42"),
    "join-array-like": ("+Array.prototype.join.call({0:4,1:2,length:'2.8'},'')", "42"),
    "join-conversion": ("BigInt.asIntN([7],[42n])", "42n"),
    "join-inherited": ("let a=[4,,];Array.prototype[1]=2;+a.join('')", "42"),
    "join-order": ("let a=[4,0];+a.join({toString(){a[1]=2;return ''}})", "42"),
    "join-cycle": ("let a=[4,0,2];a[1]=a;+a.join('')", "42"),
    "join-nested": ("+[[4],[2]].join('')", "42"),
    "join-bind": ("let a=[4,2];a.join=a.join.bind(a,'');+a.toString()", "42"),
    "join-replace": ("let a=[42];a.join=function(){return this[0]+arguments.length};a.toString(99)", "42"),
    "join-recover": ("let a=[{toString(){a[0]=42;throw 1}}];try{+a}catch(e){}+a", "42"),
    "join-getter": ("let x={length:1,0:[42]};Object.defineProperty(x,'v',{get:Array.prototype.join});+x.v", "42"),
    "bigint-decimal": ("BigInt('18446744073709551616')", "18446744073709551616n"),
    "bigint-numeric": ("BigInt(18446744073709551616)===1n<<64n&&42", "42"),
    "bigint-radix": ("(-18446744073709551615n).toString(16)==='-ffffffffffffffff'&&42", "42"),
    "bigint-signed": ("BigInt.asIntN(65,1n<<64n)", "-18446744073709551616n"),
    "bigint-unsigned": ("BigInt.asUintN(65,-1n)", "36893488147419103231n"),
    "bigint-receiver": ("function f(){return Number(this.valueOf())}f.call(42n)", "42"),
    "bigint-brand": ("let a=Object(BigInt('42'));Object.setPrototypeOf(a,null);Number(BigInt.prototype.valueOf.call(a))", "42"),
    "bigint-order": ("let n=0;let a={valueOf(){n++;return 8}};let b={valueOf(){n++;return -216n}};Number(BigInt.asUintN(a,b))+n", "42"),
    "bigint-syntax": ("try{BigInt('0b2')}catch(e){e instanceof SyntaxError&&42}", "42"),
    "bigint-hook": ("BigInt.prototype.toJSON=function(k){return k===''?Number(this):0};+JSON.stringify(42n)", "42"),
    "bigint-bound-hook": ("function f(x,k){return k===''?x:0}BigInt.prototype.toJSON=f.bind(null,42);+JSON.stringify(1n)", "42"),
    "numeric-updates": ("let x=42; x++; --x", "42"),
    "string-units": (r"let s=Object('\ud800\udfff');s[0].charCodeAt()===55296&&s[1].charCodeAt()===57343&&42", "42"),
    "string-frozen": ("let s=Object('42');Object.freeze(s);Object.isFrozen(s)&&+s", "42"),
    "string-box-spread": ("let s=new String('42');let o={...s};s=null;+(o[0]+o[1])", "42"),
    "string-indices": ("let s=Object('42');s[3]=9;Object.getOwnPropertyNames(s)[3]==='length'&&+s", "42"),
    "string-receiver": ("function f(){return this instanceof String&&+this}f.call('42')", "42"),
    "string-trim": (r"+'\ufeff \u300042\u2028'.trim()", "42"),
    "string-lookup": ("'ab'.repeat(21).lastIndexOf('ab')+2", "42"),
    "string-search": ("let i=0;'x'.repeat(42).indexOf({toString(){i++;return 'x'}},41)+i", "42"),
    "string-split": ("let r='4,2'.split({toString(){return ','}});+(r[0]+r[1])", "42"),
    "string-raw": ("let r=['4','3'];+String.raw({raw:r},{toString(){r[1]='2';return ''}})", "42"),
    "string-pad": ("+'2'.padStart(2,'4')", "42"),
    "string-codes": ("+String.fromCharCode(52,{valueOf(){return 50}})", "42"),
    "string-surrogates": (r"'\ud800x'.toWellFormed()==='\ufffdx'&&42", "42"),
    "string-bounds": ("let x={toString(){return 'a42'}};+String.prototype.substring.call(x,{valueOf(){return 1}})", "42"),
    "number-brand": ("let a=Object(42);Object.setPrototypeOf(a,null);Number.prototype.valueOf.call(a)", "42"),
    "number-construct": ("let k=0;let a=new Number({valueOf(){k++;return 41n}});a+k", "42"),
    "number-bound": ("let F=Number.bind(null,42);let n=new F();n instanceof F&&n.valueOf()", "42"),
    "number-radix": ("(42).toString(16)==='2a'&&Number.MIN_VALUE.toString(2).length===1076&&42", "42"),
    "number-rounding": ("Number(9007199254740995n)===9007199254740996&&42", "42"),
    "number-receiver": ("function f(){return this===this&&this.valueOf()}f.call(42)", "42"),
    "boolean-set": ("let k=0;Object.defineProperty(Boolean.prototype,'x',{set:function(x){'use strict';if(this===false)k=x}});false.x=42;k", "42"),
    "boolean-brand": ("let x=Object(false);Boolean(x)&&!x.valueOf()&&42", "42"),
    "numeric-arguments": ("function f(x){return x+1}let i=38;f({valueOf(){return ++i}},i+=2)", "42"),
    "twice-converted": ("let n=0;let o={valueOf(){return ++n}};o+o+39", "42"),
    "kept-left-string": ("let a={valueOf(){return '4'+''}};let b={valueOf(){return ''+'2'}};+(a+b)", "42"),
    "right-throws": ("let n=0;try{({valueOf(){return ++n}})+{valueOf(){throw 41}}}catch(e){n+e}", "42"),
    "sealed-array": ("let a=Object.seal([41]);a[0]++;Object.isSealed(a)&&!Object.isFrozen(a)&&a[0]", "42"),
    "sealed-mapping": ("function f(x){Object.seal(arguments);x++;return arguments[0]}f(41)", "42"),
    "frozen-accessor": ("let a=Object.freeze({get x(){return 42}});Object.isFrozen(a)&&a.x", "42"),
    "prevent-extensions": ("let a=Object.preventExtensions({});!Object.isExtensible(a)&&Object.isSealed(a)&&42", "42"),
    "bound-name": ("function f(x,y){}let b=f.bind(0,1);b.name==='bound f'&&41+b.length", "42"),
    "bound-arguments": ("function f(){return arguments[0]+arguments.length}f.bind(null,40)(1)", "42"),
    "bound-receiver": ("function f(x){return this.k+x}f.bind({k:40}).bind(null,2)()", "42"),
    "bound-tail": ("'use strict';function f(n){return n?b(n-1):this.x}let b=f.bind({x:42});b(300)", "42"),
    "bound-new": ("function C(x,y){this.n=x+y}let B=C.bind(null,40);let a=new B(...[2]);a instanceof B&&a.n", "42"),
    "bound-native": ("let B=Array.bind(null,40);let a=new B(2);a[0]+a[1]", "42"),
    "bound-getter": ("let o={};Object.defineProperty(o,'x',{get:(x=>x).bind(null,42)});o.x", "42"),
    "bound-convert": ("let o={valueOf:(x=>x).bind(null,41)};o+1", "42"),
    "bound-apply": ("let a={length:1};Object.defineProperty(a,'0',{get:(x=>x).bind(null,42)});"
                    "(x=>x).apply(null,a)", "42"),
    "bound-throw": ("function f(){}Object.defineProperty(f,'name',{get(){throw 42}});try{f.bind()}catch(e){e}", "42"),
    "leaf-expression": ("function f(x,y){return x*2+y}f(20,2)", "42"),
    "leaf-args": ("function f(x){return x+x}let n=20;f(++n,n=0)+n", "42"),
    "leaf-duplicate": ("function f(x,x){return x}f(1)===undefined&&f(1,42)", "42"),
    "leaf-exception": ("function f(x){return x+1}try{f(0n)}catch(e){e instanceof TypeError&&42}", "42"),
    "kept-alias": ("function f(x){return x+1}let g=f;f=()=>0;g(41)+f(1)", "42"),
    "create-descriptors": ("Object.create({x:40},{y:{get(){return this.x+2}}}).y", "42"),
    "descriptor-snapshot": ("let d={value:42};let p={x:d,get y(){d.value=0;return {}}};"
                            "Object.defineProperties({},p).x", "42"),
    "descriptor-conversion": ("let a={x:42};try{Object.defineProperties(a,{x:{value:0},z:{set:null}})}"
                              "catch(e){e instanceof TypeError&&a.x}", "42"),
    "descriptor-apply": ("let a={};Object.defineProperty(a,'y',{value:1});"
                         "try{Object.defineProperties(a,{x:{value:41},y:{value:2}})}catch(e){a.x+a.y}", "42"),
    "length-conversions": ("let n=39;let a=[0,1];let v={valueOf(){n++;return 1}};"
                           "Object.defineProperties(a,{length:{value:v}});n+a.length", "42"),
    "inferred-name": ("let f=()=>42;f.name==='f'&&f()", "42"),
    "accessor-names": ("let o={get a(){},set a(x){}};let d=Object.getOwnPropertyDescriptor(o,'a');"
                       "d.get.name==='get a'&&d.set.name==='set a'&&42", "42"),
    "computed-name": ("let k=41;let o={[++k](){}};o[42].name==='42'&&k", "42"),
    "named-self": ("let g=function f(){return ()=>f};let a=g();g=null;a().name==='f'&&42", "42"),
    "parameter-closure": ("function f(a=40,b=()=>a,c=(a+=2)){var a=0;return b}f()()", "42"),
    "parameter-tdz": ("function f(a=()=>b,b=a()){}try{f()}catch(e){e instanceof ReferenceError&&42}", "42"),
    "local-read": ("'use strict';function f(){function g(){return x}let x=0;return g(x=42)}f()", "42"),
    "local-snapshot": ("'use strict';function f(){function g(a){return a}let x=41;return g(++x,x=0)}f()", "42"),
    "forward-chain": ("function f(x){return this.n+x}f.call.apply(f,[{n:39},3])", "42"),
    "apply-index": ("function f(a,b){return a+b}f.apply(null,{length:2,get 0(){this[1]=2;return 40}})", "42"),
    "call-capture": ("function f(a){let g=()=>a;arguments[0]++;return g}f.call(null,41)()", "42"),
    "lexical-call": ("let o={n:42,f(){return ()=>this.n}};o.f().call({n:1})", "42"),
    "tail-apply": ("'use strict';function f(n){return n?f.apply(null,[n-1]):42}f(2000)", "42"),
    "own-accessor": ("let o={get a(){throw 0}};typeof Object.getOwnPropertyDescriptor(o,'a').get==='function'&&42", "42"),
    "proto-setter": ("let a={};Object.getOwnPropertyDescriptor(Object.prototype,'__proto__').set.call(a,{x:42});a.x", "42"),
    "frozen-method": ("let a=Array.prototype;Object.freeze(a);Object.getOwnPropertyDescriptor(a,'push').value===a.push&&42", "42"),
    "tail-recursion": ("'use strict';function f(n){return n?f(n-1):42}f(10000)", "42"),
    "tail-arguments": ("'use strict';function g(){return arguments[1].x}function f(){return g(0,{x:42})}f()", "42"),
    "tail-constructor": ("'use strict';function g(){return 0}function C(){this.x=42;return g()}new C().x", "42"),
    "tail-guard": ("'use strict';function g(){throw 42}function f(){try{return g()}catch(e){return e}}f()", "42"),
    "raw-json": ("let a=JSON.rawJSON('4.2E+1');JSON.isRawJSON(a)&&+JSON.stringify(a)", "42"),
    "native-error": ("try{Function.prototype.caller}catch(e){Error.isError(e)&&42}", "42"),
    "callable-proto": ("Object.getPrototypeOf(()=>0)===Function.prototype&&42", "42"),
    "parameter-args": ("function f(a=arguments){let arguments=40;return a.length+arguments}f(undefined,0)", "42"),
    "while": ("let i=39;while(i<42){i++}i", "42"),
    "do": ("let n=41;do n++;while(false);n", "42"),
    "for": ("let n=0;for(let i=0;i<7;i++)n+=6;n", "42"),
    "per-iteration": ("let a=[];for(let i=0;i<3;i++)a[i]=()=>i;40+a[0]()+a[2]()", "42"),
    "for-outer": ("let n=39,f;for(let i=0;i<2;i++){f=()=>++n;f()}f()", "42"),
    "capture-cell": ("let f,i=0;while(i<2){let x=i++;if(!x)f=()=>x}42+f()", "42"),
    "continue-finally": ("let i=0,n=40;while(i++<2){try{continue}finally{n++}}n", "42"),
    "code-point": ("String.fromCodePoint(128512,42).codePointAt(2)", "42"),
    "quoted": ("JSON.stringify('42').slice(1,3)", r'"\u0034\u0032"'),
    "substring": ("'a42b'.substring(3,1)", r'"\u0034\u0032"'),
    "instance": ("function C(){}let c=new C();c instanceof C&&42", "42"),
    "instance-error": ("try{null.x}catch(e){e instanceof TypeError&&e instanceof Error&&42}", "42"),
    "case-block": ("switch(3){case 1:0;break;default:41;case 2:42}", "42"),
    "case-cell": ("try{switch(2){case 1:let x=0;case 2:x}}catch(e){e instanceof ReferenceError&&42}", "42"),
    "case-cleanup": ("let n=40;switch(1){default:try{try{break}finally{n++}}finally{n++}n=0}n", "42"),
    "decision": ("if(1)if(0)0;else 42;else 1", "42"),
    "caught": ("try{throw '4'+'2'}catch(e){+e}", "42"),
    "unwind": ("function f(n){if(n)return f(n-1);throw 42}try{f(8)}catch(e){e}", "42"),
    "override": ("function f(){try{throw 0}finally{return 42}}f()", "42"),
    "cleanup": ("let n=0;function f(){try{try{return 40}finally{n++}}finally{n++}}f()+n", "42"),
    "caught-cell": ("let f;try{throw 40}catch(e){f=()=>++e}f();f()", "42"),
    "caught-getter": ("let a={get x(){throw 42}};try{a.x}catch(e){e}", "42"),
    "caught-native": ("try{1n/0n}catch(e){e.constructor===RangeError&&42}", "42"),
    "global": ("let f=Array.isArray;Array=0;f([])&&42", "42"),
    "own": ("Object.hasOwn({x:1},{toString(){return 'x'}})&&42", "42"),
    "enumeration": ("let a={x:42};a[Object.keys(a).pop()]", "42"),
    "define": ("let a={};Object.defineProperty(a,'x',{get value(){return 42}});a.x", "42"),
    "frozen": ("let a=Object.freeze([42]);a[0]=0;a[0]", "42"),
    "builtin-callback": ("let n=0;let a={set 0(v){n=v},push:[].push};a.push(42);n", "42"),
    "type-of": ("typeof Array==='function'&&typeof noSuch==='undefined'&&42", "42"),
    "array-sparse": ("let a=[]; a[4294967294]=2;a.length=42; a.length", "42"),
    "array-hole": ("let a=[,42];let b=[...a];!(0 in a)&&(0 in b)&&b[1]", "42"),
    "array-length": ("let a=[];let i=0;a.length={valueOf(){i++;return 40}};a.length+i", "42"),
    "array-string": (r"[...'A\u{1f642}B'].length", "3"),
    "array-extend": ("let a={get 0(){return 42},length:1,__proto__:[]};[...a][0]", "42"),
    "rest": ("function f(a,...r){return a+r[0]}f(...[40,2])", "42"),
    "construct-list": ("function C(...r){this.x=r[0]}let o=new C(...[42]);o.x", "42"),
    "constructor": ("function C(v){this.x=v} C.prototype.y=2;let o=new C(40);o.x+o.y", "42"),
    "closure": ("function f(x){return ()=>++x}let g=f(40);g();g()", "42"),
    "recursive": ("function f(n){return n===0?1:n*f(n-1)}f(3)*7", "42"),
    "getter-spread": ("let a={get x(){this.y=42;return 5},y:6};({...a}).y", "42"),
    "lexical-receiver": ("let o={x:42,f(){return ()=>this.x}};o.f()()", "42"),
    "mapped-arguments": ("function f(a){return {args:arguments,g:()=>a}}let p=f(1);p.args[0]=42;p.g()", "42"),
    "defaults": ("function f(a,b=a+2){return b}f(40)", "42"),
    "powers": ("let o={x:2n}; o.x**=80n; 81**0.5===9 && o.x >> 70n", "1024n"),
    "prototype": ("let p={x:42}; let a={__proto__:p,x:0}; delete a.x; 'x' in a && a.x", "42"),
    "identity": ("let a={}; a.self=a; let b={...a}; b.self===a && b!==a", "true"),
    "numeric-update": ("let a={n:40n}; a.n++; ++a.n", "42n"),
    "string-spread": (r"let x={...'A\u{1F642}'}; x[2]", r'"\ude42"'),
    "subscript": (r"let s='A'+'\u{1F642}'; s[s.length-1]", r'"\ude42"'),
    "index-order": ("let s='21'; s[s=1]*42", "42"),
    "binding": ("let x=21; {const n=x; x=n*2;} x; var y=1", "42"),
    "hoisted": ("x === undefined ? 42 : 0; var x=0", "42"),
    "conditional": ("const x=42; true ? x : (x=3)", "42"),
    "implicit": ("true ? (a=21n) : 0n; a+a", "42n"),
    "integer-shift": ("((1n << 150n) - 1n) >> 100n", "1125899906842623n"),
    "integer-signed": ("-4294967297n >> 32n", "-2n"),
    "number": ("6 * 7", "42"),
    "integer": ("0x1_0000_0000_0000_0000n * -3n + 1n", "-55340232221128654847n"),
    "integer-order": ("9007199254740993n > 9007199254740992 ? 37n % -5n : 0n", "2n"),
    "integer-radix": ("(0B1010n + 0O722n) / -0x7n", "-68n"),
    "branches": ("false ? 0 : (3 > 1 ? 44 - 2 : 1)", "42"),
    "text": (r"'A' + '\uD800' + '\u0000' + '\uDC01'", r'"\u0041\ud800\u0000\udc01"'),
    "negative-zero": ("1 / -0", "-Infinity"),
    "large-number": ("9007199254740991 === 9007199254740992", "false"),
}


def fingerprint(file):
    return hashlib.sha256(file.read_bytes()).hexdigest()


def produce(binary, folder):
    folder.mkdir(parents=True, exist_ok=False)
    hashes = {}
    with tempfile.TemporaryDirectory() as scratch:
        main = Path(scratch) / "main.js"
        for name, (source, _) in CASES.items():
            main.write_text(source, encoding="utf8", newline="\n")
            dest = folder / f"{name}.rvbc"
            subprocess.run([binary, "compile", main, "-o", dest], check=True, timeout=10)
            hashes[name] = fingerprint(dest)
    (folder / "hashes.json").write_text(json.dumps(hashes, sort_keys=True), encoding="utf8")
    print(json.dumps(hashes, sort_keys=True))


def verify(binary, folder, wasi=False):
    hashes = json.loads((folder / "hashes.json").read_bytes())
    if set(hashes) != CASES.keys():
        raise ValueError("wrong case inventory")
    cmd = ["node", str(Path(__file__).with_name("wasi.mjs").resolve()), binary] if wasi else [binary]
    results = {}
    for name, (_, expected) in CASES.items():
        image = folder / f"{name}.rvbc"
        if fingerprint(image) != hashes[name]:
            raise ValueError(f"{name} changed before execution")
        result = subprocess.check_output([*cmd, "run", image.name], cwd=folder, timeout=10)
        if result not in (expected.encode() + b"\n", expected.encode() + b"\r\n"):
            raise ValueError(f"{name} unexpected output {result!r}")
        if fingerprint(image) != hashes[name]:
            raise ValueError(f"{name} changed during execution")
        results[name] = expected
    print(json.dumps(dict(os=platform.system(), cpu=platform.machine(),
                          runtime="wasm32-wasip1" if wasi else "native",
                          executable=fingerprint(binary), images=hashes, results=results), sort_keys=True))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=["produce", "verify", "wasi"])
    parser.add_argument("binary", type=Path)
    parser.add_argument("images", type=Path)
    args = parser.parse_args()
    if args.mode == "produce":
        produce(args.binary.resolve(), args.images.resolve())
    else:
        verify(args.binary.resolve(), args.images.resolve(), args.mode == "wasi")
