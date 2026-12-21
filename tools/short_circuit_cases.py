"""Short-circuit evaluation with independently calculated integer results."""


def corpus():
    rows = []
    for n in (0, 1, 2, 7, 15, 31, 63, 127):
        for program, expected in [
            ("let x=null; x??=@; x", n),
            ("let x=@; (x??=1)", n),
            ("let x=@;x&&=x+2;x", n+2 if n else 0),
            ("let x=@;x||=7;x", n or 7),
            ("let x=@;null?.[x++].missing; x", n),
            ("let x=@;let o={};o.f?.(x++);x", n),
            ("let o={x:@,m(v){return this.x+v}};o?.m?.(3)", n+3),
            ("let o={x:@,m(){return this.x}};(o?.m)()", n),
            ("class A {#x=@; f(o){return o?.#x}}let a=new A();a.f(a)", n),
            ("let x=@;let o={get p(){x++;return null},set p(v){x+=v}};o.p??=2;x", n+3),
            ("let o={x:@};let v=o.x;delete o?.x&& !('x' in o)?v:200", n),
            ("let f=()=>({x:@});f?.()?.x", n),
            ("let s=@;let o={};o[s++]??=3;s+o[@]", n+4),
            ("let v=@; (v||null)??(v+1)", n or 1),
            ("let n=@;try{(null?.m)(n+=1)}catch(e){n+=2}n", n+3),
            ("let f;f??=()=>@;f.name==='f'?f():200", n),
        ]:
            rows.append((program.replace("@", str(n)), str(expected)))
    return rows
