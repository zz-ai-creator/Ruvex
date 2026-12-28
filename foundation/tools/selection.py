"""Paired native storage comparisons. Build with --build before sampling."""

import argparse
import csv
import hashlib
import itertools
import json
import os
from pathlib import Path
import random
from statistics import median
import subprocess
import time

ROOT = Path(__file__).resolve().parents[1]
EXE = ".exe" if os.name == "nt" else ""
FAMILIES = ("object", "array", "sparse", "collection", "string", "value", "bigint")
BIG = ("limb64", "limb32", "baseline", "adaptive-cache", "batch-cache")
PROFILES = ("balanced", "compact", "throughput", "wide", "packed")
LAYOUTS = ("mixed", "wide", "packed")
TEXT = ("flat", "exact", "pooled", "managed", "pooled-exact")


def build(out):
    target = Path(os.environ["CARGO_TARGET_DIR"]).resolve()
    env = {k: v for k, v in os.environ.items() if not k.startswith("FIELD_")}
    env.update(FIELD_DIRECT_PASSES="1", FIELD_INLINE="2", FIELD_BRANCHES="4")

    def cargo(package, cfg, binaries):
        args = ["cargo", "build", "--locked", "--offline", "--release", "-j1",
                "-p", package, "--features", "diagnostic-general" + cfg]
        if package == "complement":
            args.append("--no-default-features")
        for name in binaries:
            args.extend(["--bin", name])
        subprocess.run(args, cwd=ROOT, env=env, check=True)
        for name, label in binaries.items():
            (out / (label + EXE)).write_bytes((target / "release" / (name + EXE)).read_bytes())
            (out / (label + EXE)).chmod(0o755)

    for profile in PROFILES[:3]:
        bins = ["array_group", "ordered_storage"]
        if profile == "balanced":
            bins += ["array_sparse", "direct", "sequence_object", "system", "text_batches"]
        cargo("foundation-probe", "" if profile == "balanced" else ",bench-" + profile,
              {b: profile + "-" + b for b in bins})
    env["FIELD_INLINE"] = "4"
    cargo("foundation-probe", "", {"flexible": "adaptive-flexible"})
    for name, features in zip(BIG, (",limb64", "", ",baseline", ",adaptive-cache,limb64", ",batch-cache,limb64")):
        cargo("complement", features, {"complement": name})


def integer_cases(seed, hold):
    rng = random.Random(seed)
    for width, live in itertools.product((3, 13, 33) if hold else (2, 8, 32), (1, 64)):
        x = rng.getrandbits(width * 32) | (1 << (width * 32 - 1))
        y = rng.getrandbits(width * 16) | 1
        x, y = rng.choice((1, -1)) * x, rng.choice((1, -1)) * y
        q = (abs(x) // abs(y)) * (1 if x * y >= 0 else -1)
        for op, z in dict(mul=x*y, div=q, rem=x-q*y, add=x+y, xor=x^y,
                          shl=x << 37, shr=x >> 37).items():
            b = 37 if op in ("shl", "shr") else y
            yield f"{op}-{width}-{live}", f"{op} {x:0{8*width+int(x<0)}x} {b:0{8*width+int(b<0)}x} 4096 {live}\n", z


def plans(family, hold):
    if family == "object":
        for mode in (("scatter-miss",) if hold else ("split-delete", "sharing", "mixed-growth")):
            yield mode, ("direct", "adaptive", "sequence")
    elif family == "sparse":
        yield "shuffle" if hold else "ascending", ("array", "tree", "hash")
    elif family == "array":
        yield "boundary" if hold else "lifetime", PROFILES
    elif family == "collection":
        for mode in ((6, 7) if hold else (2, 3)):
            yield str(mode), PROFILES
    elif family == "string":
        for width, mode in itertools.product((513,) if hold else (8, 96), range(3)):
            yield f"{width}-{mode}", TEXT
    elif family == "value":
        yield "509" if hold else "2048", LAYOUTS
    else:
        yield "irregular" if hold else "regular", BIG


def command(family, case, arm, seed):
    if family == "object":
        binary = dict(direct="balanced-direct", adaptive="adaptive-flexible",
                      sequence="balanced-sequence_object")[arm]
        return binary, [seed, "589", "--" + case, "mixed"]
    if family == "sparse":
        return "balanced-array_sparse", [seed, case, arm]
    if family in ("collection", "array"):
        profile = "balanced" if arm in LAYOUTS else arm
        layout = arm if arm in LAYOUTS else "mixed"
        if family == "array":
            return profile + "-array_group", [seed, "--" + case, layout]
        return profile + "-ordered_storage", [seed, case, layout]
    if family == "string":
        return "balanced-text_batches", [seed, *case.split("-"), arm]
    if family == "value":
        return "balanced-system", [seed, arm, case]
    return arm, ["blocks"]


def parse(family, case, lines, integers):
    # Yield key, phase names, times in ns, retained estimate and semantic digest.
    if family == "object" and lines.pop(0) != "589":
        raise ValueError("Unexpected atom base")
    if family == "bigint" and len(lines) != len(integers):
        raise ValueError("Missing integer results")
    if not lines:
        raise ValueError("Empty measurement")
    for i, line in enumerate(lines):
        v = line.split()
        if family == "bigint":
            name, _, expected = integers[i]
            if int(v[0], 16) != expected:
                raise ValueError("Integer oracle mismatch: " + name)
            yield name, [name.split("-")[0]], v[1:2], v[2], [v[0]]
        elif family == "value":
            label, _, n, reps, mem, digest, ns = line.split(",")
            yield label, [label.split("/")[1]], [ns], mem, [n, reps, digest]
        elif family == "string":
            yield case, "create read compare drop".split(), v[1:5], v[5], [v[0]]
        elif family == "sparse":
            yield v[0], ["build", "read", "edit"], v[1:4], None, v[4:]
        elif family == "array":
            yield v[0], "create push read write drop".split(), v[2:7], v[7], v[8:]+v[1:2]
        elif family == "collection":
            phases = "create insert hit miss overwrite scan churn rescan drop".split()
            yield v[0], phases, v[4:13], v[13], v[14:]+v[1:4]
        elif case == "sharing":
            yield "-".join(v[:3]), "setup first rest overwrite edit".split(), v[3:8], v[9], v[10:]
        elif case == "mixed-growth":
            yield "-".join(v[:2]), ["setup", "build"], v[2:4], v[4], v[5:]
        else:
            yield "-".join(v[:2]), "build first second later scan read".split(), v[4:10], v[3], v[10:]


def counters(proc):
    """Read the completed child on Windows. Never infer cycles from wall time."""
    if os.name != "nt":
        return None, None, None
    import ctypes as c
    from ctypes import wintypes as w

    class Memory(c.Structure):
        _fields_ = [("cb", w.DWORD), ("faults", w.DWORD), ("peak", c.c_size_t),
                    ("rest", c.c_size_t * 8)]

    handle = w.HANDLE(int(proc._handle))
    mem = Memory()
    mem.cb = c.sizeof(mem)
    cycles = c.c_ulonglong()
    times = [w.FILETIME() for _ in range(4)]
    kernel = c.WinDLL("kernel32", use_last_error=True)
    if not (kernel.QueryProcessCycleTime(handle, c.byref(cycles))
            and kernel.GetProcessTimes(handle, *map(c.byref, times))
            and c.WinDLL("psapi", use_last_error=True).GetProcessMemoryInfo(handle, c.byref(mem), mem.cb)):
        raise c.WinError()
    ticks = sum(t.dwLowDateTime + (t.dwHighDateTime << 32) for t in times[2:])
    return cycles.value, ticks * 100, mem.peak


CRITICAL = {
    "object": {"read", "scan", "first", "second", "later", "edit"},
    "array": {"push", "read"},
    "sparse": {"build", "read", "edit"},
    "collection": {"insert", "hit", "churn"},
    "string": {"create", "read"},
    "bigint": {"mul", "div", "rem"},
    "value": {"materialized", "direct", "transfer", "transfer-disjoint", "transfer-alternating"},
}


def compare(family, phases, processes):
    """Compare matched runs. Flag regressions without declaring a winner."""
    reference = next(plans(family, False))[1][0]
    groups = {}

    def add(row, case, label, metric, amount):
        group = row["holdout"], case, label, metric
        series = groups.setdefault(group, {}).setdefault(row["arm"], {})
        key = row["trial"], row["seed"]
        series[key] = series.get(key, 0) + amount

    for row in processes:
        for metric in ("ns", "cycles"):
            if row[metric] is not None:
                add(row, "all", "all", metric, row[metric])
    for row in phases:
        add(row, row["case"], "all", row["operation"], row["ns"])
        add(row, row["case"], row["label"], row["operation"], row["ns"])

    for (hold, case, label, metric), results in groups.items():
        control = results[reference]
        tolerance = 1.05 if case == "all" else 1.10 if metric in CRITICAL[family] else 1.15
        for arm, series in results.items():
            if arm == reference:
                continue
            if series.keys() != control.keys():
                raise ValueError("Unpaired trials")
            ratios = [series[k] / v for k, v in control.items() if v]
            ratio = median(ratios) if len(ratios) == len(control) else None
            yield dict(family=family, holdout=hold, case=case, label=label,
                       metric=metric, reference=reference, arm=arm,
                       base=median(control.values()), candidate=median(series.values()),
                       paired_ratio=ratio, tolerance=tolerance, trials=len(control),
                       review="resolution" if ratio is None else "regression" if ratio > tolerance else "")


def check_rows(family, case, records):
    expected = {"value": 21, "array": 16 if case == "boundary" else 8,
                "sparse": 4, "collection": 13, "string": 1, "bigint": 42,
                "object": {"sharing": 48, "mixed-growth": 8}.get(case, 34)}
    if len(records) != expected[family] or len({r[0] for r in records}) != len(records):
        raise ValueError(f"Unexpected or duplicate rows in {family} {case}")


def sample(out, family, pairs, seed):
    images = {}
    rows = []
    processes = []
    start = time.monotonic()
    for hold in (False, True):
        for case, arms in plans(family, hold):
            for trial in range(2 * pairs):
                key = seed + 104729 * (trial // 2) + 300007 * hold
                order = list(arms)
                random.Random(key).shuffle(order)
                expected = None
                inputs = list(integer_cases(key, hold)) if family == "bigint" else []
                for arm in order[::1 - 2 * (trial % 2)]:
                    binary, args = command(family, case, arm, str(key))
                    path = out / (binary + EXE)
                    if binary not in images:
                        images[binary] = hashlib.sha256(path.read_bytes()).hexdigest()
                    timeout = min(30, 250 - (time.monotonic() - start))
                    if timeout <= 0:
                        raise TimeoutError("Split this family into shorter runs")
                    with subprocess.Popen([path, *args], text=True, stdin=subprocess.PIPE,
                                          stdout=subprocess.PIPE) as child:
                        try:
                            data, _ = child.communicate("".join(x[1] for x in inputs), timeout=timeout)
                        except subprocess.TimeoutExpired:
                            child.kill()
                            child.wait()
                            raise
                        if child.returncode:
                            raise RuntimeError((binary, args, child.returncode))
                        cycles, cpu, peak = counters(child)
                    meta = dict(family=family, holdout=hold, case=case, arm=arm, trial=trial, seed=key)
                    records = list(parse(family, case, data.splitlines(), inputs))
                    check_rows(family, case, records)
                    check = []
                    total = 0
                    for label, phases, times, mem, digest in records:
                        if not digest or len(phases) != len(times):
                            raise ValueError((meta, label))
                        check.append((label, digest))
                        for op, ns in zip(phases, times):
                            total += int(ns)
                            rows.append(dict(**meta, label=label, operation=op, ns=int(ns),
                                             bytes=int(mem) if mem is not None else None, digest=" ".join(digest)))
                    if expected is not None and expected != check:
                        raise ValueError(f"Different results for {meta}")
                    expected = check
                    processes.append(dict(**meta, ns=total, cycles=cycles, cpu_ns=cpu, peak=peak))
    for binary, sha in images.items():
        if hashlib.sha256((out / (binary + EXE)).read_bytes()).hexdigest() != sha:
            raise ValueError("Image changed during sampling")
    print(family, len(processes), "launches,", len(rows), "phase samples", flush=True)
    return rows, processes, images


def save(path, records):
    with path.open("w", newline="", encoding="utf-8") as stream:
        writer = csv.DictWriter(stream, fieldnames=list(records[0]))
        writer.writeheader()
        writer.writerows(records)


def aggregate(records, keys, fields):
    # Sum timed work by launch first, then take the median. Memory is a peak.
    groups = {}
    for row in records:
        group = tuple(row[k] for k in keys)
        trial = groups.setdefault(group, {}).setdefault(row["trial"], {})
        for k in fields:
            if row[k] is not None:
                prior = trial.get(k, 0)
                trial[k] = max(prior, row[k]) if k in ("peak", "bytes") else prior + row[k]
    for group, trials in sorted(groups.items()):
        yield dict(zip(keys, group), launches_per_case=len(trials),
                   **{k: median(t[k] for t in trials.values()) if k in trials[0] else None
                      for k in fields})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--build", action="store_true")
    parser.add_argument("--pairs", type=int, default=3)
    parser.add_argument("--seed", type=int, default=724201)
    parser.add_argument("--family", choices=FAMILIES, action="append")
    parser.add_argument("--run", default="samples")
    opts = parser.parse_args()
    out = opts.directory.resolve()
    if not out.is_relative_to((ROOT.parent / "target").resolve()):
        parser.error("Use an ignored output directory under target")
    if not 1 <= opts.pairs <= 12 or not 0 < opts.seed < 2**31 or not opts.run.isidentifier():
        parser.error("Invalid sample parameters")
    if any(k.startswith("FIELD_") for k in os.environ):
        parser.error("Clear FIELD_ overrides for a controlled run")
    out.mkdir(exist_ok=True, parents=True)
    if opts.build:
        if not Path(os.environ["CARGO_TARGET_DIR"]).resolve().is_relative_to((ROOT.parent / "target").resolve()):
            parser.error("Set CARGO_TARGET_DIR under target")
        build(out)
    results = out / opts.run
    results.mkdir()
    for family in dict.fromkeys(opts.family or FAMILIES):
        phases, processes, hashes = sample(out, family, opts.pairs, opts.seed)
        keys = ["family", "holdout", "arm"]
        dest = results / family
        dest.mkdir()
        save(dest / "raw.csv", phases)
        save(dest / "paired.csv", list(compare(family, phases, processes)))
        save(dest / "processes.csv", processes)
        save(dest / "summary.csv", list(aggregate(processes, keys, ["ns", "cycles", "cpu_ns", "peak"])))
        save(dest / "operations.csv", list(aggregate(phases, keys + ["case", "operation"], ["ns", "bytes"])))
        (dest / "images.json").write_text(json.dumps(hashes, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
