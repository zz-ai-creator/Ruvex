"""Unicode identifier spelling with independent integer expectations."""


def corpus():
    rows = []
    for n in (0, 1, 2, 7, 15, 31, 63, 127):
        for program, expected in [
            ("let e\\u0301=@,é=2;é+é", n+2),
            ("let \\u{10400}=@;𐐀+3", n+3),
            ("let \\u2118=@;℘+1", n+1),
            ("let a\\u200c\\u200d=@;a‌‍+4", n+4),
            ("let ifπ=@;if\\u03c0+5", n+5),
            ("function f(\\u03b1){return ()=>α+2}f(@)()", n+2),
            ("let o={\\u0069f:@};o.if+2", n+2),
            ("let \\u03b1=@;let o={α};o.\\u03b1+3", n+3),
            ("let δ=@;\\u{3b4}+=2;δ", n+2),
            ("let \\u03bb=()=>@+3;λ.name==='λ'?λ():0", n+3),
            ("class C{c\\u006fnstructor(){this.v=@}}new C().v+2", n+2),
            ("class \\u0043{#\\u03b1(){return @+2}f(){return this.#α()}}new C().f()", n+2),
            ("class C{#℘=@;static f(o){return #\\u2118 in o?o.#\\u{2118}+1:0}}C.f(new C())", n+1),
            ("let {a:\\u03b2}={a:@};β+3", n+3),
            ("let Ω;[\\u03a9]=[@];Ω+1", n+1),
            ("let n=@;try{throw 2}catch(\\u03b5){n+=ε}n", n+2),
        ]:
            rows.append((program.replace("@", str(n)), str(expected)))
    return rows
