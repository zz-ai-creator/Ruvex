"""Local operands, aliases, control merges and overwritten completions."""


def corpus():
    rows = []
    for n in (0, 1, 2, 3, 7, 11, 19, 42):
        samples = [
            ("function f(a,b){return (a+b)*a}f(@,3)", (n + 3) * n),
            ("function f(a){return a+(a=7)}f(@)", n + 7),
            ("function f(a){return a+a++ +a}f(@)", 3 * n + 1),
            ("function f(a,b=(a+=3)){return a+b}f(@)", 2 * (n + 3)),
            ("function f(a,a){arguments[0]=1;return a}f(0,@)", n),
            ("function f(a,a){a++;return arguments[1]}f(0,@)", n + 1),
            ("function f(a){'use strict';a++;return arguments[0]}f(@)", n),
            ("function f(a){var x=()=>a; ++a;return x}f(@)()", n + 1),
            ("function f(a,...r){return a+r[1]}f(@,0,3)", n + 3),
            ("function f(a){return a[(a={x:99},'x')]}f({x:@})", n),
            ("let v=0;switch(@){case 2:v=47;break;default:v=3}v", 47 if n == 2 else 3),
            ("let i=0;while(true){if(i===@)break;i++}i", n),
            ("let a=0;for(let i=0;i<@;i++){a+=i}a", n * (n - 1) // 2),
            ("let x=@;true?x++:missing;false&&x++;x", n + 1),
            ("let x=1;try{throw @}catch(e){x+=e}finally{x++}x", n + 2),
            ("function f(x){if(x){if(false)return 0;return x}return 23}f(@)", n or 23),
        ]
        rows.extend((script.replace("@", str(n)), str(result)) for script, result in samples)
    return rows
