"""Isolate one existing shortcut group per paired comparison."""
import argparse
import json
import os
from pathlib import Path

import engine_matrix
import engine_report
import op_baseline
import op_build
import op_identity
import shortcut_controls


PROBES = {
    "disable-direct-results": "arrow-id arrow-add identity binary dispatch",
    "disable-nested-calls": "nested-call recursive fib dispatch",
    "disable-scalar-calls": "identity binary function-call nested-call compute-call dispatch",
    "disable-call-shortcuts": "function-call object-getter dispatch",
    "disable-loop-regions": "number-add number-xor dsp",
    "disable-scalar-fusion": "number-float number-lt tokenize",
    "disable-field-fusion": "object-write object-read particles",
    "disable-call-frame": "frame-args function-call nested-call",
    "disable-base-forwarding": "derived-frame derived-explicit classes",
    "disable-unary-dispatch": "unary-math unary-string unary-convert",
    "disable-promise-arguments": "promise-zero promise-four promise-five promise-throw",
    "disable-immediate-callback": "native-visit native-get native-check",
    "disable-native-getter": "native-length native-offset native-view",
    "disable-bound-borrow": "bound-prefix bound-suffix bound-both",
    "disable-decimal-parse": "string-numeric numeric-text signed-zero-text",
    "disable-integer-decimal": "integer-keys array-read decimal-join",
    "disable-sequence-adoption": "join-owned join-empty join-callback",
    "disable-wrapper-sharing": "wrapper-index wrapper-alias wrapper-descriptor",
    "disable-eval-inline": "eval-width-11 eval-width-12 eval-width-13",
    "disable-root-words": "unit-loop unit-text unit-eval",
    "disable-root-functions": "unit-cell unit-return unit-shadow",
    "disable-root-constants": "unit-float unit-neg unit-number",
    "disable-one-shot": "scalar-window scalar-shift scalar-neg",
    "disable-empty-concat": "empty-left empty-right empty-both",
    "disable-numeric-scratch": "numeric-text-127 numeric-text-128 numeric-text-129",
    "disable-key-scratch": "integer-keys dynamic-keys array-read",
    "disable-literal-key": "object-read object-write literal-key",
    "disable-frame-collection": "array-create object-create record-escape",
    "disable-literal-dispatch": "literal-repeat literal-object literal-accessor object-create record-escape",
    "disable-literal-batching": "array-create record-escape events",
    "disable-miss-shortcuts": "object-miss array-outside classes",
    "disable-stringify-root": "encode-root encode-empty encode-array",
    "disable-stringify-holder": "encode-root encode-holder encode-array",
    "disable-stringify-leaf": "encode-leaf-array encode-leaf-record encode-nested",
    "disable-stringify-length": "encode-array encode-holes encode-nested",
    "disable-stringify-names": "encode-record encode-getter encode-spaced",
    "disable-stringify-record": "encode-record encode-getter encode-nested",
    "disable-stringify-index": "encode-array encode-holes encode-nested",
    "disable-stringify-run": "encode-array encode-holes encode-nested",
    "disable-stringify-data": "encode-spaced encode-getter encode-holder",
    "disable-json-plain-text": "encode-plain encode-escaped encode-pair",
    "disable-stringify-prefix": "encode-record encode-getter encode-leaf-record",
    "disable-json-batching": "json-scalars json-records json",
    "disable-array-prefix": "array-destructure pair-binding pipeline",
    "disable-record-replacement": "object-create local-record events",
    "disable-direct-properties": "object-polymorphic array-write classes",
    "disable-hinted-reads": "native-get inherited-read events",
    "disable-literal-storage": "record-escape short-keys object-create",
    "disable-layout-identity": "layout-intact layout-deleted layout-mixed",
    "disable-name-pairs": "pair-hit pair-miss pair-delete",
    "disable-short-compare": "object-read object-write short-keys",
    "disable-small-scan": "object-read object-miss object-write",
    "disable-iterator-result": "iterator-items generator-dispatch-done iterator-record",
    "disable-name-directory": "pair-hit pair-miss pair-delete",
    "disable-name-filter": "wide-hit wide-miss wide-delete",
    "disable-index-cursor": "array-read array-outside sparse-read cursor-forward cursor-reverse cursor-shift",
    "disable-symbol-tail": "name-order symbol-order object-create",
    "disable-index-spelling": "array-grow array-create numeric-order",
    "disable-index-probes": "array-read array-outside sparse-read",
    "disable-append-dispatch": "append-text append-aliased append-variable",
    "disable-proxy-skip": "object-read deep-read proxy-inherit",
    "disable-callback-body": "callback-body-reduce callback-body-some callback-body-sort",
    "disable-numeric-scan": "numeric-forward-max numeric-forward-min numeric-forward-hypot",
    "disable-math-prefix": "math-prefix-max math-prefix-min math-prefix-hypot bound-max",
    "disable-dense-codes": "dense-codes-char dense-codes-point dense-codes-zero bound-codes",
    "disable-movement-prefix": "movement-prefix-fill movement-prefix-copy movement-prefix-reverse",
    "disable-sort-storage": "sort-numbers sort-holes sort-ties",
    "disable-sort-transfer": "sort-numbers sort-holes sort-ties",
    "disable-sort-merge": "sort-numbers sort-holes sort-ties",
    "disable-conversion-dispatch": "conversion-dispatch-number conversion-dispatch-bigint conversion-dispatch-boolean",
    "disable-generator-dispatch": "generator-dispatch-yield generator-dispatch-send generator-dispatch-done",
    "disable-service-reentry": "service-reentry-sort service-reentry-join service-reentry-fill",
    "disable-service-realm": "realm-join realm-math realm-map",
    "disable-target-realm": "target-map target-regexp target-set",
    "disable-service-index-spelling": "index-spelling-owned index-spelling-prototype index-spelling-accessor",
    "disable-callback-argument-elision": "callback-unused callback-observed callback-rest",
    "disable-forward-argument-elision": "forward-unused forward-array forward-rest",
    "disable-tail-argument-elision": "tail-unused tail-observed tail-list",
    "disable-tail-window": "tail-unused tail-wide tail-chain",
    "disable-small-window-pool": "window-nested window-callback window-recursive",
    "disable-service-index-read": "service-index-read-own service-index-read-getter service-index-read-inherited",
    "disable-equal-length-write": "equal-length-write-slice equal-length-write-from equal-length-write-splice",
    "disable-array-dispatch": "push-one pop-items iterator-items",
    "disable-dense-truncate": "truncate-dense truncate-holes truncate-fixed",
    "disable-resize-batch": "truncate-dense truncate-holes truncate-fixed",
    "disable-index-append": "array-grow array-create push-one",
    "disable-push-prefix": "push-many push-one push-apply",
    "disable-text-buffer-reuse": "buffer-short buffer-long buffer-alias",
    "disable-inline-text": "text-type text-nine text-ten text-eleven",
    "disable-object-pool": "array-create object-create record-escape",
    "disable-scope-header": "scope-sibling scope-tail nested-call",
    "disable-scope-reuse": "scope-sibling scope-tail nested-call",
    "disable-binding-read": "global-read events classes",
    "disable-slot-hints": "global-read object-write deep-read",
    "disable-index-definitions": "map-16 factory-16 pipeline",
}


def cases(flag):
    pool = {}
    for suite in ("frozen", "primitives", "builtins", "combined", "scaling", "lookup"):
        pool.update(op_baseline.workloads(suite))
    pool.update({
        "buffer-short": ("'a'+'b';'c'+'d';('e'+'f').length", 2),
        "buffer-long": ("'0123456789'+'a';'0123456789'+'b';('0123456789'+'c').length", 11),
        "buffer-alias": ("(function(){let s='a'+'b',t=s;s='c'+'d';return t==='ab'&&s==='cd'?42:0})()", 42),
        "promise-zero": ("(function(){let n=0;Promise.try(function(){n=arguments.length+42});return n})()", 42),
        "promise-four": ("(function(){let n=0;Promise.try((a,b,c,d)=>n=a*b+c-d,5,8,3,1);return n})()", 42),
        "promise-five": ("(function(){let n=0;Promise.try((a,b,c,d,e)=>n=a*b+c-d+e,5,7,3,1,5);return n})()", 42),
        "promise-throw": ("(function(){let n=0;function C(f){f(()=>{},e=>n=e)}Promise.try.call(C,x=>{throw x},42);return n})()", 42),
        **{f"numeric-text-{n}": (f"(function(s){{return +s}})('{' '*(n-2)}42')", 42)
           for n in (127, 128, 129)},
        "scalar-shift": ("-1>>>3", 536870911),
        "scalar-neg": ("-(2+3)", -5),
        "empty-both": ("(function(s){return (s+s).length})('')", 0),
        "wrapper-index": ("(function(s){return Object(s+'*')[1].charCodeAt(0)})('a')", 42),
        "wrapper-alias": ("(function(s){let t=s+'x',w=Object(t);t+='y';return w.length+t.length})('abc')", 9),
        "wrapper-descriptor": ("(function(s){return Object.getOwnPropertyDescriptor(Object(s+'e'),'1').value.charCodeAt(0)})('a')", 101),
        **{f"eval-width-{n}": ("(function(){let x=0;for(let i=0;i<42;i++)eval('x+=1" + " " * (n - 4) + "');return x})()", 42)
           for n in (11, 12, 13)},
        "unit-loop": ("(function(){let a=0;for(let i=0;i<7;i++)a+=6;return a})()", 42),
        "unit-text": ("(function(x){return ({word:x}).word})('abc').length", 3),
        "unit-eval": ("(function(s){return eval(s)+2})('let x=20;x+x')", 42),
        "unit-cell": ("(function(x){function f(){x+=2}f();return x})(40)", 42),
        "unit-return": ("(function(x){return x})(41)+1", 42),
        "unit-shadow": ("(function(x){return eval('(function(x){return x*2})(1)')+x})(40)", 42),
        "unit-float": ("(function(a){return a+1.75})(40.25)", 42),
        "unit-neg": ("(function(a){return 1/a===-Infinity?42:0})(-0)", 42),
        "unit-number": ("(function(x){return eval('x+1.5')+0.5})(40)", 42),
        "scalar-window": ("6*7", 42),
        "empty-left": ("(function(s){return (''+s).length})('abc')", 3),
        "empty-right": ("(function(s){return (s+'').length})('abc')", 3),
        "text-type": ("(typeof undefined).length+(typeof 1).length+(typeof true).length", 22),
        **{f"text-{name}": (f"(function(x){{return (x+'z').length}})('{'a'*(n-1)}')", n)
           for name, n in (("nine", 9), ("ten", 10), ("eleven", 11))},
        "scope-sibling": ("(function(){let x=41;function f(n){return x+n}let s=0;for(let i=0;i<32;i++)s+=f(1);return s})()", 1344),
        "scope-tail": ("(function(){'use strict';let x=42;function f(n){return n?g(n-1):x}function g(n){return n?f(n-1):x}return f(32)})()", 42),
        "unary-math": ("(function(){let n=0;for(let i=0;i<32;i++)n+=Math.abs(-i);return n})()", 496),
        "unary-string": ("(function(){let n=0;for(let i=0;i<32;i++)n+='AZ'.charCodeAt(i&1);return n})()", 2480),
        "unary-convert": ("(function(){let n=0;for(let i=0;i<32;i++)n+=Number(i);return n})()", 496),
        "native-visit": ("[0,1,2,3].map(Boolean).filter(Boolean).length", 3),
        "native-get": ("(function(){let o={};Object.defineProperty(o,'ok',{get:Boolean});return +o.ok})()", 0),
        "native-check": ("[1,0.5,3,NaN].filter(Number.isInteger).length", 2),
        "native-length": ("new Uint16Array(21).byteLength", 42),
        "native-offset": ("(function(){let v=new Uint8Array(new ArrayBuffer(64),42);return v['byte'+'Offset']})()", 42),
        "native-view": ("Reflect.get(new DataView(new ArrayBuffer(42)),'byteLength')", 42),
        "bound-max": ("(function(){let g=Math.max.bind(null,42);return g(...Array(64).fill(1))})()", 42),
        "bound-codes": ("(function(){let g=String.fromCharCode.bind(null,65);return g(...Array(64).fill(1)).charCodeAt(0)})()", 65),
        "numeric-text": ("Number('-.5E+2')+Number('92.0')", 42),
        "signed-zero-text": ("Object.is(Number('-0e+00'),-0)&&Number('9007199254740993')===9007199254740992?42:0", 42),
        "integer-keys": ("(function(){let a={};a[-0]=10;a[-19]=12;a[9007199254740991]=20;return a['0']+a['-19']+a['9007199254740991']})()", 42),
        "join-owned": ("['hello','world'].join('-').length", 11),
        "join-empty": ("[null,'abc',42].join('').length", 5),
        "join-callback": ("[{toString(){return 'ab'}},'c'].join(':').length", 4),
        "decimal-join": ("[-0,-42,4294967296,9007199254740991].join(':')==='0:-42:4294967296:9007199254740991'?42:0", 42),
        "dynamic-keys": ("(function(){let a={a1:21},s=0;for(let i=0;i<2;i++)s+=a['a'+(i-i+1)];return s})()", 42),
        "literal-key": ("(function(){let a={x:1};a.x=42;let v=a.x;return delete a.x&&!('x' in a)?v:0})()", 42),
        "name-order": ("(function(){let o={};for(let i=0;i<32;i++)o['k'+i]=i;return Object.keys(o).length+o.k10})()", 42),
        "symbol-order": ("(function(){let s=Symbol(),o={a:20,[s]:2};o.b=20;let k=Reflect.ownKeys(o);return k[1]==='b'&&k[2]===s?o.a+o.b+o[s]:0})()", 42),
        "numeric-order": ("(function(){let a=[];a[31]=1;for(let i=30;i>=0;i--)a[i]=i;return a.length+a[10]})()", 42),
        "bound-prefix": ("(function(){function f(x,y){return x+y}let g=f.bind(null,19,23);return g()})()", 42),
        "bound-suffix": ("(function(){function f(x,y){return x+y}let g=f.bind(null);return g(19,23)})()", 42),
        "bound-both": ("(function(){function f(x,y){return x+y}let g=f.bind(null,19);return g(23)})()", 42),
        "frame-args": ("(function(){function f(x){return arguments.length+x+arguments[1]}return f(10,30)})()", 42),
        "derived-frame": ("(function(){class A{constructor(x,y){this.v=new.target===B?x+y:0}}class B extends A{}return new B(10,32).v})()", 42),
        "derived-explicit": ("(function(){class A{constructor(x){this.v=x}}class B extends A{constructor(){super(41);this.v++}}return new B().v})()", 42),
        "literal-repeat": ("(function(){let s=0;for(let i=0;i<32;i++){let o={x:0,x:i+1};s+=o.x}return s})()", 528),
        "literal-object": ("(function(){let a={},n=0;for(let i=0;i<32;i++){let o={x:a};n+=o.x===a}return n})()", 32),
        "literal-accessor": ("(function(){let s=0;for(let i=0;i<32;i++){let o={get x(){throw 1},x:i};s+=o.x}return s})()", 496),
        "truncate-dense": ("(function(){let a=[];for(let i=0;i<128;i++)a.push(i);a.length=9;return a.length+a[8]})()",17),
        "truncate-holes": ("(function(){let a=[];for(let i=0;i<128;i++)a[i*3]=i;a.length=8;return a.length+a[6]})()",10),
        "truncate-fixed": ("(function(){let a=[];for(let i=0;i<128;i++)a.push(i);Object.defineProperty(a,'35',{configurable:false});try{a.length=0}catch(e){}return a.length+a[35]})()",71),
        "callback-body-reduce": ("[1,2,3,4].reduce((a,b)=>a+b,0)", 10),
        "callback-body-some": ("[1,2,3,4].some(x=>x>2)?1:0", 1),
        "callback-body-sort": ("[4,1,3,2].sort((a,b)=>a-b)[2]", 3),
        "numeric-forward-max": ("(function(){let a=[];for(let i=1;i<=96;i++)a.push(i);return Math.max.apply(null,a)})()", 96),
        "numeric-forward-min": ("(function(){let a=[];for(let i=1;i<=96;i++)a.push(i);return Math.min.apply(null,a)})()", 1),
        "numeric-forward-hypot": ("(function(){let a=[];for(let i=1;i<=96;i++)a.push(i);return Math.hypot.apply(null,a)>96?1:0})()", 1),
        "math-prefix-max": ("(function(){let a=[];for(let i=1;i<=96;i++)a.push(i);return Math.max.apply(null,a)})()", 96),
        "math-prefix-min": ("(function(){let a=[];for(let i=1;i<=96;i++)a.push(i);return Math.min.apply(null,a)})()", 1),
        "math-prefix-hypot": ("(function(){let a=[];for(let i=1;i<=96;i++)a.push(i);return Math.hypot.apply(null,a)>96?1:0})()", 1),
        "dense-codes-char": ("(function(){let a=[];for(let i=1;i<=96;i++)a.push(i);return String.fromCharCode.apply(null,a).length})()", 96),
        "dense-codes-point": ("(function(){let a=[];for(let i=1;i<=96;i++)a.push(i);return String.fromCodePoint.apply(null,a).charCodeAt(95)})()", 96),
        "dense-codes-zero": ("(function(){let a=[];for(let i=1;i<=96;i++)a.push(i);return String.fromCharCode.apply(null,a).charCodeAt(0)})()", 1),
        "movement-prefix-fill": ("[1,2,3,4].fill(7,1)[2]", 7),
        "movement-prefix-copy": ("[1,2,3,4].copyWithin(1,0,3)[3]", 3),
        "movement-prefix-reverse": ("[1,2,3,4].reverse()[1]", 3),
        "sort-numbers": ("(function(){let a=[];for(let i=64;i;i--)a.push(i);a.sort((x,y)=>x-y);return a[12]})()",13),
        "sort-holes": ("(function(){let a=[];for(let i=0;i<48;i++)a[i*2]=i;a.sort((x,y)=>y-x);return a[15]})()",32),
        "sort-ties": ("(function(){let a=[];for(let i=0;i<64;i++)a.push(i);a.sort((x,y)=>x%4-y%4);return a[16]})()",1),
        "conversion-dispatch-number": ("Number(42n)", 42),
        "conversion-dispatch-bigint": ("BigInt(42)===42n?1:0", 1),
        "conversion-dispatch-boolean": ("BigInt(true)===1n?1:0", 1),
        "generator-dispatch-yield": ("(function*(){yield 42})().next().value", 42),
        "generator-dispatch-send": ("(function(){let it=(function*(){return yield 1})();it.next();return it.next(42).value})()", 42),
        "generator-dispatch-done": ("(function(){let it=(function*(){})();it.next();return it.next().done?1:0})()", 1),
        "service-reentry-sort": ("[4,3,2,1].sort((a,b)=>a-b)[1]", 2),
        "service-reentry-join": ("[1,2,3,4].join('-').length", 7),
        "service-reentry-fill": ("new Array(32).fill(42)[10]", 42),
        "realm-join": ("[4,2].join(':').length", 3),
        "realm-math": ("Math.trunc(42.75)", 42),
        "realm-map": ("new Map([[1,42]]).get(1)", 42),
        "target-map": ("(function(){function F(){} F.prototype=null;return Reflect.construct(Map,[],F).size})()", 0),
        "target-set": ("(function(){function F(){} F.prototype=42;return Reflect.construct(Set,[],F).size})()", 0),
        "target-regexp": ("(function(){function F(){} F.prototype=null;return Reflect.construct(RegExp,['a'],F).test('a')?42:0})()", 42),
        "index-spelling-owned": ("[4,2].join('')==='42'?42:0", 42),
        "index-spelling-prototype": ("Array.prototype.join.call({__proto__:{0:42},length:1})==='42'?42:0", 42),
        "index-spelling-accessor": ("Array.prototype.join.call({get 0(){return 42},length:1})==='42'?42:0", 42),
        "callback-unused": ("[41].map(function(x){return x+1})[0]", 42),
        "callback-observed": ("[39].map(function(){return arguments[0]+arguments.length})[0]", 42),
        "callback-rest": ("[40].map(function(x,...args){return x+args.length})[0]", 42),
        "forward-unused": ("(function(a){return a}).call(null,42,1)", 42),
        "forward-array": ("(function(){return arguments[1]}).apply(null,[1,42])", 42),
        "forward-rest": ("(function(x,...y){return x+y[0]}).call(null,40,2)", 42),
        "tail-unused": ("(function(){'use strict';function f(n){return n}return f(42,1)})()", 42),
        "tail-observed": ("(function(){'use strict';function f(){return arguments[1]}return f(1,42)})()", 42),
        "tail-list": ("(function(){'use strict';function f(x){return x}return f(...[42])})()", 42),
        "tail-wide": ("(function(){'use strict';function f(x,y,z){return x+y+z}return f(1,2,39)})()", 42),
        "tail-chain": ("(function(){'use strict';function f(n){if(n===0)return 42;return f(n-1)}return f(8)})()", 42),
        "window-nested": ("(function(){function g(x){return x+1}function f(n){return g(n)+1}return f(18)+f(20)})()", 42),
        "window-callback": ("(function(){function g(n){return n+1}return [19,21].map(x=>g(x)).reduce((a,b)=>a+b)})()", 42),
        "window-recursive": ("(function(){function f(n){return n?f(n-1)+1:0}return f(21)+f(21)})()", 42),
        "service-index-read-own": ("[1,2,3,4].map(x=>x+1)[3]", 5),
        "service-index-read-getter": ("[1,2,{get x(){return 42}}].slice(2)[0].x", 42),
        "service-index-read-inherited": ("(function(){Array.prototype[2]=42;return [1,2,,4].slice(2)[0]})()", 42),
        "equal-length-write-slice": ("[1,2,3].slice().length", 3),
        "equal-length-write-from": ("Array.from([1,2,3,4]).length", 4),
        "equal-length-write-splice": ("[1,2,3].splice(1,1)[0]", 2),
        "append-text": ("(function(){let a='';for(let i=0;i<64;i++)a+='ab';return a.length})()",128),
        "append-aliased": ("(function(){let a='',b='';for(let i=0;i<64;i++){b=a;a+='xy'}return b.length+a.length})()",254),
        "append-variable": ("(function(){let a='',b=['ab','c'];for(let i=0;i<64;i++)a+=b[i&1];return a.length})()",96),
        "proxy-inherit": ("(function(){let a=Object.create(new Proxy({x:2},{})),n=0;for(let i=0;i<32;i++)n+=a.x;return n})()",64),
        "push-one": ("(()=>{let a=[];for(let i=0;i<32;i++)a.push(i);return a.length+a[31]})()",63),
        "push-many": ("(()=>{let a=[];for(let i=0;i<32;i++)a.push(i,i+1,i+2);return a.length+a[95]})()",129),
        "push-apply": ("(()=>{let a=[];Array.prototype.push.apply(a,[1,2,3]);return a.length+a[1]})()",5),
        "pop-items": ("(()=>{let a=[1,2,3,4],n=0;while(a.length)n+=a.pop();return n})()",10),
        "iterator-record": ("(function(){let i=[42].values(),a=i.next(),b=i.next();return +(a!==b&&a.value===42&&!a.done&&b.done&&b.value===undefined&&Object.keys(a).join(',')==='value,done')})()", 1),
        "iterator-items": ("(()=>{let a=[1,2,3,4].values();return a.next().value+a.next().value})()",3),
        "layout-intact": ("(function(){let a=[],n=0;for(let i=0;i<20;i++)a.push({a:i,b:2,c:3,d:4});for(let i=0;i<20;i++){let o=a[i];n+=Object.keys(o).length}return n})()", 80),
        "layout-deleted": ("(function(){let a=[],n=0;for(let i=0;i<20;i++)a.push({a:i,b:2,c:3,d:4});for(let i=0;i<20;i++){let o=a[i];delete o.b;n+=Object.keys(o).length}return n})()", 60),
        "layout-mixed": ("(function(){let a=[],n=0;for(let i=0;i<20;i++)a.push({a:i,b:2,c:3,d:4});for(let i=0;i<20;i++){let o=a[i];if(i&1)delete o.b;n+=Object.keys(o).length}return n})()", 70),
        "pair-hit": ("(function(){let o={x:1,ab:2},n=0;for(let j=0;j<64;j++)o['field'+j]=j;for(let i=0;i<32;i++){n+=o.x+o.ab}return n})()", 96),
        "pair-miss": ("(function(){let o={x:1,ab:2},n=0;for(let j=0;j<64;j++)o['field'+j]=j;for(let i=0;i<32;i++){n+=o.y===undefined;n+=o.ac===undefined}return n})()", 64),
        "pair-delete": ("(function(){let o={x:1,ab:2},n=0;for(let j=0;j<64;j++)o['field'+j]=j;for(let i=0;i<32;i++){n+=delete o.ab;o.ab=i}return n})()", 32),
        "short-keys": ("(function(){let a={x:1,ab:2,xyz:3,abcdefg:7},n=0;for(let i=0;i<32;i++)n+=a.x+a.ab+a.xyz+a.abcdefg;return n})()",416),
        "sparse-read": ("(function(){let a=[],n=0;for(let i=0;i<32;i++)a[i*5]=i;for(let i=0;i<32;i++)n+=a[i*5];return n})()",496),
        "record-escape": ("(function(){let a=[];for(let i=0;i<20;i++)a.push({a:i,b:2,c:3,d:4});return a[7].a+a[4].d})()", 11),
        "encode-root": ("+JSON.stringify(42)", 42),
        "encode-empty": ("JSON.stringify(undefined)===undefined?42:0", 42),
        "encode-array": ("JSON.stringify([1,2,3,4,5,6,7,8])==='[1,2,3,4,5,6,7,8]'?42:0", 42),
        "encode-holes": ("JSON.stringify([,1,,2])==='[null,1,null,2]'?42:0", 42),
        "encode-record": ("""JSON.stringify({a:1,b:2,c:3})==='{"a":1,"b":2,"c":3}'?42:0""", 42),
        "encode-leaf-array": ("JSON.stringify([[1,2],[3,4]])==='[[1,2],[3,4]]'?42:0", 42),
        "encode-leaf-record": ("""JSON.stringify([{a:1},{b:2}])==='[{"a":1},{"b":2}]'?42:0""", 42),
        "encode-nested": ("""JSON.stringify({a:[1,{b:2}]})==='{"a":[1,{"b":2}]}'?42:0""", 42),
        "encode-holder": ("+JSON.stringify(42,function(k,v){return this[k]===v?v:0})", 42),
        "encode-getter": ("""JSON.stringify({get a(){delete this.b;return 42},b:3})==='{"a":42}'?42:0""", 42),
        "encode-pair": (r"JSON.stringify('abcdefghijklmn\ud83d\ude00').length", 18),
        "encode-plain": ("JSON.stringify('abcdefghijklmnop').length", 18),
        "encode-escaped": (r"JSON.stringify('abcdefghijklmnop\n').length", 20),
        "encode-spaced": ("JSON.stringify({a:42},null,2).length", 13),
        "json-scalars": ("JSON.parse('[1,2,3,4,5,6,7,8,9,10,11,12]')[11]",12),
        "json-records": ("""JSON.parse('[{"a":1,"b":2,"c":3,"d":4},{"a":5,"b":6,"c":7,"d":8}]')[1].c""",7),
        "pair-binding": ("(function(){function f([x,y]){return x-y}let s=0,a=[3,1];for(let i=0;i<20;i++)s+=f(a);return s})()",40),
        "local-record": ("(function(){let s=0;for(let i=1;i<=20;i++){let a={x:i,y:3};s+=a.x*a.y}return s})()",630),
        "native-get": ("(function(){let m=new Set([1,2]),n=0;for(let i=0;i<32;i++)n+=m.size;return n})()",64),
        "inherited-read": ("(function(){let a=Object.create({v:3}),n=0;for(let i=0;i<32;i++)n+=a.v;return n})()",96),
    })
    pool.update(shortcut_controls.controls("disable-call-shortcuts"))
    pool.update({
        "arrow-id": ("(function(){let f=x=>x,n=0;for(let i=0;i<32;i++)n+=f(i);return n})()",496),
        "arrow-add": ("(function(){let f=(a,b)=>a+b,n=0;for(let i=0;i<32;i++)n+=f(i,3);return n})()",592),
        "recursive": ("(function(){let f=x=>x>0?x+f(x-1):0;return f(10)})()",55),
        "fib": ("(function(){let f=x=>x<2?x:f(x-1)+f(x-2);return f(8)})()",21),
        "nested-call": ("(function(){function sum(x){if(x<=0)return 0;return x+sum(x-1)}return sum(24)})()",300),
        "compute-call": ("(function(){function f(x,y){return x*x+y}let n=0;for(let i=0;i<32;i++)n+=f(i,3);return n})()",10512),
    })
    # A sparse logical index differs from the physical descriptor offset.
    for direction, key in (("forward", "i*3"), ("reverse", "(31-i)*3")):
        pool["cursor-"+direction] = (
            "(function(){let a=[],s=0;for(let i=0;i<32;i++)a[i*3]=i;"
            "for(let i=0;i<32;i++)s+=a["+key+"];return s})()", 496)
    pool["cursor-shift"] = (
        "(function(){let a=[],s=0;a[5]=2;a[9]=3;for(let i=0;i<32;i++){"
        "if(i&1)delete a[0];else a[0]=1;s+=a[5]+a[9]}return s})()", 160)
    for name, op, expected in (("hit", "n+=a.field11", 352), ("miss", "n+=a.missing===undefined", 32),
                               ("delete", "delete a.field7;n+=a.field7===undefined", 32)):
        pool["wide-"+name] = ("(function(){let a={},n=0;for(let i=0;i<16;i++)a['field'+i]=i;"
                              "for(let i=0;i<32;i++){"+op+"}return n})()", expected)
    return {k: pool[k] for k in PROBES[flag].split()}


def measure(root, flag, reverse, extra=False):
    suffix = ".exe" if os.name == "nt" else ""
    paths = []
    records = []
    for variant in (flag, None):
        path = op_build.prepare.ROOT / "target" / (variant or "") / "release" / ("measure-ruvex"+suffix)
        record, = op_identity.build_records([path])
        if record["build"] != op_build.fingerprint(op_build.prepare.OUT/"ruvex", "ruvex", disable=variant):
            raise ValueError("stale adapter")
        records.append(record)
        paths.append(path)
    work = shortcut_controls.controls(flag) if extra else cases(flag)
    env = op_identity.environment()
    root.mkdir(parents=True, exist_ok=False)
    local = []
    for binary, name in zip(paths, ("disabled", "default")):
        target = root / (name+suffix)
        target.write_bytes(binary.read_bytes())
        target.chmod(0o700)
        local.append(target)
    folders = []
    for first in range(0,16,2):
        folder = root / f"trials-{first:02}"
        engine_matrix.run_trials(folder, local[::-1] if reverse else local, work, list(work), first, first+2)
        folders.append(folder)
    if env != op_identity.environment() or any(
            op_identity.digest(p.read_bytes()) != r["binary"] for p,r in zip(local,records)):
        raise ValueError("environment or binary changed")
    rows = engine_report.summarize(Path(), folders, paired=("disabled","default"),
                                   operation_suite=((k,*v) for k,v in work.items()))
    summary = dict(flag=flag, extra=extra, reverse=reverse, environment=env, builds=records,
                   sizes=[p.stat().st_size for p in local], results=rows)
    (root/"summary.json").write_text(json.dumps(summary,allow_nan=False), encoding="ascii")
    print(flag, {k:round(r["paired"]["ratio"],3) for k,r in rows.items()}, flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--flag", choices=PROBES)
    parser.add_argument("--reverse", action="store_true")
    parser.add_argument("--extra", action="store_true")
    args = parser.parse_args()
    if args.extra and not args.flag:
        parser.error("additional controls require a single flag")
    for flag in ([args.flag] if args.flag else PROBES):
        measure(args.root / flag, flag, args.reverse, args.extra)
