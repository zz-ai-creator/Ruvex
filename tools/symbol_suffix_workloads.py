"""Measure text lookup with symbols on a receiver or its prototype."""


def workloads():
    for count in (0, 16, 256):
        for scope, setup, target in (
            ("own", "let o={first:1,last:2},s=0;", "o"),
            ("parent", "let p={first:1,last:2},o=Object.create(p),s=0;", "p"),
            ("receiver", "let p={first:1,last:2},o=Object.create(p),s=0;", "o"),
        ):
            for key, value in (("first", 1), ("last", 2), ("missing", 3)):
                source = ("(function(){" + setup +
                          f"for(let i=0;i<{count};i++){target}[Symbol()]=i;" +
                          "for(let j=0;j<512;j++){s+=o." + key + "||3}return s})()")
                yield f"{scope}-{key}-{count}", (source, 512 * value)


CASES = dict(workloads())


def mutations():
    for n in (16, 64, 256):
        init = f"(function(){{let o={{}},k;for(let i=0;i<{n};i++){{k=Symbol();o[k]=i}}"
        yield f"insert-{n}", (init + "return o[k]})()", n - 1)
        yield f"replace-{n}", (init + "for(let j=0;j<128;j++)o[k]=j;return o[k]})()", 127)
        yield f"remove-{n}", (init + "delete o[k];return +(o[k]===undefined)})()", 1)
        yield f"fixed-{n}", (init + "Object.defineProperty(o,k,{writable:false,"
                             "configurable:false});return +Reflect.defineProperty(o,k,"
                             "{value:-1})})()", 0)


MUTATIONS = dict(mutations())


def reads():
    """Hold the access count fixed while changing the visible descriptor."""
    for depth in (0, 2, 8):
        for label, setup, expr in (
            ("hit", "p[k]=1;", "o[k]"),
            ("miss", "", "o[k]===undefined?1:0"),
            ("getter", "Object.defineProperty(p,k,{get(){return this.v}});", "o[k]"),
            ("proxy", "p=new Proxy(p,{get(t,x,r){return x===k?1:t[x]}});", "o[k]"),
            ("shadow", "p={__proto__:new Proxy({},{get(){throw 1}})};p[k]=1;", "o[k]"),
        ):
            source = ("(function(){let k=Symbol(),p={},s=0;" + setup +
                      f"let o=p;for(let i=0;i<{depth};i++)o=Object.create(o);" +
                      "Object.defineProperty(o,'v',{value:1});" +
                      "for(let j=0;j<256;j++)s+=(" + expr + ");return s})()")
            yield f"{label}-{depth}", (source, 256)


READS = dict(reads())


def deletions():
    """Reuse identities across receivers to separate deletion from Symbol creation."""
    for width in (15, 16, 17, 64):
        init = ("(function(){let keys=[],s=0;"
                f"for(let i=0;i<={width};i++)keys[i]=Symbol();"
                "for(let r=0;r<32;r++){let o={};"
                f"for(let j=0;j<{width};j++)o[keys[j]]=j+1;")
        for label, index in (("first", 0), ("middle", width // 2),
                             ("last", width - 1), ("missing", width)):
            body = init + f"let k=keys[{index}];"
            yield f"{label}-{width}", (body + "s+=+(delete o[k])+(o[k]===undefined)}return s})()", 64)
        yield f"control-{width}", (init + f"s+=o[keys[{width - 1}]]" + "}return s})()", width * 32)


DELETIONS = dict(deletions())


def positions():
    """Hold the identity outside the read loop and vary its insertion rank."""
    for n in (16, 64, 256):
        for label, index in (("first", 0), ("middle", n // 2),
                             ("last", n - 1), ("missing", n)):
            source = ("(function(){let o={},a=[],s=0;"
                      f"for(let i=0;i<={n};i++)a[i]=Symbol();"
                      f"for(let j=0;j<{n};j++)o[a[j]]=1;let k=a[{index}];"
                      "for(let i=0;i<512;i++)s+=(o[k]||0);return s})()")
            yield f"{label}-{n}", (source, 512 if index < n else 0)


POSITIONS = dict(positions())
