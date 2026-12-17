"""Guest exceptions, completion routing and register aliasing at handlers."""


def corpus():
    rows = []
    for n in (0, 1, 2, 3, 6, 13, 17, 41):
        samples = [
            ("function f(x){try{throw x}catch(e){return e}}f(@)", n),
            ("let x=0;try{throw @}catch(e){x=e+1}finally{x+=2}x", n + 3),
            ("try{try{throw @}catch(x){throw x}}catch(y){y+1}", n + 1),
            ("try{try{throw @}finally{1}}catch(e){e}", n),
            ("let n=@;try{try{throw false}finally{n++}}catch(e){e===false?n:0}", n + 1),
            ("try{try{throw null}finally{@}}catch(e){e===null?@+1:0}", n + 1),
            ("let x=@;try{x+=null.v}catch(e){x}", n),
            ("let x=@;let a={get v(){x++;throw 2}};try{x+=a.v}catch(e){x+e}", n + 3),
            ("function f(x){try{throw x}catch(e){return e+2}finally{if(x%2)return x}}f(@)",
             n if n % 2 else n + 2),
            ("function f(x){try{throw x}catch(e){try{throw 1}finally{return e}}}f(@)", n),
            ("let s=@;for(let i=0;i<5;i++){try{if(i%2)continue;s+=i}finally{s++}}s", n + 11),
            ("let s=@;while(true){try{try{break}finally{s+=4}}finally{s+=6}}s", n + 10),
            ("function f(x){try{throw {v:x}}catch(e){return e.v+(x=9)}}f(@)", n + 9),
            ("function f(x){let g=()=>x++;try{throw x+g()}catch(e){return e+x}}f(@)", 3 * n + 1),
            ("let x=@;try{throw x+(x=7)}catch(e){x+=e}x", n + 14),
            ("let x=@;try{if(x<3)throw 1;x+=8}catch(e){x+=e}finally{x++}x",
             n + (2 if n < 3 else 9)),
        ]
        rows.extend((src.replace("@", str(n)), str(value)) for src, value in samples)
    return rows
