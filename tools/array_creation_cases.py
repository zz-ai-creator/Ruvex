"""Array factory, callback and species behavior with independent numeric expectations."""


def corpus():
    rows = []
    for n in (0, 1, 2, 7, 15, 31, 63, 127):
        for program, expected in [
            ("function* g(){yield @;yield 2}Array.from(g(),(v,i)=>v+i).reduce((a,b)=>a+b)", n+3),
            ("let a=Array.of(@);a[0]+a.length", n+1),
            ("function C(n){this.size=n}let a=Array.of.call(C,@,1);a.size+a[0]", n+2),
            ("function C(){this.size=arguments.length}let a=Array.from.call(C,[@]);a[0]+a.size", n),
            ("function C(n){this.size=n}let a=Array.from.call(C,{length:1,0:@});a[0]+a.size", n+1),
            ("let x=@;function* g(){try{yield 1}finally{x++}}try{Array.from(g(),()=>{throw 2})}catch(e){x+=e}x", n+3),
            ("let a=Array.from({length:2},(x,i)=>x===undefined?@+i:300);a[1]", n+1),
            ("Array.from('ab',function(x,i){return this.v+i},{v:@})[1]", n+1),
            ("let a=[,@].map((x,i)=>x+i);0 in a?300:a[1]+a.length", n+3),
            ("let a=[,@];a.filter((x,i,s)=>{s[i]=2;return true})[0]", n),
            ("class A extends Array{}let a=new A(@,1).map(x=>x+2);a instanceof A?a[0]:300", n+2),
            ("function C(n){this.size=n}let a=[@,2];a.constructor={[Symbol.species]:C};let b=a.filter((v,i)=>!i);b[0]+b.size", n),
            ("function C(n){this.size=n}let a=[@,2];a.constructor={[Symbol.species]:C};let b=a.map(x=>x);b[0]+b.size", n+2),
            ("let a=[@];a.constructor={[Symbol.species]:Uint8Array};a.map(x=>({valueOf(){return x+1}}))[0]", n+1),
            ("Array.prototype.filter.call({0:@,1:2,length:2},function(x,i){return this.pos===i},{pos:0})[0]", n),
            ("let a=[@,0];Object.defineProperty(a,1,{get(){return this[0]+1}});a.map(v=>v+1)[1]", n+2),
        ]:
            rows.append((program.replace("@", str(n)), str(expected)))
    return rows
