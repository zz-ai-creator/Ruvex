"""Synchronous generator completions across calls, suspension and unwinding."""


def corpus():
    rows = []
    for n in (0, 1, 2, 7, 15, 31, 63, 127):
        for program, expected in [
            ("function* g(){yield @}g().next(7).value", n),
            ("function* g(){return (yield 1)+@}let t=g();t.next();t.next(2).value", n+2),
            ("let o={x:@,*g(){yield this.x}};o.g().next().value", n),
            ("function* f(){yield @;return 2}function* g(){return 3+(yield* f())}let t=g();t.next().value+t.next().value", n+5),
            ("function* g(){try{yield 0}catch(e){return e+@}}let t=g();t.next();t.throw(3).value", n+3),
            ("function* g(){try{yield 1}finally{yield @}}let t=g();t.next();t.return(2).value+t.next().value", n+2),
            ("function* g(){yield @;yield @+1}let a=[...g()];a[0]+a[1]", 2*n+1),
            ("let x=@;function* g(){try{yield 0}finally{x++}}for(let i of g()){break}x", n+1),
            ("let x=@;function* g(a=++x){x++;yield a}let t=g();x", n+1),
            ("function* g(x){yield ()=>x;x++}let t=g(@);let f=t.next().value;t.next();f()", n+1),
            ("class C{#x=@;*g(){yield this.#x}}new C().g().next().value", n),
            ("let x=@;function* g(){x=0;yield 1}let t=g();t.return(2).value+x", n+2),
            ("function* g(){try{t.next()}catch(e){yield e instanceof TypeError?@:900}}let t=g();t.next().value", n),
            ("function* g(x){yield x;yield ++x}let a=g(@),b=g(3);a.next();b.next().value+a.next().value", n+4),
            ("let o={*[Symbol.iterator](){yield @}};function* g(){yield* o}g().next().value", n),
            ("let v=@;function* g(){v+=(yield 3);return v}let t=g();t.next();t.next(4).value", n+4),
        ]:
            rows.append((program.replace("@", str(n)), str(expected)))
    return rows
