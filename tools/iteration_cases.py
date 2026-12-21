"""Synchronous value iteration with observable reads and completion paths."""


def corpus():
    cases = []
    for n in (0, 1, 2, 7, 15, 31, 63, 127):
        iterator = "let i={next(){return {value:@}},return(){c++;return {}}};i[Symbol.iterator]=()=>i;"
        for source, expected in [
            ("let s=0;for(let x of [@,1])s+=x;s", n + 1),
            ("let a=[];for(const x of [@,2])a.push(()=>x);a[0]()+a[1]()", n + 2),
            ("let a={};for(a.x of [@]){}a.x", n),
            ("let c=0;for(let x of [@,,])c+=x===undefined?3:x;c", n + 3),
            ("let c=0;" + iterator + "for(let x of i){c+=x;break}c", n + 1),
            ("let c=0;" + iterator + "function f(){for(let x of i)return x}f()+c", n + 1),
            ("let c=0;" + iterator + "try{for(let x of i)throw x}catch(e){c+=e}c", n + 1),
            ("let c=0;" + iterator + "for(let x of i){if(++c===1)continue;break}c+@", n + 3),
            ("let c=0;" + iterator + "try{for(let x of i)try{break}finally{c+=x}}finally{c*=2}c", 2 * n + 2),
            ("let c=0;" + iterator + "function f(){for(let x of i)for(let y of i)return x+y}f()+c", 2 * n + 2),
            ("let c=0;" + iterator + "i.next=()=>({done:true});for(let x of i)c++;c+@", n),
            ("let c=0;" + iterator + "i.next=()=>{throw @};try{for(let x of i){}}catch(e){c+=e}c", n),
            ("let c=0;" + iterator + "i.return=()=>{throw 999};try{for(let x of i)throw x}catch(e){c+=e}c", n),
            ("let c=0;" + iterator + "let o={set x(v){throw v}};try{for(o.x of i){}}catch(e){c+=e}c", n + 1),
            ("let c=0;for(let x of new Uint8Array([@,4]))c+=x;c", n + 4),
            ("let c=@;for(let x of 'abc')c+=x.length;c", n + 3),
        ]:
            cases.append((source.replace("@", str(n)), str(expected)))
    return cases
