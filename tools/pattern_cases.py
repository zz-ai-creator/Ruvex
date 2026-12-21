"""Binding patterns with reordered evaluation, fresh bindings and iterator cleanup."""


def corpus():
    cases = []
    for n in (0, 1, 2, 7, 15, 31, 63, 127):
        for source, expected in [
            ("let [x=1,y=x+2]=[@];y", n + 2),
            ("let [a,,...b]=[@,0,3,4];a+b[1]", n + 4),
            ("let [[x],{y=x}]=[[@],{}];x+y", 2 * n),
            ("let [x=()=>y,y=@]=[];x()", n),
            ("let n=@;try{let [a=b,b]=[]}catch(e){if(e instanceof ReferenceError)n++}n", n + 1),
            ("let [x=()=>@]=[];x.name==='x'?x()+1:0", n + 1),
            ("let k='x';let {[k]:a,[a]:b}={x:'y',y:@};b", n),
            ("let n=0;let {x,...r}={get x(){return ++n},y:@};x+r.y+n", n + 2),
            ("let k=Symbol();let {[k]:x,...r}={[k]:@,y:1};(k in r)?-1:x+r.y", n + 1),
            ("let x=@;let {0:a,...r}='ab';r[1]==='b'&&!('0' in r)?x+3:0", n + 3),
            ("let a=[];for(const [x] of [[@],[3]])a.push(()=>x);a[0]()+a[1]()", n + 3),
            ("let n=@;for(let [a,b] in {xy:0})if(a==='x'&&b==='y')n+=7;n", n + 7),
            ("let n=@;let []={[Symbol.iterator](){return this},return(){n++;return {}}};n", n + 1),
            ("let n=@;let [,]={[Symbol.iterator](){return this},next(){return {get value(){n++}}},return(){n+=2;return {}}};n", n + 2),
            ("let n=@;try{let [x]={[Symbol.iterator](){return this},next(){throw 1},return(){n+=2}}}catch(e){n+=e}n", n + 1),
            ("let n=@;try{let [x=x]={[Symbol.iterator](){return this},next(){return {}},return(){n++;throw 1}}}catch(e){if(e instanceof ReferenceError)n+=2}n", n + 3),
        ]:
            cases.append((source.replace("@", str(n)), str(expected)))
    return cases
