"""Formal patterns, argument preservation and entry-time completions."""


def corpus():
    rows = []
    for n in (0, 1, 2, 7, 15, 31, 63, 127):
        for program, expected in [
            ("function f([x,y]){return x+y}f([@,2])", n+2),
            ("function f({x,y=x+1}){return y}f({x:@})", n+1),
            ("function f(a,[b,{c}],d){return a+b+c+d}f(2,[@,{c:3}],4)", n+9),
            ("function f([a,b],{},c=a+1){return c+b}f([@,2],{})", n+3),
            ("let o={m([a],{b=a+2}){return b}};o.m([@],{})", n+2),
            ("let v=0,o={set x({a}){v=a}};o.x={a:@};v", n),
            ("(({a},[b=a+2]=[])=>b)({a:@})", n+2),
            ("function f(x,...[a,b=x+2]){return a+b}f(@,1)", n+3),
            ("function f({k,[k]:a,...r}){return a+r.x}f({k:'v',v:@,x:2})", n+2),
            ("function f([a],b){b=0;return a+arguments[1]}f([@],2)", n+2),
            ("function f({x},y,{z=1}){}f.length+@", n+3),
            ("function f([a,g=()=>a]){var a=2;return a+g()}f([@])", n+2),
            ("function f({g=()=>a},a){return g}f({},@)()", n),
            ("let n=@;function f([a=b,b]){}try{f([])}catch(e){if(e instanceof ReferenceError)n++}n", n+1),
            ("let n=@;function f([a]){return a+n}f({[Symbol.iterator](){return this},next(){return {value:2}},return(){n++;return {}}})", n+3),
            ("let n=@;function f({x},y=(n=0)){n=1}try{f(null)}catch(e){if(e instanceof TypeError)n+=2}n", n+2),
        ]:
            rows.append((program.replace("@", str(n)), str(expected)))
    return rows
