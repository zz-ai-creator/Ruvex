"""Untagged substitutions, tagged call receivers and site identity."""


def corpus():
    rows = []
    for n in (0, 1, 2, 7, 15, 31, 63, 127):
        for program, expected in [
            ("`${@}`==='@'?42:0", 42),
            ("`${`${@}`}x`.length", len(str(n))+1),
            ("`${null}${@}${true}`.length", len(str(n))+8),
            ("`${@n}`==='@'?42:0", 42),
            ("let x=@;`${x++}${x}`;x", n+1),
            ("let a={toString(){return @},valueOf(){throw 0}};+`${a}`", n),
            ("let a={[Symbol.toPrimitive](h){return h==='string'?@:99}};+`${a}`", n),
            ("function t(s,n){return n+s.length}t`a${@}b`", n+2),
            ("let o={n:@,t(){return this.n}};o.t``", n),
            ("let k=Symbol();function t(s,v){return v===k?@:99}t`${k}`", n),
            ("function t(s){return s}function f(){return t`@`}f()===f()?@:99", n),
            ("function t(s){return s}t`@`!==t`@`?@:99", n),
            (r"String.raw`\t${@}`.length", len(str(n))+2),
            (r"function t(s){return s[0]===undefined?s.raw[0].length:0}t`\xZ@`", len(str(n))+3),
            ("function t(s){return Object.isFrozen(s)&&Object.isFrozen(s.raw)?s[0].length:0}t`@`", len(str(n))),
            ("function t(s,x,y){return x+y}t`${@}${2}`", n+2),
        ]:
            rows.append((program.replace("@", str(n)), str(expected)))
    return rows
