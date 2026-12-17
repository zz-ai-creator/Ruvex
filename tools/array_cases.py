"""Independent array Scripts with scalar outcomes and explicit error phases."""
import random


FIXED = [
    ("[].length", "0"),
    ("[,,].length", "2"),
    ("[1,].length", "1"),
    ("[,1,,].length", "3"),
    ("0 in [,]", "false"),
    ("0 in [undefined]", "true"),
    ("[,][0]===undefined", "true"),
    ("[1,2][1]", "2"),
    ("let i=0;let a=[i++,i++,i++];a[2]*10+i", "23"),
    ("let a=[[42]];a[0][0]", "42"),
    ("let a=[];a[0]=a; a===a[0]", "true"),
    ("let a=[{x:41}];let b=a[0];++b.x;a[0].x", "42"),
    ("let a=[1];a[0]=42n;a[0]", "42n"),
    ("let a=[1];delete a[0];a.length", "1"),
    ("let a=[1];delete a[0];0 in a", "false"),
    ("let a=[];delete a.length", "false"),
    ("'use strict';let a=[];delete a.length", "runtime-TypeError"),
    ("let a=[];a.length=5;4 in a", "false"),
    ("let a=[1,2,3];a.length=1;1 in a", "false"),
    ("let a=[1,2,3];a.length=1;a.length=3;2 in a", "false"),
    ("let a=[1,2,3];a.length=1;a[0]", "1"),
    ("let a=[42];a.length=-0;1/a.length", "Infinity"),
    ("let a=[1,2];a.length='1';a.length===1", "true"),
    ("let a=[];a.length=null;a.length", "0"),
    ("let a=[];a.length=true;a.length", "1"),
    ("let a=[];a.length=1n", "runtime-TypeError"),
    ("let a=[];a.length=NaN", "runtime-RangeError"),
    ("let a=[];a.length=Infinity", "runtime-RangeError"),
    ("let a=[];a.length=1.5", "runtime-RangeError"),
    ("let a=[];a.length=-1", "runtime-RangeError"),
    ("let a=[];a.length=4294967296", "runtime-RangeError"),
    ("let a=[];a.length=4294967295;a.length", "4294967295"),
    ("let a=[];a[4294967294]=1;a.length", "4294967295"),
    ("let a=[];a[4294967295]=1;a.length", "0"),
    ("let a=[];a[4294967294]=1;a.length=1;4294967294 in a", "false"),
    ("let a=[];a['01']=1;a['-0']=1;a['1.0']=1;a[-1]=1;a.length", "0"),
    ("let a=[];a[-0]=1;a.length", "1"),
    ("let a=[];a[2n]=42;a.length", "3"),
    ("let a=[1];a.x=42;a.length=0;a.x", "42"),
    ("let a={...[1,,3]};'length'in a", "false"),
    ("let a={...[1,,3]};1 in a", "false"),
    ("let a={...[1,,3]};a[2]", "3"),
    ("let a=[1,2];let i=0;a[i++]+=41;a[0]*i", "42"),
    ("[missing, 1n/0n]", "runtime-ReferenceError"),
    ("let a=[1];let b=a;b[4]=42;a.length", "5"),
    ("let p={1:42};let a=[,,];a.__proto__=p;a[1]", "42"),
    ("let a=[];a.__proto__={set 0(x){this.y=x}};a[0]=42;a.y+a.length", "42"),
    ("let a=[1,,3];let b=[...a];1 in b", "true"),
    ("[...[1,2],,...[3]].length", "4"),
    (r"[...'\u{1f642}'].length", "1"),
    ("[...null]", "runtime-TypeError"),
    ("[...{}]", "runtime-TypeError"),
    ("function f(...a){return a.length}f()", "0"),
    ("function f(x,...a){return x+a[0]}f(40,2)", "42"),
    ("function f(...a){a[0]=0;return arguments[0]}f(42)", "42"),
    ("function f(x,...a){arguments[0]=0;return x}f(42)", "42"),
    ("function f(x,...a){}f.length", "1"),
    ("let f=(...a)=>a[1];f(0,42)", "42"),
    ("function f(x,y){return x+y}f(...[40,2])", "42"),
    ("function f(){return arguments.length}f(...[,,])", "2"),
    ("function f(a,b,c){return a+b+c}f(39,...[1],2)", "42"),
    ("function f(x){return x}f(...null)", "runtime-TypeError"),
    ("let a=[40,2];a.push(0);a.length", "3"),
    ("[40,2].pop()", "2"),
    ("Array.isArray([])", "true"),
    ("Array.isArray({length:0})", "false"),
    ("let a=[0,1,2];Object.defineProperty(a,'1',{configurable:false});a.length=0;a.length", "2"),
    ("let a=[];Object.defineProperty(a,'length',{writable:false});a[1]=42;a.length", "0"),
    ("'use strict';let a=Object.freeze([]);a[0]=0", "runtime-TypeError"),
    ("let a=[]; a.length={valueOf(){return 2}};a.length", "2"),
]


def corpus():
    samples = FIXED.copy()
    rng = random.Random(708213)
    for i in range(128-len(samples)):
        length, index, value = rng.randrange(70), rng.randrange(100), rng.randrange(1, 900)
        prefix = f"let a=[];a.length={length};a[{index}]={value};"
        if i % 4 == 0:
            expr, result = "a.length", max(index+1, length)
        elif i % 4 == 1:
            expr, result = f"delete a[{index}];a.length", max(index+1, length)
        elif i % 4 == 2:
            expr, result = f"a.length={length};{index} in a", str(index < length).lower()
        else:
            expr, result = f"let b={{...a}};b[{index}]+a.length", value+max(index+1, length)
        samples.append((prefix+expr, str(result)))
    return samples
