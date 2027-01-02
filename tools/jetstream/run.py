"""Serial Linux probes for the SunSpider group in two BrowserBench releases."""

import argparse
import hashlib
import json
import os
import random
import statistics
import subprocess
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
CACHE = Path("target/work/jet")
BIN = Path("target/work/five/bin")
ENGINES = ["general", "quickjs_ng", "rs", "boa", "v8", "ruvex"]


def sources(fetch):
    for line in (HERE / "sources.sha256").read_text().splitlines():
        digest, name = line.split()
        version, case = name.split("-", 1)
        path = CACHE / name
        if fetch and not path.exists():
            url = f"https://browserbench.org/JetStream{version}/SunSpider/{case}"
            subprocess.run(
                ["curl", "-fsSL", "--max-time", "30", url, "-o", path], check=True
            )
        if hashlib.sha256(path.read_bytes()).hexdigest() != digest:
            raise ValueError(name)
        yield path.stem, path.read_text()


def kernels(name, src):
    # Retain the upstream arithmetic. Bound the caller, not the VM.
    if name.endswith("-3d-cube"):
        body = src[src.index("function MMulti(") : src.index("function VMulti2(")]
        yield (
            "matrix",
            body
            + """
        let a=[[1,2,3,4],[2,3,4,5],[3,4,5,6],[4,5,6,7]], b=a;
        for(let i=0;i<4;i++) b=MMulti(b,a);
        return VMulti(b,[1,2,3,4]).reduce((s,x)=>s+x,0);
        """,
            15580480,
        )
    if name.endswith("-n-body"):
        yield (
            "gravity",
            src.split("function run()")[0]
            + """
        let system=new NBodySystem([Sun(),Jupiter(),Saturn(),Uranus(),Neptune()]);
        for(let i=0;i<12;i++) system.advance(0.01);
        return Math.round(system.energy()*1e9);
        """,
            -169072582,
        )
    if name.endswith("-base64"):
        yield (
            "codec",
            src.split("function run()")[0]
            + """
        const input='abcdefghijklmno'.repeat(8);
        const output=base64ToString(toBase64(input));
        if(output!==input) throw Error('round trip');
        return output.length;
        """,
            120,
        )


def cases(mode, fetch):
    inputs = sources(fetch) if mode in ("probe", "once", "kernel") else ()
    for name, src in inputs:
        if mode in ("probe", "once"):
            yield name, src + "\nnew Benchmark().runIteration();return 1", 1
        elif mode == "kernel":
            for key, body, expected in kernels(name, src):
                yield name + "-" + key, body, expected
    if mode == "keys":
        # Both tables exist in every case. Only the selected key type changes.
        for op, body, expected in [
            ("insert", "a=[];for(let i=0;i<64;i++)a[k[i]]=i+r", 2400),
            ("overwrite", "for(let i=0;i<64;i++)a[k[i]]=i+r", 2400),
            ("read", "for(let i=0;i<64;i++)s+=a[k[i]]", 16128),
        ]:
            for kind in ("numbers", "strings"):
                yield (
                    f"{op}-{kind}",
                    f"""
                    let numbers=[],strings=[],a=[],s=0;
                    for(let i=0;i<64;i++){{numbers[i]=i;strings[i]=String(i);a[i]=i}}
                    let k={kind};
                    for(let r=0;r<7;r++){{{body}}}
                    for(let i=0;i<64;i++)s+=a[i];
                    return s;
                    """,
                    expected,
                )
    if mode == "mixed":
        for key, body, field in [
            ("pushbatch", "for(let i=0;i<120;i+=3)a.push(i,i+1,i+2)", ""),
            ("pushcall", "for(let i=0;i<120;i++)Array.prototype.push.call(a,i)", ""),
            ("interleave", "for(let i=0;i<120;i++){if(i%3)a.push(i);else a[i]=i}", ""),
            ("indexed", "for(let i=0;i<120;i++)a[i]=i", ""),
            ("records", "for(let i=0;i<120;i++)a.push({id:i})", ".id"),
            ("indexed_records", "for(let i=0;i<120;i++)a[i]={id:i}", ".id"),
        ]:
            yield (
                key,
                f"let a=[],s=0;{body};for(let i=0;i<a.length;i++)s+=a[i]{field};return s",
                7140,
            )
    if mode == "dispatch":
        for key, expr in [
            ("local", "i"),
            ("own", "o.x"),
            ("dynamic", "o[k]"),
            ("prototype", "b.x"),
            ("getter", "g.x"),
            ("call", "f(i)"),
            ("indirect", "a[i&1](i)"),
            ("method", "o.f(i)"),
        ]:
            yield (
                key,
                f"""
                function f(v){{return v}}
                let o={{x:0,f}},b=Object.create(o),g={{get x(){{return o.x}}}},
                    k="x",a=[f,v=>v],s=0;
                for(let i=0;i<96;i++){{o.x=i;s+={expr}}}
                return s;
            """,
                4560,
            )
    if mode == "array":
        for n in (32, 96, 256):
            for key, init, write in [
                ("grow", "[]", "a[i]=i"),
                ("hole", f"new Array({n})", "a[i]=i"),
                ("push", "[]", "a.push(i)"),
                ("reverse", f"new Array({n})", f"a[{n}-1-i]=i"),
            ]:
                yield (
                    f"{key}-{n}",
                    f"""
                let a={init},s=0;
                for(let i=0;i<{n};i++) {write};
                for(let i=0;i<a.length;i++) s+=a[i];
                return s;
                """,
                    n * (n - 1) // 2,
                )


def measure(engine, path, expected, batch, limit):
    try:
        p = subprocess.run(
            [BIN / engine, path, str(expected), str(batch)],
            check=False,
            capture_output=True,
            text=True,
            timeout=limit,
        )
    except subprocess.TimeoutExpired:
        return {"error": "timeout"}
    if p.returncode:
        return {"error": p.stderr[:500] or str(p.returncode)}
    if batch == 0:
        prepare, first = map(float, p.stdout.split())
        return {"prepare_ns": prepare, "first_ns": first}
    prepare, first, *samples, rss = map(float, p.stdout.split())
    if len(samples) != 7:
        raise ValueError(p.stdout)
    return {
        "prepare_ns": prepare,
        "first_ns": first,
        "batches_ns": samples,
        "median_ns": statistics.median(samples),
        "peak_kib": rss,
    }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "mode",
        choices=["probe", "once", "kernel", "array", "dispatch", "mixed", "keys"],
    )
    parser.add_argument("label")
    parser.add_argument("--fetch", action="store_true")
    parser.add_argument("--cases", nargs="+", help="explicit subset of case names")
    parser.add_argument("--engines", nargs="+", default=ENGINES)
    parser.add_argument("--rounds", type=int)
    args = parser.parse_args()
    if not args.label.isidentifier() or not all(e.isidentifier() for e in args.engines):
        parser.error("use identifier labels and binary names")
    if len(set(args.engines)) != len(args.engines) or (
        args.rounds is not None and args.rounds < 1
    ):
        parser.error("need distinct engines and positive rounds")
    CACHE.mkdir(parents=True, exist_ok=True)
    cpu = int(os.getenv("BENCH_CPU", "2"))
    os.sched_setaffinity(0, {cpu})
    work = list(cases(args.mode, args.fetch))
    if args.cases:
        subset = set(args.cases)
        work = [item for item in work if item[0] in subset]
        if len(work) != len(subset):
            parser.error("unknown case in subset")
    rounds = args.rounds or (1 if args.mode in ("probe", "once") else 6)
    batch = {
        "once": 0,
        "probe": 1,
        "kernel": 4,
        "array": 32,
        "dispatch": 32,
        "mixed": 12,
        "keys": 4,
    }[args.mode]
    hashes = {
        e: hashlib.sha256((BIN / e).read_bytes()).hexdigest() for e in args.engines
    }
    deadline = time.monotonic() + 285
    with (CACHE / (args.label + ".jsonl")).open("x") as log:
        for trial in range(rounds):
            random.Random(517 + trial).shuffle(work)
            for j, (name, body, expected) in enumerate(work):
                path = CACHE / (args.label + ".js")
                path.write_text("(function(){\n" + body + "\n})()")
                i = (trial + j) % len(args.engines)
                for engine in args.engines[i:] + args.engines[:i]:
                    left = deadline - time.monotonic()
                    if left <= 0:
                        raise TimeoutError("suite deadline")
                    row = measure(engine, path, expected, batch, min(4, left))
                    row.update(
                        engine=engine,
                        sha256=hashes[engine],
                        case=name,
                        trial=trial,
                        engines=args.engines,
                        rounds=rounds,
                        batch=batch,
                        cpu=cpu,
                        mode=args.mode,
                        subset=args.cases,
                    )
                    print(json.dumps(row), file=log, flush=True)


if __name__ == "__main__":
    main()
