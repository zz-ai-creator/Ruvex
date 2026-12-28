"""Uninterrupted call overhead. Aliases force real callable identities."""


def repeated(body, expr, expected):
    script = body + "let s=0;for(let i=0;i<1000;i++)s+=" + expr + ";s"
    return script, expected


CASES = {
    "id": ("function id(x){return x}id(42)", 42),
    "alias": ("function id(x){return x}let g=id;g(42)", 42),
    "method": ("let o={v:38,f(x){return this.v+x}};o.f(4)", 42),
    "arrow": ("let g=v=>v+2;g(40)", 42),
    "increment": ("function f(x){return x+1}f(41)", 42),
    "aliased_increment": ("function f(x){return x+1}let g=f;g(41)", 42),
    "twice": ("function f(x){return x+1}f(f(40))", 42),
    "aliased_twice": ("function f(x){return x+1}let g=f;g(g(40))", 42),
    "product": repeated("function f(x,y){return x*y-1}", "f(i,2)", 998000),
    "aliased_product": repeated("function f(x,y){return x*y-1}let g=f;", "g(i,2)", 998000),
    "precedence": repeated("function f(a,b,c){return a*(b+c)}", "f(i,2,1)", 1498500),
    "default": repeated("function f(a,b=2){return a+b}", "f(i)", 501500),
    "arguments": repeated("function f(x){return arguments[0]}", "f(i)", 499500),
    "closure": repeated("function f(x){return ()=>x+3}", "f(i)()", 502500),
    "parameter_write": repeated("function f(x){x++;return x}", "f(i)", 500500),
    "forward": repeated("function f(x){return x}let g=f;", "g.call(null,i)", 499500),
}


def parameter_reads(*, compare_spread=False):
    """Compare equal calls with formal, rest, array and arguments reads."""
    for n in (2, 4, 8):
        params = ",".join(f"x{i}" for i in range(n))
        args = ",".join(["i"] + ["1"] * (n - 1))
        end = n - 1
        for kind, signature, body in (
            ("formal", params, f"return x0+x{end}"),
            ("array", params, f"let a=[{params}];return a[0]+a[{end}]"),
            ("rest", "...a", f"return a[0]+a[{end}]"),
            ("arguments", params, f"return arguments[0]+arguments[{end}]"),
            ("strict", params, f"'use strict';return arguments[0]+arguments[{end}]"),
        ):
            if compare_spread:
                values = ",".join(["0"] + ["1"] * (n - 1))
                prefix = (f"(function(){{function f({signature}){{{body}}}"
                          f"let a=[{values}];let s=0;for(let i=0;i<500;i++){{a[0]=i;")
                for mode, operands in (("fixed", args), ("spread", "...a")):
                    source = prefix + f"s+=f({operands})}};return s}})()"
                    yield f"{mode}-{kind}-{n}", (source, 125250)
                continue
            source = (f"(function(){{function f({signature}){{{body}}}"
                      f"let s=0;for(let i=0;i<500;i++)s+=f({args});return s}})()")
            yield f"{kind}-{n}", (source, 125250)


PARAMETER_READS = dict(parameter_reads())
PARAMETER_SPREAD = dict(parameter_reads(compare_spread=True))
