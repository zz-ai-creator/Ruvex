"""Vary UTF-16 key lengths independently of lookup count and outcome."""
import json


def workloads():
    for n in (32, 128, 512):
        lengths = {
            "ascending": range(33, 33 + n),
            "descending": range(32 + n, 32, -1),
            "level": [80] * n,
            "mixed": [2050 if i % 8 == 7 else 33 + i for i in range(n)],
        }
        for label, sizes in lengths.items():
            keys = json.dumps(["a" * i for i in sizes], separators=(",", ":"))
            source = ("(function(){let a=" + keys + ",o={},t=0;"
                      "for(let j=0;j<a.length;j++){if(o[a[j]]===undefined)t++}return t})()")
            yield f"{label}-{n}", (source, n)


CASES = dict(workloads())


def table_widths():
    """Sweep the named directory boundary and mixed-key construction."""
    for n in (16, 47, 48, 128, 512):
        for label, body, answer in (
            ("build", "return o.f0", 0),
            ("mixed", "return o.f0", 0),
            ("late", f"let s=0;for(let i=0;i<256;i++)s+=o.f{n-1};return s", (n-1)*256),
            ("miss", "let s=0;for(let i=0;i<256;i++)s+=o.missing===undefined;return s", 256),
        ):
            setup = "o[Symbol()]=1;o[3]=5;" if label == "mixed" else ""
            source = ("(function(){let o={};" + setup +
                      f"for(let i=0;i<{n};i++)o['f'+i]=i;" + body + "})()")
            yield f"{label}-{n}", (source, answer)


WIDTHS = dict(table_widths())


def mutations():
    """Check each key domain and its enumeration order after repeated moves."""
    for n in (8, 48, 128, 256):
        for domain, key, order in (
            ("index", "3", "a[0]==='3'&&a[1]==='7'&&a[2]==='f0'&&a[n+2]===x"),
            ("text", "'f0'", "a[2]==='f1'&&a[n+1]==='f0'&&a[n+2]===x"),
            ("symbol", "x", "a[2]==='f0'&&a[n+2]===y&&a[n+3]===x"),
        ):
            body = ("(function(){let o={},x=Symbol(),y=Symbol(),n=" + str(n) +
                    ";o[x]=1;o[7]=7;for(let j=0;j<n;j++)o['f'+j]=j;o[y]=2;o[3]=3;"
                    "let k=" + key + ";for(let j=0;j<32;j++){"
                    "if(!delete o[k]||k in o)return -1;o[k]=j;if(o[k]!==j)return -2}"
                    "let a=Reflect.ownKeys(o);return +(a.length===n+4&&o[7]===7&&"
                    "o[y]===2&&o['f'+(n-1)]===n-1&&" + order + ")})()")
            yield f"{domain}-{n}", (body, 1)


MUTATIONS = dict(mutations())


def key_kinds():
    """Probe ToPropertyKey on stable receivers for all primitive domains."""
    inputs = (
        ("undefined", "undefined", "undefined"),
        ("null", "null", "null"),
        ("boolean", "false", "false"),
        ("zero", "-0", "0"),
        ("decimal", "-12.5", "-12.5"),
        ("infinity", "Infinity", "Infinity"),
        ("nan", "NaN", "NaN"),
        ("integer", "42n", "42"),
        ("bigint", "-18446744073709551617n", "-18446744073709551617"),
        ("unit", "('a'+String.fromCharCode(55296))[1]", "\ud800"),
        ("dynamic", "String.fromCharCode(120,121)", "xy"),
        ("literal", "'key'", "key"),
        ("symbol", "Symbol('key')", None),
    )
    for label, expression, spelling in inputs:
        target = "k" if spelling is None else json.dumps(spelling)
        for op, operation, answer in (
            ("read", "s+=o[k]", 256),
            ("write", "o[k]=j", 255),
        ):
            result = "s" if op == "read" else f"o[{target}]"
            source = (f"(function(){{let o={{}},k={expression},s=0;o[{target}]=1;"
                      f"for(let j=0;j<256;j++){{{operation}}}return {result}}})()")
            yield f"{op}-{label}", (source, answer)


KINDS = dict(key_kinds())
