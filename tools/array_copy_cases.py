"""Exact completions for array copying, splicing and discarded values."""


def corpus():
    rows = []
    for n in (0, 1, 2, 7, 15, 31, 63, 127):
        for program, expected in [
            ("let r=[,@,9].slice(0,-1);0 in r?300:r[1]", n),
            ("Array.prototype.slice.call({length:9007199254740991,9007199254740990:@},-1)[0]", n),
            ("let a=[1,@];class R extends Array{}a.constructor={[Symbol.species]:R};let b=a.slice(-1);b instanceof R?b[0]:300", n),
            ("let a=[0,@];Object.defineProperty(a,0,{get(){a[1]++;return 1}});a.slice()[1]", n+1),
            ("let a=[0,@,2];let r=a.splice(0,2);r[1]+a[0]", n+2),
            ("let a=[,@];a.splice(0,0,1,2);2 in a?300:a[3]", n),
            ("let a=[@,2];let r=a.splice(0,void 0);a[0]+r.length", n),
            ("let a=[1,2,@];Object.defineProperty(a,1,{writable:false});try{a.splice(0,1)}catch(e){if(!(e instanceof TypeError))throw e}a[0]+a[2]", n+2),
            ("let o={length:3,1:@,2:1,set 0(x){this.v=x;return 300}};Array.prototype.splice.call(o,0,1);o.v+o[1]", n+1),
            ("let a=[,@];let b=[3].concat(a);1 in b?300:b[2]", n),
            ("let o={0:@,length:1,[Symbol.isConcatSpreadable]:true};[].concat(o)[0]", n),
            ("let a=[@];a[Symbol.isConcatSpreadable]=false;[].concat(a)[0][0]", n),
            ("let a=[@];let o={get [Symbol.isConcatSpreadable](){a[0]++;return false}};[].concat(o,a)[1]", n+1),
            ("let a=[@];let b=[,];Array.prototype[0]=a[0];b.concat()[0]", n),
            ("let v=@;let o={get x(){return v++}};void o.x===undefined?v:300", n+1),
            ("let v=@;try{void missingName}catch(e){if(e instanceof ReferenceError)v++}v", n+1),
        ]:
            rows.append((program.replace("@", str(n)), str(expected)))
    return rows
