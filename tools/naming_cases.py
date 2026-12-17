"""Function identity, computed names, parameter scopes and simple local calls."""


def corpus():
    rows = []
    for n in (0, 1, 2, 3, 6, 13, 17, 41):
        samples = [
            ("let a=function(){};a.name==='a'?@:-1", n),
            ("let g=function f(){return ()=>f};let h=g();g=null;h().name==='f'?@+1:-1", n + 1),
            ("let o={['k'+@]:()=>@};o['k'+@].name==='k'+@?o['k'+@]():-1", n),
            ("let i=@;let o={get [++i](){return 0},set [i](v){}};"
             "let d=Object.getOwnPropertyDescriptor(o,i);"
             "d.get.name==='get '+i&&d.set.name==='set '+i?i:-1", n + 1),
            ("function f(){}let d=Object.getOwnPropertyDescriptor(f,'name');"
             "d.configurable&&!d.enumerable&&!d.writable&&delete f.name?@:-1", n),
            ("let f=()=>0;Object.defineProperty(f,'name',{value:@});f.name", n),
            ("function f(x=()=>@){return x.name==='x'?x():-1}f()", n),
            ("function f(a=@,b=()=>++a,c=b()){var a;return c+a}f()", 2 * n + 2),
            ("function f(g=()=>arguments[1]){let arguments=0;return g}f(undefined,@)()", n),
            ("let x=@;function f(g=()=>()=>x){var x=-1;return g}f()()()", n),
            ("function f(a=()=>b,b=a()){return -1}try{f()}catch(e){e instanceof ReferenceError?@:-1}", n),
            ("function f(a=()=>this.v){return a}f.call({v:@})()", n),
            ("'use strict';function run(){function id(a){return a}let n=@;return id(++n,n=0)+n}run()", n + 1),
            ("'use strict';function run(){function read(){return x}let x=0;return read(x=@)}run()", n),
            ("'use strict';function run(){function read(){return x}let x=@;{let x=-1;return read()}}run()", n),
            ("'use strict';function run(){function id(x){return x}id=()=>@;return id(-1)}run()", n),
        ]
        rows.extend((source.replace("@", str(n)), str(value)) for source, value in samples)
    return rows
