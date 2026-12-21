"""Destructuring references, exceptional completions and catch parameter scope."""


def corpus():
    rows = []
    for n in (0, 1, 2, 7, 15, 31, 63, 127):
        for program, expected in [
            ("let x;[x]=[@];x", n),
            ("let x;({x=@}={});x", n),
            ("let a,b;[[a],{x:b=a+2}]=[[@],{}];b", n+2),
            ("let k=Symbol(),x,r;({[k]:x,...r}={[k]:@,y:1});k in r?-1:x+r.y", n+1),
            ("let src=[@],copy=src;let r=[src]=src;r===copy?src+2:-1", n+2),
            ("let o={},i=0;[o[i++]=@]=[];o[0]+i", n+1),
            ("let o={},i=0;({a:o[i++]}={get a(){return @+i}});o[0]", n+1),
            ("let o={},i=0;[o[i++]]={[Symbol.iterator](){return this},next(){return {value:@+i}}};o[0]", n+1),
            ("let n=@,o={set x(v){throw v}};try{[o.x]={[Symbol.iterator](){return this},next(){return {value:2}},return(){n++;return {}}}}catch(e){n+=e}n", n+3),
            ("let x,s=0;for([x] of [[@],[2]])s+=x;s", n+2),
            ("let x;for({x=@} of [{}]){}x", n),
            ("try{throw {n:@}}catch({n}){n}", n),
            ("try{throw [@]}catch([x,y=x+1]){y}", n+1),
            ("let a=@;try{throw []}catch([x=a]){let a=3;x}", n),
            ("let f;try{throw [@]}catch([x,g=()=>x]){x+=2;f=g}f()", n+2),
            ("let n=@;try{try{throw null}catch({}){n=1}finally{n++}}catch(e){if(e instanceof TypeError)n+=2}n", n+3),
        ]:
            rows.append((program.replace("@", str(n)), str(expected)))
    return rows
