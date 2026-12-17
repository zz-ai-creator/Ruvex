"""Closed Script inputs exercising observable function and call behavior."""
import random

FIXED = [
    ("function f(){return 42} f()", "42"),
    ("f(40,2); function f(a,b){return a+b}", "42"),
    ("let f=function(){return 42}; f()", "42"),
    ("(function twice(a){return a+a})(21)", "42"),
    ("let f=()=>42; f()", "42"),
    ("let f=(a,b)=>a+b; f(1,41)", "42"),
    ("let f=function(){}; f()", "undefined"),
    ("function f(){return\n42}f()", "undefined"),
    ("function f(x){return; missing;}f(0)", "undefined"),
    ("function f(a,b){return b}f(1)", "undefined"),
    ("function f(a=42){return a} f(undefined)", "42"),
    ("function f(a=42){return a} f(null)", "null"),
    ("function f(a,b=a+1){return b}f(41)", "42"),
    ("function f(a=b,b=42){return b}f()", "runtime-ReferenceError"),
    ("function f(a,a){return a}f(42,10)", "10"),
    ("'use strict';function f(a,a){return a}f(1,2)", "parse-SyntaxError"),
    ("function f(a=42){'use strict';return a}f()", "parse-SyntaxError"),
    ("function f(a){let a=0; return a} f(42)", "parse-SyntaxError"),
    ("function f(a){var a; return a} f(42)", "42"),
    ("function f(){return x; var x=2} f()", "undefined"),
    ("function f(){return x;let x} f()", "runtime-ReferenceError"),
    ("function f(){return arguments.length}f(1,2,3)", "3"),
    ("function f(a){arguments[0]=42;return a}f(0)", "42"),
    ("function f(a){'use strict';arguments[0]=42;return a}f(0)", "0"),
    ("function f(a=0){arguments[0]=42;return a}f(1)", "1"),
    ("function f(x,...args){return x+args.length}f(40,1,2)", "42"),
    ("function f(x,y){return x+y}f(...[2,40])", "42"),
    ("function f(a,b){return a*10+b} let x=4;f(x,x=2)", "42"),
    ("function f(x){return x}let a=0; f(a++,a++); a", "2"),
    ("let f=1; f(missing)", "runtime-ReferenceError"),
    ("let f=null; f(1n/0n)", "runtime-RangeError"),
    ("let f=0; f()", "runtime-TypeError"),
    ("missing(1n/0n)", "runtime-ReferenceError"),
    ("let o=null; o.f(missing)", "runtime-TypeError"),
    ("let o={}; o.f(missing)", "runtime-ReferenceError"),
    ("let o={}; o.f()", "runtime-TypeError"),
    ("function f(x){return x} let g=f; g===f", "true"),
    ("function make(){return function(){}} make()!==make()", "true"),
    ("function f(){return this===undefined} f()", "false"),
    ("'use strict';function f(){return this===undefined} f()", "true"),
    ("let o={x:42,f(){return this.x}}; (o.f)()", "42"),
    ("let o={x:42,f(){'use strict';return this}}; let g=o.f;g()===undefined", "true"),
    ("let o={x:42,f(){return this.x}}; let p={__proto__:o,x:6};p.f()", "6"),
    ("let o={x:42,f(){return this.x}};o['f'](o={x:0})", "42"),
    ("let o={x:42}; o.f=function(){return this.x}; o.f(o.f=0)", "42"),
    ("let o={get x(){return 42}}; o.x", "42"),
    ("let o={set x(v){this.y=v}};o.x=42;o.y", "42"),
    ("let p={get x(){return this.y}}; let o={__proto__:p,y:42};o.x", "42"),
    ("let p={set x(v){this.y=v}}; let o={__proto__:p};o.x=42;o.y", "42"),
    ("let i=0; let a={get x(){return ++i}}; let o={...a}; o.x+i", "2"),
    ("let i=0;let a={get x(){i++;return 41},set x(v){i+=v}};a.x++;i", "43"),
    ("let x=1;function f(){x+=40;return ++x}f()", "42"),
    ("let x=1;function f(){return x}{let x=42;f()}", "1"),
    ("function outer(x){return function(y){return x+y}} outer(40)(2)", "42"),
    ("function make(x){return ()=>++x} let a=make(1),b=make(2); a()+b()+a()", "8"),
    ("function f(x){return x?x*f(x-1):1} f(6)", "720"),
    ("let f=function fact(x){return x?x*fact(x-1):1}; f(6)", "720"),
    ("function a(n){return n?b(n-1):1}function b(n){return n?a(n-1):0}a(7)", "0"),
    ("function C(x){this.x=x} let a=new C(42);a.x", "42"),
    ("function C(){return {x:42}} (new C()).x", "42"),
    ("let f=()=>0; new f()", "runtime-TypeError"),
    ("function f(a,b,c){} f.length", "3"),
    ("function f(a,b=1,c){} f.length", "1"),
    ("function f(){return 42n} f()===42n", "true"),
]


def corpus():
    cases = FIXED.copy()
    rng = random.Random(237409)
    for i in range(128 - len(cases)):
        a, b, c = (rng.randint(-150, 150) for _ in range(3))
        if i % 4 == 0:
            src = f"function f(x,y){{return x*y+({c})}}f({a},{b})"
            result = a*b+c
        elif i % 4 == 1:
            src = f"let o={{x:{a},f(y){{return this.x+y}}}};o.f({b})+({c})"
            result = a+b+c
        elif i % 4 == 2:
            src = f"function f(x){{return y=>x*y}} let g=f({a});g({b})-g({c})"
            result = a*b-a*c
        else:
            src = f"let x={a};function f(){{return x++}}function g(a,b){{return a*b+({b})}}g(f(),f())"
            result = a*(a+1)+b
        cases.append((src, str(result)))
    return cases
