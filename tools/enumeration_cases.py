"""Independent expected keys, side effects and binding lifetimes for for-in."""

import json


def corpus():
    rows = []
    for i, name in enumerate(("", "name", "01", "\0", "\ud800", "\U0001f331", "4294967295", "-0")):
        key = json.dumps(name)
        first = str(i + 1)
        second = str(i + 12)
        result = str(i + 42)
        indexed = f"{{[{key}]:0,{second}:1,{first}:1}}"
        ordered = json.dumps(first + second + name)
        pair = json.dumps(name + "z")
        aliases = f"{{[{key}]:0,z:0}}"
        value = json.dumps(" " * i + "\U0001f331")
        positions = json.dumps("".join(map(str, range(i + 2))))
        conditions = [
            f"let s='';for(var k in {indexed})s+=k;s==={ordered}&&k==={key}",
            f"let s='';for(let k in {aliases})s+=k;s==={pair}",
            f"let a=[,0,,1];a[{key}]=2;let s='';for(const k in a)s+=k;s==='13'+{key}",
            f"let s='';for(var k in {value})s+=k;s==={positions}",
            f"let n=0;for(var k in null)n++;for(k in undefined)n++;n==0",
            f"let p={{[{key}]:1,z:2}};let o=Object.create(p);o[{key}]=3;let s='';for(var k in o)s+=k;s==={pair}",
            f"let o=Object.create({aliases});Object.defineProperty(o,{key},{{value:0}});let s='';for(var k in o)s+=k;s==='z'",
            f"let n=0;let o={{}};Object.defineProperty(o,{key},{{get(){{n++}},enumerable:true}});for(var k in o)n+=2;n===2&&k==={key}",
            f"let a=[];for(let k in {aliases})a.push(()=>k);a[0]()==={key}&&a[1]()==='z'",
            f"let a=[];for(var k in {aliases})a.push(()=>k);a[0]()==='z'&&a[1]()==='z'",
            f"let n=0;function f(){{n++;return {indexed}}}for(var k in f())n++;n===4",
            f"let o={{}};let s='';for(o.key in {aliases})s+=o.key;s==={pair}&&o.key==='z'",
            f"let s='';for(var k in {indexed}){{try{{if(k==='{first}')continue;s+=k;break}}finally{{s+='!'}}}}s==='!{second}!'",
            f"let k='outer';let n=0;try{{for(let k in k)n++}}catch(e){{if(e instanceof ReferenceError)n=2}}n===2&&k==='outer'",
            f"let n=0;for(const k in {aliases}){{try{{k='x'}}catch(e){{if(e instanceof TypeError)n++}}}}n===2",
            f"let s='';for(var k in {aliases})for(var j in {{a:1,b:2}})s+=k+j;s==={json.dumps(name+'a'+name+'b'+'zazb')}",
        ]
        rows.extend((f"{condition}?{result}:-1", result) for condition in conditions)
    return rows
