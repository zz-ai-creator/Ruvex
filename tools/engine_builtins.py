"""Composite operations on small inputs, including allocation and validation costs."""
from engine_types import TRIPS


def operations():
    a = "let a=[1,2,3,4];"
    m = 'let m=new Map([["x",1],["y",2]]);'
    t = 'let t="one two three";'
    o = 'let o={x:1,y:2};'
    for name, setup, body, answer in (
        ("json-parse", 'let t=\'{"a":[1,2,3],"b":true}\';', "let x=JSON.parse(t);s+=x.b?x.a[2]:0", 96),
        ("json-write", o, 'o.x=i;s+=JSON.stringify(o).length', 438),
        ("json-roundtrip", a, 'a[0]=i;s+=JSON.parse(JSON.stringify(a))[0]', 496),
        ("map-read", m, 's+=m.get(i&1?"x":"y")', 48),
        ("map-update", m, 'm.set("y",i);s+=m.get("y")', 496),
        ("map-churn", m, 'm.set(i,i);s+=m.delete(i)?m.size:0', 64),
        ("set-insert", "let a=new Set();", "a.add(i&3);s+=a.size", 122),
        ("set-has", "let a=new Set([0,1]);", "s+=a.has(i&3)?1:0", 16),
        ("weakmap-read", o+"let m=new WeakMap();m.set(o,2);", "s+=m.get(o)", 64),
        ("array-map", a, "s+=a.map(n=>n+1)[i&3]", 112),
        ("array-filter", a, "s+=a.filter(n=>n&1).length", 64),
        ("array-reduce", a, "s+=a.reduce((x,y)=>x+y,0)", 320),
        ("array-sort", a, "s+=a.slice().sort((x,y)=>y-x)[0]", 128),
        ("array-for-of", a, "for(let n of a)s+=n", 320),
        ("array-destructure", a, "let [x,,y]=a;s+=x+y", 128),
        ("array-spread", a, "s+=[...a,i][4]", 496),
        ("object-rest", o, "let {x,...r}=o;s+=r.y", 64),
        ("object-spread", o, "let r={...o,x:i};s+=r.x+r.y", 560),
        ("object-keys", o, "s+=Object.keys(o).length", 64),
        ("object-entries", o, "s+=Object.entries(o)[1][1]", 64),
        ("object-descriptor", o, "s+=Object.getOwnPropertyDescriptor(o,'y').value", 64),
        ("string-split", t, 's+=t.split(" ")[2].length', 160),
        ("string-replace", t, 's+=t.replace("two","2").length', 352),
        ("string-find", t, 's+=t.indexOf("three")', 256),
        ("regexp-test", t+'let r=/tw[a-z]/;', "s+=r.test(t)?1:0", 32),
        ("regexp-capture", t+'let r=/(t[a-z]+)/;', "s+=r.exec(t)[1].length", 96),
        ("function-closure", "let f=x=>y=>x+y;", "s+=f(i)(2)", 560),
        ("function-rest", "function f(...args){return args[1]}", "s+=f(1,i,3)", 496),
        ("function-construct", "class A{constructor(x){this.x=x}}", "s+=new A(i).x", 496),
        ("function-throw", "", "try{throw i}catch(e){s+=e}", 496),
        ("buffer-view", "let v=new DataView(new ArrayBuffer(8));", "v.setInt32(0,i,true);s+=v.getInt32(0,true)", 496),
        ("math-imul", "", "s+=Math.imul(i,3)", 1488),
    ):
        yield name, ("(function(){let s=0;" + setup +
                     f"for(let i=0;i<{TRIPS};i++){{{body}}}return s}})()"), answer
