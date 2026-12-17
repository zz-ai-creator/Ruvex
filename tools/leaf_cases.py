"""Direct return expressions and observable controls for ordinary calls."""


def corpus():
    rows = []
    for n in (0, 1, 2, 5, 9, 17, 40, 63):
        samples = [
            ("function f(x){return x+1}f(@)", n + 1),
            ("function f(x,y){return x*2-y}let i=@;f(++i,i++,i=0)+i", n + 1),
            ("function f(x){return x+x+x}let i=@;f(i++,i=0)", 3 * n),
            ("function f(x,y){return y===x}f(@)?-1:@", n),
            ("function f(x,x){return x}f(@)===undefined?f(-1,@):-1", n),
            ("function f(x){return -~x}f(@)", n + 1),
            ("function f(x){return x+1}let s=@;try{f(1n,s++)}catch(e){e instanceof TypeError?s:-1}", n + 1),
            ("function f(x){return x+1}let s=@;f({valueOf(){return ++s}},s+=2)", n + 4),
            ("function f(x){return 1}let s=@;try{f({get x(){throw ++s}}.x)}catch(e){e+s}", 2 * n + 2),
            ("function f(x){return x+1}let alias=f;f=x=>x+2;alias(@)+f(@)", 2 * n + 3),
            ("function f(x){return x+1}let a=f(@);{let f=x=>x-1;a+=f(@)}a", 2 * n),
            ("function f(x){return x+1}function g(){return f}g()(@)", n + 1),
            ("function f(x){return x+1}f(...[@])", n + 1),
            ("function f(x){return x+1}new f(@) instanceof f?@:-1", n),
            ("function outer(x){function f(a){return 1+a}return f(x)+f(x)}outer(@)", 2 + 2 * n),
            ("'use strict';function outer(x){function f(a){return a*a}return f(x++,x=0)}outer(@)", n * n),
        ]
        rows.extend((source.replace("@", str(n)), str(value)) for source, value in samples)
    return rows
