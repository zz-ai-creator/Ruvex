"""Exact completions for array movement and in-place writes."""


def corpus():
    rows = []
    for n in (0, 1, 2, 7, 15, 31, 63, 127):
        for program, expected in [
            ("let a=[@,1];a.shift()+a[0]", n+1),
            ("let a=[0,,@];a.shift();0 in a?300:a[1]", n),
            ("let a=[,,];Array.prototype[1]=@;a.shift();a[0]", n),
            ("let a=[@];a.unshift(1,2)+a[2]", n+3),
            ("let a=[,@];a.unshift(4);1 in a?300:a[2]", n),
            ("let a={0:@,length:'1'};let n=Array.prototype.unshift.call(a,1);a[1]+n", n+2),
            ("let a=[,0,1];let r=a.fill(@,0,-1);r===a?r[0]+r[2]:300", n+1),
            ("let a={length:9007199254740991};Array.prototype.fill.call(a,@,-1);a[9007199254740990]", n),
            ("let a=[1,2];Object.defineProperty(a,1,{writable:false});try{a.fill(@)}catch(e){if(!(e instanceof TypeError))throw e}a[0]", n),
            ("[1,2,@].copyWithin(0,1)[1]", n),
            ("[1,@,2].copyWithin(1,0)[2]", n),
            ("let a=[3,,@];a.copyWithin(0,1);0 in a?300:a[1]", n),
            ("let a=[0,2,@];a.copyWithin(0,{valueOf(){a[2]++;return -1}})[0]", n+1),
            ("let a=[,@];a.reverse();1 in a?300:a[0]", n),
            ("let a={length:3,0:@};Array.prototype.reverse.call(a)===a?a[2]:300", n),
            ("let a=[3,@];Object.defineProperty(a,1,{writable:false});try{a.reverse()}catch(e){if(!(e instanceof TypeError))throw e}a[0]", n),
        ]:
            rows.append((program.replace("@", str(n)), str(expected)))
    return rows
