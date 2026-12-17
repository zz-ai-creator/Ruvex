"""Local dispatch study. Only fixed, trusted Script inputs are executed."""
import argparse
import hashlib
import json
import statistics
import subprocess
import time
from pathlib import Path

import paired


def loop(prelude, term, n=3000):
    return f"{prelude} var sum=0; for(var i=0;i<{n};i++){{sum+=({term})}} sum"


CASES = {
    "arithmetic": (loop("", "i*2+1"), 9000000),
    "branches": (loop("", "i%2===0?i:1"), 2250000),
    "ordinary": (loop("function f(x){return x+1}", "f(i)"), 4501500),
    "strict": (loop("'use strict';function f(x,y){return x+y}", "f(i,2)"), 4504500),
    "write": (loop("function f(x){x+=2;return x*x}", "f(i)", 1000), 334835500),
    "indirect": (loop("function f(x){return x+1} function g(fn,x){return fn(x)}", "g(f,i)"), 4501500),
    "receiver": (loop("var o={v:1,f:function(x){return this.v+x}};", "o.f(i)"), 4501500),
    "defaulted": (loop("function f(x,y=x+1){return y}", "f(i)"), 4501500),
    "supplied": (loop("function f(x,y=x+1){return y+x}", "f(i,1)"), 4501500),
    "mapped": (loop("function f(x){arguments[0]+=1;return x}", "f(i)", 500), 125250),
    "captured": (loop("function f(x){return function(){return x+1}}", "f(i)()", 500), 125250),
    "variadic": (loop("function f(...a){return a[0]+a[1]}", "f(i,1)", 500), 125250),
    "spread": (loop("var a=[4,5];function f(x,y){return x+y}", "f(...a)", 500), 4500),
    "tail": ("'use strict';(function f(n){if(n===0)return 1;return f(n-1)})(3000)", 1),
    "mutual": ("'use strict';function f(x){return x?g(x-1):1}function g(x){return x?f(x-1):2}f(3000)", 1),
    "recursion": ("function f(n){return n===0?0:n+f(n-1)} f(60)", 1830),
}


def digest(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def oracle(node, cases=CASES):
    js = """
    const vm = require('node:vm');
    for(const [source, expected] of JSON.parse(require('node:fs').readFileSync(0,'utf8'))) {
      const value = new vm.Script(source).runInNewContext({}, {timeout: 1000});
      if(!Object.is(value,expected)) throw new Error(source+" gave "+value);
    }
    console.log(process.versions.v8);
    """
    return subprocess.run([node, "-e", js], input=json.dumps(list(cases.values())),
                          capture_output=True, timeout=25, text=True, check=True).stdout.strip()


def run(path, order, profile, remaining=25, cases=CASES):
    data = "".join(f"{cases[k][1]}\t{cases[k][0]}\n" for k in order)
    lines = subprocess.run([path, "--profile" if profile else "--time"], input=data,
                           stdout=subprocess.PIPE, timeout=min(25, remaining), text=True,
                           check=True).stdout.splitlines()
    rows = {}
    for k, line in zip(order, lines, strict=True):
        if profile:
            rows[k] = {op: int(n) for op, n in (pair.split("=") for pair in line.split())}
        else:
            words, slots, used, peak, alloc, compile_ns, first, *hot = map(int, line.split())
            if len(hot) != 9 or min(hot) < 1:
                raise ValueError(k)
            rows[k] = dict(words=words, slots=slots, used=used, peak=peak, alloc=alloc,
                           compile_ns=compile_ns, first_ns=first, hot=hot)
    return rows

def rotation(names, count, rounds, reverse):
    if rounds not in (16, 32) or count not in (1, 2):
        raise ValueError("invalid trial matrix")
    for i in range(rounds):
        start = i % len(names)
        order = names[start:] + names[:start]
        candidate_first = bool(i % 2) != reverse
        yield order, ([1, 0] if candidate_first else [0, 1]) if count == 2 else [0]


def campaign(binaries, node, cases=CASES, *, rounds=16, reverse=False):
    start = time.monotonic()
    names = list(cases)
    corpus = json.dumps(cases, separators=(",", ":")).encode()
    hashes = [digest(p) for p in binaries]
    evidence = dict(sha256=hashes, corpus=hashlib.sha256(corpus).hexdigest(),
                    driver=digest(__file__), comparison=digest(paired.__file__),
                    oracle=oracle(node, cases))
    evidence.update(rounds=rounds, reverse=reverse)
    profiles = [run(p, names, True, cases=cases) for p in binaries]
    evidence["profiles"] = profiles
    trials = evidence["trials"] = []
    for order, sequence in rotation(names, len(binaries), rounds, reverse):
        row = [None] * len(binaries)
        for j in sequence:
            remaining = 245 - (time.monotonic() - start)
            if remaining <= 0:
                raise TimeoutError("incomplete batch")
            row[j] = run(binaries[j], order, False, remaining, cases)
            for key, values in row[j].items():
                if sum(profiles[j][key].values()) != values["used"]:
                    raise ValueError(f"inconsistent instruction budget for {key}")
        trials.append(row)
    if hashes != [digest(p) for p in binaries]:
        raise ValueError("runner changed")
    evidence["seconds"] = time.monotonic() - start
    if len(binaries) == 2:
        evidence["summary"] = summarize(trials, names)
    return evidence


def summarize(trials, names):
    results = {}
    for key in names:
        def costs(j, field):
            return {i: statistics.median(r[j][key]["hot"]) if field == "hot"
                    else r[j][key][field] for i, r in enumerate(trials)}
        results[key] = {field: paired.compare(costs(1, field), costs(0, field))
                        for field in ("hot", "compile_ns", "first_ns")}
    return results



def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("runners", nargs="+", type=Path)
    parser.add_argument("--node", default="node")
    parser.add_argument("--rounds", type=int, choices=(16, 32), default=16)
    parser.add_argument("--reverse", action="store_true")
    parser.add_argument("--suite", choices=("dispatch", "flow", "realm", "activation"), default="dispatch")
    args = parser.parse_args()
    if len(args.runners) > 2 or args.output.exists():
        parser.error("use a fresh output and one reference with at most one candidate")
    if args.suite == "flow":
        import flow_workloads
        cases = flow_workloads.CASES
    elif args.suite == "realm":
        import realm_workloads
        cases = realm_workloads.CASES
    elif args.suite == "activation":
        import activation_workloads
        cases = activation_workloads.CASES
    else:
        cases = CASES
    evidence = campaign(args.runners, args.node, cases, rounds=args.rounds, reverse=args.reverse)
    evidence["suite"] = args.suite
    with args.output.open("x", encoding="utf8") as writer:
        json.dump(evidence, writer, indent=2)
    print(evidence["corpus"], round(evidence["seconds"], 2))
    for key in cases:
        used = [row[key]["used"] for row in evidence["trials"][0]]
        hot = evidence.get("summary", {}).get(key, {}).get("hot")
        print(key, *used, round(hot["ratio"], 3) if hot else "",
              "regression" if hot and hot["regression"] else "")


if __name__ == "__main__":
    main()
