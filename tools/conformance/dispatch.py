"""Collect diagnostic dispatcher coverage from matched Test262 executions."""
import argparse
from collections import Counter
import itertools
import json
import os
from pathlib import Path
import subprocess
import time

import run


def decode(line, inventory):
    fields = line.split()
    if not fields or fields.pop() != "end":
        raise ValueError("missing profile terminator")
    if not fields:
        return {}
    counts = {}
    for field in fields:
        key, number = field.split("=")
        if not key.isidentifier() or key in counts or not number.isdecimal():
            raise ValueError("invalid counter")
        counts[key] = int(number)
    if inventory and tuple(counts) != inventory:
        raise ValueError("opcode inventory changed")
    return counts


def probe(host, payload, single, deadline):
    env = os.environ.copy()
    env.pop("RUVEX_SINGLE_WORD", None)
    if single:
        env["RUVEX_SINGLE_WORD"] = "1"
    remaining = deadline - time.monotonic()
    if remaining <= 0:
        raise TimeoutError("partition exceeded diagnostic budget")
    result = subprocess.run([host], input=payload, capture_output=True, env=env,
                            timeout=min(remaining, 30), check=True)
    return list(zip(result.stdout.decode("ascii").splitlines(),
                    result.stderr.decode("ascii").splitlines(), strict=True))


def supplements():
    """Independent self-checking scripts for uncommon compiler outputs."""
    def sample(name, source, mode="sloppy", siblings=None):
        case = dict(path="supplement/" + name, scope="supplement", flags=[], locale=[], phase="positive")
        packet = run.packet(case, mode, source.encode(), [])
        if mode == "module":
            packet = run.module_packet(packet, "test/main.js", siblings or {})
        return case, mode, packet

    yield sample("bit-not", 'let n=7; if(((~n & 15)<<1>>1)!==8)throw 0')
    yield sample("spread-except", 'let x={__proto__:{y:4},a:1,b:3}; let {a,...r}=x; if(r.b+x.y!==7)throw 0')
    yield sample("reference-key", 'let x={},k="a"; x[k]=1; x[k]++;if(x.a!==2)throw 0')
    yield sample("private-super", 'class A{} class B extends A{#x; constructor(){super()} has(){return #x in this} f(){super.x=2}} let b=new B();b.f();if(!b.has()||b.x!==2)throw 0')
    yield sample("super-write", 'let o={f(){super.x=1}};o.f();if(o.x!==1)throw 0')
    yield sample("delete-name", 'var x=1;with({}){x+=1;delete x} if(x!==2)throw 0')
    yield sample("import-meta", 'if(typeof import.meta!=="object")throw 0; await 1','module')
    yield sample("byte-import", 'import b from "./data" with {type:"bytes"};if(b[0]!==65)throw 0','module',{'data':b'A'})
    yield sample("bit-and", "let a=15,b=7; if((a&b)!==7)throw 0")
    yield sample("global-increment", "Object++;if(!isNaN(Object))throw 0")
    yield sample("global-write", '"use strict"; Object=5;if(Object!==5)throw 0')
    yield sample("global-missing", '"use strict";delete globalThis.Object;try{Object=1;throw 0}catch(e){if(!(e instanceof ReferenceError))throw e}')
    yield sample("loose-capture", 'function f(){eval("");foo+=2} var foo=2; f();if(foo!==4)throw 0')
    yield sample("eval-list", 'function f(args){return eval(...args)} if(f(["1+1"])!==2)throw 0')
    yield sample("module-join", 'import "./a.js";import "./b.js";','module',{'a.js':b'await 1;', 'b.js':b'await 2;'})
    yield sample("scoped-reference", 'function f(){let x=1;function g(){eval("");for(x in {a:1}){} delete x;}g();return x}if(f()!=="a")throw 0')
    yield sample("left-shift", 'let a=2,b=1;if((a<<b)!==4)throw 0')
    yield sample("right-shift", 'let a=2,b=1;if((a>>b)!==1)throw 0')
    yield sample("numeric-loop", 'let x=0;for(let i=0;i<1000;i++){x+=i}if(x!==499500)throw 0')


def status(line):
    name, offset = line.split()
    if name not in run.STATUS or not offset.isdecimal():
        raise ValueError("invalid host status")
    return name


def evaluate(host, archive, index, number, total, reference):
    start = time.monotonic()
    if run.digest(index) != run.INDEX_DIGEST or run.digest(archive) != run.PIN["archive_sha256"]:
        raise ValueError("unexpected Test262 input")
    entries = run.partitions(run.linked_sources(archive, index), number, total)
    extra = list(supplements()) if number == 0 else []
    entries = itertools.chain(entries, extra)
    signatures = [run.digest(path) for path in (host, reference)]
    if signatures[0] == signatures[1]:
        raise ValueError("reference must be an uninstrumented host")
    inventory = ()
    counts = [Counter(), Counter()]
    witnesses = [{}, {}]
    excluded = Counter()
    matches = supplemental = 0
    differences = []
    while batch := list(itertools.islice(entries, 64)):
        payload = b"".join(row[2] for row in batch)
        normal, single = [probe(host, payload, flag, start+260) for flag in (False, True)]
        remaining = 260 - (time.monotonic() - start)
        if remaining <= 0:
            raise TimeoutError("partition exceeded diagnostic budget")
        control = subprocess.run([reference], input=payload, capture_output=True,
                                 timeout=min(remaining, 30), check=True)
        if control.stderr:
            raise ValueError("unexpected reference diagnostics")
        lines = control.stdout.decode("ascii").splitlines()
        for (case, mode, _), a, b, ref in zip(batch, normal, single, lines, strict=True):
            statuses = [status(line) for line in (a[0], b[0], ref)]
            decoded = []
            for _, line in (a,b):
                data = decode(line, inventory)
                if data and not inventory:
                    inventory = tuple(data)
                decoded.append(data)
            if len(set(statuses)) != 1 or a[0] != ref:
                differences.append([case["path"], mode, *statuses])
                continue
            outcome = run.classify(case, statuses[0])
            if case["scope"] == "supplement" and outcome != "execution-match":
                raise ValueError(f"failed supplemental assertion: {case['path']}")
            if outcome != "execution-match":
                excluded[outcome] += 1
                continue
            if not all(decoded):
                raise ValueError("matched execution without dispatch counters")
            if case["scope"] == "supplement":
                supplemental += 1
            else:
                matches += 1
            for values, counter, examples in zip(decoded, counts, witnesses, strict=True):
                counter.update(values)
                for op, count in values.items():
                    if count:
                        examples.setdefault(op, [case["path"], mode])
    if not inventory or not matches or supplemental != len(extra):
        raise ValueError("empty profile")
    if signatures != [run.digest(path) for path in (host, reference)]:
        raise ValueError("host changed during measurement")
    return dict(binary=signatures[0], reference=signatures[1], index=run.INDEX_DIGEST, partition=[number,total],
                elapsed_seconds=time.monotonic()-start, matched=matches, supplemental=supplemental, excluded=excluded,
                differences=differences, inventory=inventory,
                profiles={name: dict(counts=c, witnesses=w, missing=[k for k in inventory if not c[k]])
                          for name,c,w in zip(("normal","single"),counts,witnesses,strict=True)})


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("host","archive","index"):
        parser.add_argument(key,type=Path)
    parser.add_argument("--partition",nargs=2,type=int,default=[0,1])
    parser.add_argument("--reference", type=Path, required=True)
    parser.add_argument("--require-all", action="store_true")
    args = parser.parse_args()
    report = evaluate(args.host.resolve(),args.archive,args.index,*args.partition,args.reference.resolve())
    print(json.dumps(report,indent=2))
    missing = any(profile["missing"] for profile in report["profiles"].values())
    raise SystemExit(int(bool(report["differences"]) or (args.require_all and missing)))
