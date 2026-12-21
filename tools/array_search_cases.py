"""Forward and reverse array search with exact index and presence expectations."""


def corpus():
    rows = []
    for n in (0, 1, 2, 7, 15, 31, 63, 127):
        for program, expected in [
            ("[@,2,@].indexOf(@)", 0),
            ("[@,2,@].lastIndexOf(@)", 2),
            ("[NaN,@].includes(NaN)?@:300", n),
            ("[-0].includes(0)?@:300", n),
            ("[,undefined].indexOf(undefined)+@", n+1),
            ("[,].includes(undefined)?@:300", n),
            ("[1,@].at(-1)", n),
            ("let x=@;[].includes(1,{valueOf(){x++}});x", n),
            ("Array.prototype.indexOf.call({1:@,length:3},@)+@", n+1),
            ("let a=[1,@];Object.defineProperty(a,0,{get(){delete a[1];return -1}});a.indexOf(@)+2", 1),
            ("let x=@;[@].at({valueOf(){x++;return 0}})+x", 2*n+1),
            ("let a=[];a[1023]=@;a.indexOf(@)-1023+@", n),
            ("Array.prototype.at.call({length:9007199254740991,9007199254740990:@},-1)", n),
            ("Array.prototype.lastIndexOf.call({length:4294967298,4294967297:@},@)-4294967297+@", n),
            ("let p=Object.create(Array.prototype);p[2]=@;let a=[,,,];Object.setPrototypeOf(a,p);a.indexOf(@)+@", n+2),
            ("let a={x:@};[{x:@},a].lastIndexOf(a)+@", n+1),
        ]:
            rows.append((program.replace("@", str(n)), str(expected)))
    return rows
