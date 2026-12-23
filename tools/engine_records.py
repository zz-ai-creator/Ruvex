"""Run the isolated engine matrix on named records across lookup strategies."""
import json

import engine_matrix


def operations(*_):
    # Estimate marginal JS loop costs at two trip counts, including controls.
    for n in (32, 128):
        total = n * (n - 1) // 2
        for name, setup, body, result, expected in (
            ("loop", "", "", "i", n),
            ("add", "", "s+=i", "s", total),
            ("multiply", "", "s+=i*i", "s", total * (2*n-1) // 3),
            ("xor", "", "s+=i^3", "s", total),
            ("branch", "", "if(i&1)s+=i", "s", (n//2)**2),
            ("local", "let x=3;", "s+=x", "s", 3*n),
            ("read", "let o={x:3};", "s+=o.x", "s", 3*n),
            ("write", "let o={x:3};", "o.x=i;s+=o.x", "s", total),
            ("array", "let a=[3,3,3,3];", "s+=a[i&3]", "s", 3*n),
            ("inline", "", "s+=i+1", "s", total+n),
            ("call", "function f(x){return x+1}", "s+=f(i)", "s", total+n),
        ):
            yield f"op-{name}-{n}", (
                "(function(){let s=0,i=0;" + setup
                + f"for(;i<{n};i++){{{body}}}return {result}}})()"
            ), expected


def records(fixtures, data, serialization):
    yield from operations()
    # Keep adapter overhead, array creation and JS validation separately
    # measurable alongside the full parse-and-compare workload below.
    yield "dispatch-constant", "42", 42
    yield "dispatch-call", "(function(){return 42})()", 42
    for size in (0, 8, 32, 128):
        text = json.dumps(list(range(-16, size - 16)), separators=(",", ":"))
        for mode, expr in (("literal", text), ("parse", f"JSON.parse({json.dumps(text)})")):
            yield f"array-{mode}-{size}", (
                f"(function(){{let a={expr};return a.length}})()"
            ), size
        yield f"array-compare-{size}", (
            f"(function(){{let a={text},b={text};"
            "for(let i=0;i<b.length;i++)if(a[i]!==b[i])return -1;return a.length})()"
        ), size
    # Re-enter the same loop within one execution, without relying on
    # reuse of the embedding task across samples.
    for size in (4, 16):
        yield f"loop-reentry-{size}", (
            "(function(){function sum(a){let n=0;for(let i=0;i<a.length;i++)n+=a[i];return n}"
            f"let a=Array({size}).fill(2),s=0;"
            "for(let j=0;j<24;j++)s+=sum(a);return s})()"
        ), 48 * size
    for name, bound in (("live", "a.length"), ("saved", "n")):
        yield "length-" + name, (
            "(function(){let a=Array(128).fill(2),n=a.length,s=0;"
            f"for(let i=0;i<{bound};i++)s+=a[i];return s}})()"
        ), 256
    # Check each parsed element, including the long-number fallback.
    for name, tokens in (
        ("integers", [str(i - 16) for i in range(32)]),
        ("wide", [str(999999999999999 - i) for i in range(32)]),
        ("decimal", ["1.5", "-2.25", "1e2", "0.125", "9007199254740993"] * 6),
    ):
        text = "[" + ",".join(tokens) + "]"
        yield "parse-" + name, (
            f"(function(){{let a=JSON.parse({json.dumps(text)}),b={text};"
            "for(let i=0;i<b.length;i++)if(a[i]!==b[i])return -1;return a.length})()"
        ), len(tokens)
    # Use the same indexed writes for both preparation stages. Regex cases
    # start with prebuilt literals and must also reject a trailing mismatch.
    fill = "(function(){let a=[];for(let i=0;i<128;i++)a[i]=65536+i;"
    yield "unicode-fill", fill + "return a.length+a[0]+a[127]})()", 131327
    yield "unicode-build", (
        fill + "let s=String.fromCodePoint.apply(null,a);"
        "return s.length+s.codePointAt(0)+s.codePointAt(254)})()"
    ), 131455
    for count in (32, 128, 512):
        for mode, tail in (("number", ""), ("mixed", "a[a.length-1]='1';")):
            yield f"sort-{mode}-{count}", (
                f"(function(){{let a=[];for(let i={count};i>0;i--)a.push(i);"
                + tail + "a.sort((x,y)=>x-y);let sum=0;"
                "for(let i=0;i<a.length;i++){if(+a[i]!==i+1)return -1;sum+=+a[i]}return sum})()"
            ), count * (count + 1) // 2
    for first, count in ((64, 80), (512, 640), (4096, 5120)):
        yield f"fill-tail-{count}", (
            f"(function(){{let a=new Array({count});a.fill(1,0,{first});a.fill(2,{first});"
            f"return a.length+a[0]+a[{first - 1}]+a[{first}]+a[{count - 1}]}})()"
        ), count + 6
    # Repeated reductions share one ordinary array. Check both endpoints
    # and the receiver's initial values after all calls.
    for count in (8, 128, 512):
        for op, first, last, expected in (
            ("max", -13, 42, 42),
            ("min", 13, -42, -42),
            ("hypot", 3, 4, 5),
        ):
            yield f"reduce-{op}-{count}", (
                f"(function(){{let a=new Array({count}).fill(0);a[0]={first};a[{count - 1}]={last};"
                f"let sum=0;for(let j=0;j<16;j++)sum+=Math.{op}.apply(null,a);"
                f"return sum+a[0]+a[{count - 1}]}})()"
            ), 16 * expected + first + last
    for count in (8, 128, 256, 257):
        for name, point, width, last in (
            ("bmp", "65", count, 65),
            ("pairs", "128578", count * 2, 128578),
            ("mixed", "(i&1)?128578:65", count + count // 2, 128578 if count % 2 == 0 else 65),
        ):
            yield f"codepoints-{name}-{count}", (
                f"(function(){{let a=[];for(let i=0;i<{count};i++)a[i]={point};"
                "let s=String.fromCodePoint.apply(null,a);"
                f"return s.length+s.codePointAt({width - (2 if last > 65535 else 1)})}})()"
            ), width + last
            # Amortize argument preparation over multiple calls on the same list.
            yield f"reuse-{name}-{count}", (
                f"(function(){{let a=[];for(let i=0;i<{count};i++)a[i]={point};"
                "let sum=0;for(let j=0;j<16;j++){let s=String.fromCodePoint.apply(null,a);"
                f"sum+=s.length+s.codePointAt({width - (2 if last > 65535 else 1)})}}return sum}})()"
            ), 16 * (width + last)
    for kind, body, text, bad in (
        ("ascii", r"[\w\s]", "a0_ " * 128, "!"),
        ("astral", r"[^\w\s]", "\U0001f642" * 256, "X"),
        ("mixed", r"[\d\u4e00-\u9fff]", "4\u6f22" * 256, "Z"),
        ("latin", r"\p{Letter}", "abcdefgh" * 64, "1"),
        ("gaps", r"\P{Letter}", " 0\u3000!" * 128, "A"),
        ("scripts", r"\p{Letter}", "a\u03b1\u6f22\u0414" * 128, "."),
        ("letter", r"\p{Letter}", "abc\u6f22" * 128, "1"),
    ):
        yield "unicode-" + kind, (
            f"(function(){{let r=/^{body}+$/u,s={json.dumps(text)};"
            f"return r.test(s)&&!r.test({json.dumps(text + bad)})?s.length:-1}})()"
        ), 512
    yield next(row for row in engine_matrix.data_workloads() if row[0] == "json-parse")
    for name, text in (
        ("short", "abc"),
        ("inline", "0123456789"),
        ("long", "01234567890"),
        ("escaped", "a\nb\\c"),
    ):
        values = [text] * 32
        source = json.dumps(json.dumps(values, separators=(",", ":")))
        yield "parse-" + name, (
            f"(function(){{let a=JSON.parse({source});"
            f"for(let i=0;i<a.length;i++)if(a[i]!=={json.dumps(text)})return -1;"
            "return a.length})()"
        ), len(values)
    for name, values in (
        ("distinct", [f"item{i:02}" for i in range(32)]),
        ("alternating", ["abc", "xyz"] * 16),
    ):
        source = json.dumps(json.dumps(values, separators=(",", ":")))
        yield "parse-" + name, (
            f"(function(){{let a=JSON.parse({source}),sum=0;"
            "for(let i=0;i<a.length;i++)sum+=a[i].charCodeAt(a[i].length-1)*(i+1);return sum})()"
        ), sum(ord(value[-1]) * (i + 1) for i, value in enumerate(values))
    for mode in ("fixed", "shuffled", "duplicate", "nested"):
        rows = []
        for i in range(12):
            pairs = [("id", i), ("active", True), ("score", i + 1), ("tag", None)]
            if mode == "shuffled":
                split = i % len(pairs)
                pairs = pairs[split:] + pairs[:split]
            elif mode == "duplicate":
                pairs.insert(0, ("score", -1))
            elif mode == "nested":
                pairs[-1] = ("tag", {"name": "label", "values": [i, True]})
            rows.append("{" + ",".join(json.dumps(k) + ":" + json.dumps(v) for k, v in pairs) + "}")
        text = "[" + ",".join(rows) + "]"
        expected = json.dumps(json.loads(text), separators=(",", ":"))
        # Keep the identical byte stream but measure parsing independently
        # from serialization. Read a value from every result object.
        yield "parse-record-" + mode, (
            f"(function(){{let a=JSON.parse({json.dumps(text)});"
            "let sum=0;for(let i=0;i<a.length;i++)sum+=a[i].score;return sum})()"
        ), sum(row["score"] for row in json.loads(text))
        yield "record-" + mode, (
            f"(function(){{let a=JSON.parse({json.dumps(text)});"
            f"return JSON.stringify(a)==={json.dumps(expected)}?a.length:-1}})()"
        ), len(rows)
    # Exercise both bounded register windows and exits to observable calls.
    for name, body, result in (
        ("linear", "function f(n){if(n<1)return 0;return n+f(n-1)}return f(9)", 45),
        ("deep", "function f(n){if(n<1)return 0;return n+f(n-1)}return f(24)", 300),
        ("tree", "function f(n,x){if(n<1)return x;return f(n-1,x+1)+f(n-1,x-1)}return f(5,3)", 96),
        ("mixed", "function g(n){return n+2}function f(n){return n>0?1+f(n-1):g(n)}return f(8)", 10),
        ("effect", "let i=0;function f(n){i++;return n>0?1+f(n-1):0}return f(8)+i", 17),
    ):
        yield "recursive-" + name, "(function(){" + body + "})()", result
    for name, setup, total in (
        ("data", "let o={x:3,y:4};", 64),
        ("own", "let o={x:3,get y(){return this.x+1}};", 64),
        ("inherited", "let p={get y(){return this.x+1}},o=Object.create(p);o.x=3;", 64),
        ("method", "let o={x:3,y(){return this.x+1}};", 64),
        ("effect", "let o={x:3,get y(){return ++this.x}};", 184),
    ):
        expression = "o.y()" if name == "method" else "o.y"
        yield "getter-" + name, (
            "(function(){" + setup + "let n=0;for(let i=0;i<16;i++)n+="
            + expression + ";return n})()"
        ), total
    # Keep object construction outside the access loop. Retain both the
    # original instances and a different layout to exercise failed guards.
    setup = (
        "(function(){let a=[],s=0;for(let i=0;i<4;i++){"
        "a[i]={alpha:i,beta:i,gamma:i,delta:i}}"
    )
    access = "s+=o.alpha+o.beta+o.gamma+o.delta"
    for name, change, body, total in (
        ("read", "", access, 384),
        ("write", "", "o.alpha=i;o.beta=i;o.gamma=i;o.delta=i;" + access, 8064),
        ("mixed", "a[1]={delta:1,gamma:1,beta:1,alpha:1};", access, 384),
    ):
        yield "slot-" + name, (
            setup + change + "for(let i=0;i<64;i++){let o=a[i&3];"
            + body + "}return s})()"
        ), total
    for size in (4, 8, 12):
        # Distinct source registers expose gather costs hidden by repeated values.
        declarations = ",".join(f"v{j}=i+{j}" for j in range(size))
        mixed = ",".join(f"key{j}:v{size - 1 - j}" for j in range(size))
        reads = "+".join(f"a[i].key{j}" for j in range(size))
        yield f"record-distinct-{size}", (
            "(function(){let a=[],s=0;for(let i=0;i<16;i++){"
            f"let {declarations};a[i]={{{mixed}}};}}"
            f"for(let i=0;i<16;i++)s+={reads};return s}})()"
        ), 120 * size + 8 * size * (size - 1)
        fields = ",".join(f"key{j}:i" for j in range(size))
        for operation, action, total in (
            ("create", "s+=o.key0", 120),
            ("read", "s+=" + "+".join(f"o.key{j}" for j in range(size)), 120 * size),
            ("write", "".join(f"o.key{j}=i+1;" for j in range(size))
             + "s+=" + "+".join(f"o.key{j}" for j in range(size)), 136 * size),
        ):
            source = (
                "(function(){let s=0,a=[];for(let i=0;i<16;i++){"
                f"let o={{{fields}}};a[i]=o;{action}"
                "}return s+a[0].key0})()"
            )
            yield f"record-{operation}-{size}", source, total + int(operation == "write")
    for size in (32, 96, 192):
        for kind, index in (("head", 0), ("middle", size // 2), ("tail", size - 1)):
            yield f"delete-{kind}-{size}", (
                "(function(){let o={},sum=0;"
                f"for(let i=0;i<{size};i++)o['item'+i]=i;"
                f"delete o.item{index};if('item{index}' in o)return -1;"
                f"for(let i=0;i<{size};i++)if(i!=={index})sum+=o['item'+i];"
                f"o.item{index}=42;return sum+o.item{index}}})()"
            ), size * (size - 1) // 2 - index + 42
    for size in (32, 96, 192):
        for style, suffix in (("numbered", ""), ("suffix", "_id")):
            field = "'item'+i" + ("+'_id'" if suffix else "")
            source = (
                "(function(){let o={},s=0;"
                f"for(let i=0;i<{size};i++)o[{field}]=i;"
                f"for(let i={size - 1};i>=0;i--)s+=o[{field}];"
                "return s})()"
            )
            yield f"{style}-{size}", source, size * (size - 1) // 2


if __name__ == "__main__":
    engine_matrix.main(records)
