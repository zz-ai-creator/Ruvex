"""Frozen, isolated Script cases for object representation and property operations."""
import random

FIXED = [
    ("({}).missing", "undefined"),
    ("({x:42}).x", "42"),
    ("let x=42; ({x}).x", "42"),
    ("let a={x:42}; a.x", "42"),
    ("let a={x:1,x:2}; a.x", "2"),
    ("let a={x:1}; a.x=42", "42"),
    ("const a={}; a.x=42; a.x", "42"),
    ("let a={x:2}; let b=a; b.x=42; a.x", "42"),
    ("let a={}; let b={}; a===b", "false"),
    ("let a={}, b=a; b===a", "true"),
    ("let a={}; a.self=a; a.self.self===a", "true"),
    ("let a={x:1}; a.x={x:42}; a.x.x", "42"),
    ("let a={x:'ab'+'cd'}; a.x.length", "4"),
    ("let a={x:2n**70n}; a.x>>60n", "1024n"),
    ("let a={x:1}; let b={x:2}; a.x=(a=b).x; a===b", "true"),
    ("let a={}, b=a; a[(a={}) && 'k']=42; b.k", "42"),
    ("let n=0; ({[(n=n+1)]:n,[(n=n+1)]:n})[2]", "2"),
    ("let a={'a.b':42}; a['a'+'.b']", "42"),
    ("({true:1,null:2,false:3}).null", "2"),
    ("({[-0]:42})[0n]", "42"),
    ("({0:1,'-0':2})[-0]", "1"),
    ("({[1n]:42})['1']", "42"),
    ("({[null]:42}).null", "42"),
    ("({['__proto__']:42}).__proto__", "42"),
    ("({__proto__:null}).toString", "undefined"),
    ("({__proto__:null,__proto__:null})", "parse-SyntaxError"),
    ("let a={x:1}; let b={__proto__:a}; a.x=42; b.x", "42"),
    ("let a={x:1}, b={__proto__:a}; b.x=42; a.x", "1"),
    ("let a={x:1}, b={__proto__:a,x:2}; delete b.x; b.x", "1"),
    ("let a={x:0}; 'x' in a", "true"),
    ("let a={}; a.x=1; delete a.x; 'x' in a", "false"),
    ("let a={x:1}; a.x+(a.x=2)", "3"),
    ("let a={x:2}; a.x+=(a.x=40); a.x", "42"),
    ("let a={x:41}; a.x++; a.x", "42"),
    ("let a={x:1}; ({...a,x:42}).x", "42"),
    ("let a={x:1}; a.x=missing", "runtime-ReferenceError"),
    ("let a={x:null}; a.x.y", "runtime-TypeError"),
    ("let a={}; a.x.y=2", "runtime-TypeError"),
    ("let a={x:0}; a.x=1n/0n", "runtime-RangeError"),
    ("let a={x:1}; {const a={x:2};a.x=3;} a.x", "1"),
    ("const a={}; a={}", "runtime-TypeError"),
    ("let a={x:a}", "runtime-ReferenceError"),
    ("let a={get x(){return 42}}; a.x", "42"),
    ("let a={set x(v){this.y=v}}; a.x=42; a.y", "42"),
    ("let a={get x(){return this.y}}; ({__proto__:a,y:42}).x", "42"),
    ("let a={x:42,f(){return this.x}}; a.f()", "42"),
    ("Object.hasOwn({x:undefined},'x')", "true"),
    ("Object.keys({2:1,1:2,x:3})[0]==='1'", "true"),
    ("let a={}; Object.defineProperty(a,'x',{value:2}); a.x=3; a.x", "2"),
    ("'use strict'; let a=Object.freeze({}); a.x=2", "runtime-TypeError"),
]


def corpus():
    rows = FIXED.copy()
    rng = random.Random(89212)
    for i in range(128-len(rows)):
        x, y = rng.randrange(-5000, 5000), rng.randrange(-5000, 5000)
        k = "k" + str(i)
        if i % 3 == 0:
            source = f"let a={{{k}:{x}}}, b=a; b.{k}=a.{k}+({y}); a['{k}']"
            answer = x+y
        elif i % 3 == 1:
            source = f"let a={{}}, b={{}}; a.{k}={x}; b.{k}={y}; a.{k}-b.{k}"
            answer = x-y
        else:
            source = f"let a={{['{k}']:{x}}}; let b={{v:a}}; b.v.{k}*({y})"
            answer = x*y
        rows.append((source, str(answer)))
    return rows
