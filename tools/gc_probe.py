"""Compare GC cadence on verified wordcode in serialized Release processes."""
import argparse
from hashlib import sha256
import json
from pathlib import Path
from statistics import median
import subprocess
from time import perf_counter

from paired import compare, quantile
from workspace import ROOT

POLICIES = (0, 64, 256, 1024, "reuse")
WIDTHS = (1, 128)
ROUNDS = 16


def observation(data):
    header, *samples = data.splitlines()
    allocations, peak, cycles, reused = map(int, header.split())
    if allocations != 416002 or len(samples) != 6500 or peak > 8 << 20:
        raise ValueError("invalid run")
    rows = [tuple(map(int, line.split())) for line in samples]
    if any(t <= 0 or n > cycles or live > peak for t, n, live in rows):
        raise ValueError("invalid sample")
    values = [ns for ns, _, _ in rows[500:]]
    gc = [rows[i][0] for i in range(500, len(rows)) if rows[i][1] > rows[i-1][1]]
    if not gc and not reused:
        raise ValueError("no post-warmup collection")
    return dict(peak=peak, collections=cycles, reused=reused, p50=quantile(values, .50),
                p95=quantile(values, .95), p99=quantile(values, .99), worst=max(values),
                mean=sum(values)/len(values), gc_p50=quantile(gc, .5) if gc else None)


def run(binary, out, reverse):
    deadline = perf_counter() + 260
    if out.resolve().is_relative_to(ROOT):
        raise ValueError("keep raw timing outside the repository")
    out.mkdir(parents=True, exist_ok=False)
    identity = sha256(binary.read_bytes()).hexdigest()
    trials = {(w, i): {} for w in WIDTHS for i in POLICIES}
    order = []
    for r in range(ROUNDS):
        cases = list(trials)
        if reverse:
            cases.reverse()
        k = (r // 2) % len(cases)
        cases = cases[k:] + cases[:k]
        if r % 2:
            cases.reverse()
        order.append(cases)
        for width, interval in cases:
            remaining = deadline - perf_counter()
            if remaining <= 0:
                raise TimeoutError("batch expired")
            raw = subprocess.check_output([binary, str(width), str(interval)], timeout=remaining)
            (out / f"{width}-{interval}-{r}.txt").write_bytes(raw)
            trials[width, interval][r] = observation(raw)
    if sha256(binary.read_bytes()).hexdigest() != identity:
        raise ValueError("binary changed")
    summary = {"binary": identity, "order": order, "warmup": 500, "measured": 6000, "groups": {}}
    for (width, interval), samples in trials.items():
        stats = {}
        for metric in samples[0]:
            values = {i: row[metric] for i, row in samples.items()}
            baseline = {i: row[metric] for i, row in trials[width, 0].items()}
            if metric in {"reused", "collections", "gc_p50"} or not interval:
                stats[metric] = {"candidate": None if None in values.values() else median(values.values())}
            else:
                stats[metric] = compare(values, baseline)
        summary["groups"][f"{width}/{interval}"] = {"stats": stats, "trials": samples}
        print(width, interval, {k: round(v["candidate"], 1) if v["candidate"] is not None else None for k, v in stats.items()})
    (out/"summary.json").write_text(json.dumps(summary, indent=2), encoding="utf8")


if __name__ == "__main__":
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument("binary", type=Path)
    args.add_argument("output", type=Path)
    args.add_argument("--reverse", action="store_true")
    opts = args.parse_args()
    run(opts.binary.resolve(), opts.output, opts.reverse)
