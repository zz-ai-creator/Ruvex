"""Closed scripts for symbol identity, key order and protocol dispatch."""


def corpus():
    rows = []
    for n in range(1, 9):
        cases = [
            "let a=Symbol(n),b=Symbol(n);a!==b&&a.description===String(n)",
            "let a=Symbol.for(n);Symbol.for(String(n))===a&&Symbol.keyFor(a)===String(n)",
            "let a=Symbol(n),o=Object(a);o!==a&&o==a&&o.valueOf()===a",
            "let a=Symbol(n),b=Symbol(n),o={[a]:1,[b]:2};delete o[a];o[a]=n;"
            "Object.getOwnPropertySymbols(o)[1]===a&&o[a]===n",
            "let k=Symbol(n),o={[k]:n};o[n]=0;Object.keys(o).length===1&&o[k]===n",
            "let k=Symbol(n),o={get [k](){return this.v}};let p=Object.create(o);p.v=n;p[k]===n",
            "let k=Symbol(n),o={};Object.defineProperties(o,{[k]:{value:n}});"
            "Object.getOwnPropertyDescriptors(o)[k].value===n",
            "let k=Symbol(n),o={[k]:n};let p={...o};Object.freeze(p);!delete p[k]&&p[k]===n",
            "let k=Symbol(n),o={[k]:n};let x={[Symbol.toPrimitive](h){return h==='string'?k:0}};o[x]===n",
            "let o={get [Symbol.toStringTag](){return String(n)}};"
            "Object.prototype.toString.call(o)==='[object '+n+']'",
            "let k=Symbol(n),o={[k](){return n}};o[k].name==='['+n+']'&&o[k]()===n",
            "let o={[Symbol.hasInstance](x){return x===n}};n instanceof o",
            "let k={[Symbol.split](s,x){return x}};'a'.split(k,n)===n",
            "let o={[Symbol.iterator](){return [n,1].values()}};function f(x,y){return x+y}f(...o)===n+1",
            "let a=[n],i=a.entries();a[0]=n+1;i.next().value[1]===n+1&&i.next().done",
            "let a=new ArrayBuffer(n);a.constructor={[Symbol.species]:function(x){return new ArrayBuffer(x+1)}};"
            "a.slice().byteLength===n+1",
        ]
        rows.extend((f"let n={n};{case}?n+40:-1", str(n+40)) for case in cases)
    return rows
