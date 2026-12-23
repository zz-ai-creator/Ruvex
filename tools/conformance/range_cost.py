"""Measure cumulative VM fuel for dense writes, text construction and matching."""
import argparse
import json
from pathlib import Path
from time import perf_counter, perf_counter_ns
from statistics import median
from hashlib import sha256

import limits
import run


def source(size, stage, matches=1):
    if not 1 <= matches <= 256:
        raise ValueError("invalid match count")
    if not 0 < size <= 0x110000 or stage not in ("fill", "text", "match"):
        raise ValueError("invalid code point range or stage")
    flush = "" if stage == "fill" else "s += String.fromCodePoint.apply(null, a);"
    check = r"if (!/^[\s\S]+$/u.test(s)) throw 1;" if stage == "match" else ""
    if check and matches > 1:
        check = f"for (let k=0;k<{matches};k++) {{ {check} }}"
    units = 0 if stage == "fill" else size + max(0, size - 0x10000)
    return f"""
function generate(n) {{
    let a = [], s = "";
    for (let i = 0, x = 0; x < n; x++) {{
        a[i++] = x;
        if (i === 10000) {{
            {flush}
            a.length = i = 0;
        }}
    }}
    {flush if size % 10000 else ""}
    {check}
    return s.length;
}}
if (generate({size}) !== {units}) throw 2;
""".encode("ascii")


def diagnose(host, size, trials=1, matches=1):
    if not 1 <= trials <= 64:
        raise ValueError("invalid trial count")
    deadline = perf_counter() + 270
    stages = ("fill", "text", "match")
    packets = {stage: run.packet(dict(flags=["raw"], scope="script", locale=[]),
                                 "raw", source(size, stage, matches), [])
               for stage in stages}
    samples = {stage: [] for stage in stages}
    results = {}
    for trial in range(trials):
        start = trial % len(stages)
        for stage in stages[start:] + stages[:start]:
            before = perf_counter_ns()
            result = limits.measure(host, packets[stage], "fuel-only", deadline)
            elapsed = perf_counter_ns() - before
            if result["status"] != "normal":
                raise ValueError(f"{stage}: {result}")
            if result != results.setdefault(stage, result):
                raise ValueError(f"inconsistent diagnostic counters for {stage}")
            samples[stage].append(elapsed)
    previous = 0
    for stage in stages:
        result = results[stage]
        yield dict(points=size, stage=stage, delta=result["used"] - previous,
                   packet_sha256=sha256(packets[stage]).hexdigest(),
                   matches=matches if stage == "match" else 0,
                   process_ns=samples[stage], median_process_ns=median(samples[stage]), **result)
        previous = result["used"]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("host", type=Path)
    parser.add_argument("--points", type=int, default=1_000_000)
    parser.add_argument("--trials", type=int, default=1)
    parser.add_argument("--matches", type=int, default=1)
    args = parser.parse_args()
    for record in diagnose(args.host.resolve(), args.points, args.trials, args.matches):
        print(json.dumps(record))
