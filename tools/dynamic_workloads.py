"""Installed code, lexical scope and pool relocation with a fresh task per run."""

CASES = {
    'eval-once':("(function(x){return eval('x+2')})(40)",42),
    'eval-repeat':("(function(){let x=0;for(let i=0;i<64;i++)eval('x+=1');return x})()",64),
    'eval-loop':("eval('(function(){let x=0;for(let i=0;i<256;i++)x+=i;return x})()')",32640),
    'eval-nested':("(function(x){return eval('function f(a){return a+2} f(x)')})(40)",42),
    'constructor-loop':("(function(){let f=Function('x','return x+1');let a=0;for(let i=0;i<128;i++)a=f(a);return a})()",128),
    'many-units':("(function(){let a=0;for(let i=0;i<16;i++)a+=Function('return '+i)();return a})()",120),
    "indirect-eval": ("(0,eval)('var x=40; x+2')", 42),
    "retained-closures": ("(function(){let a=eval('(x)=>x+1'),b=eval('(x)=>x*2');return b(a(20))})()", 42),
    "bigint-pools": ("(function(){let a=41n;return Number(a+eval('let b=3n;b-2n'))})()", 42),
    "text-pools": ("(function(){let a='x';return eval('let o={word:a};o.word.length')+41})()", 42),
    "template-site": ("(function(){let f=Function('x','return `v${x}`');return f(42)==='v42'?42:0})()", 42),
    "handler": ("(function(){try{eval('throw 42')}catch(e){return e}})()", 42),
    "derived": ("(function(){class A{constructor(x){this.x=x}}return eval('class B extends A{};new B(42).x')})()", 42),
}
