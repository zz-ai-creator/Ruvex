"""Measure creation and two calls on one function, across independent processes."""
import argparse
import json
from pathlib import Path
import statistics
import subprocess
import time

from dispatch_probe import digest, oracle

PRIMERS = {
    "arithmetic": "6*7",
    "object": "let o={x:42};o.x",
    "builtin": "Array.isArray([])?42:0",
}
CALLS = {
    "identity": "function f(x){return x} f(41);f(42)",
    "increment": "function f(x){return x+1} f(40);f(41)",
    "arrow": "const f=x=>x+1; f(40);f(41)",
}
INDIRECT = {
    "identity": "function f(x){return x} let g=f;g(41);g(42)",
    "increment": "function f(x){return x+1} let g=f;g(40);g(41)",
    "arrow": "const f=x=>x+1; let g=f;g(40);g(41)",
}
PHASES = ("setup", "prefix", "create", "inputs", "first", "reload", "second")


def run(binary, node, calls=CALLS):
    started = time.monotonic()
    version = oracle(node, {k: (s, 42) for k, s in {**PRIMERS, **calls}.items()})
    cases = [(a, b) for a in PRIMERS for b in calls]
    before = digest(binary)
    rows = {a + "-" + b: [] for a, b in cases}
    for i in range(16):
        pivot = i % len(cases)
        order = cases[pivot:] + cases[:pivot]
        for a, b in order[::(-1 if i % 2 else 1)]:
            left = 240 - (time.monotonic() - started)
            if left <= 0:
                raise TimeoutError("incomplete activation study")
            raw = subprocess.check_output(
                [binary, PRIMERS[a], calls[b]], timeout=min(10, left))
            values = json.loads(raw)
            if values is None:
                if calls is not CALLS:
                    raise ValueError("indirect activation missing")
                rows[a + "-" + b].append(None)
                continue
            if len(values) != 2 or any(len(v) != len(PHASES) for v in values):
                raise ValueError("unexpected phase count")
            if not all(type(t) is int and t >= 0 for v in values for t in v):
                raise ValueError("invalid clock reading")
            rows[a + "-" + b].append(values)
    if before != digest(binary):
        raise ValueError("changed binary")
    medians = {}
    for key, trials in rows.items():
        if all(t is None for t in trials):
            medians[key] = None
            continue
        if None in trials:
            raise ValueError("inconsistent activation")
        medians[key] = [dict(zip(PHASES, map(statistics.median, zip(*sample)), strict=True))
                        for sample in zip(*trials, strict=True)]
    return dict(binary=before, driver=digest(__file__), oracle=version,
                primers=PRIMERS, calls=calls, phases=PHASES, samples=rows,
                median_ns=medians, seconds=time.monotonic() - started)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--node", default="node")
    parser.add_argument("--indirect", action="store_true")
    args = parser.parse_args()
    if args.output.exists():
        raise FileExistsError(args.output)
    result = run(args.binary.resolve(), args.node, INDIRECT if args.indirect else CALLS)
    with args.output.open("x", encoding="utf8") as out:
        json.dump(result, out, indent=2)
    for key, medians in result["median_ns"].items():
        if medians is None:
            print(key, "eliminated")
            continue
        cold, warm = medians
        print(key, *(int(d[t]) for d in (cold, warm) for t in ("create", "first", "second")))
