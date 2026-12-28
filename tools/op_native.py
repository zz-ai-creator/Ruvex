"""Exclusive native heap diagnostics. Emit one portable JSON receipt on stdout."""
import argparse
import csv
from hashlib import sha256
import io
import json
from pathlib import Path
from statistics import median
import subprocess
import time

LAYOUTS = (4, 1)
KINDS = ("object", "array", "dense16", "text4", "text128", "integer4")
ORDER = [(k, n) for k in KINDS for n in (64, 1024, 16384)]
RESERVE = [(k, 2054) for k in KINDS]
TIMES = ("allocation_ns", "retain_half_gc_ns", "release_gc_ns", "refill_ns")
COUNTERS = ("allocations", "live_bytes", "peak_bytes", "requested_bytes", "half_bytes",
            "reclaimed_bytes", "mark_visits", "slots_after_gc", "handle_bytes",
            "value_bytes", "value_alignment")


def matrix(validation, fields, scopes=False):
    if fields and scopes:
        raise ValueError("select one heap suite")
    if scopes:
        return [(f"scope{width}", n) for width in (0, 1, 8, 32)
                for n in ((2054,) if validation else (64, 1024, 16384))]
    if fields:
        return [(f"{k}{width}", 514 if validation else 256)
                for k in ("named", "numeric", "mixed") for width in (4, 32, 128)]
    return RESERVE if validation else ORDER


def parse(text, reverse, validation=False, fields=False, scopes=False):
    return parse_rows(text, reverse, matrix(validation, fields, scopes))


def parse_rows(text, reverse, order):
    reader = csv.DictReader(io.StringIO(text))
    if reader.fieldnames != ["kind", "count", *TIMES, *COUNTERS]:
        raise ValueError("invalid heap receipt schema")
    result = {}
    for expected, row in zip(order[::-1] if reverse else order, reader, strict=True):
        if None in row or (row["kind"], int(row["count"])) != expected:
            raise ValueError("unexpected heap case")
        data = {k: int(row[k]) for k in TIMES + COUNTERS}
        n = expected[1]
        if (min(data.values()) < 0 or data["allocations"] < n or data["slots_after_gc"] != n
                or data["mark_visits"] != n // 2 or data["live_bytes"] == 0
                or data["half_bytes"] * 2 != data["live_bytes"]
                or data["live_bytes"] != data["reclaimed_bytes"]
                or data["peak_bytes"] < data["live_bytes"]):
            raise ValueError("inconsistent heap counters")
        result[expected] = data
    return result


def sample(binary, reverse, validation, start, fields=False, scopes=False):
    mode = "scopes" if scopes else "fields" if fields else "native"
    # Isolate widths so previous allocation sizes cannot warm a different
    # allocator bucket in just one of the compared binaries.
    order = matrix(validation, fields, scopes)
    groups = list(dict.fromkeys(k for k, _ in order)) if scopes else [None]
    if reverse:
        groups.reverse()
    result = {}
    for group in groups:
        args = [binary, mode + ("-validation" if validation else "")]
        if group:
            args.append(group)
        if reverse:
            args.append("--reverse")
        remaining = 270 - (time.monotonic() - start)
        if remaining <= 0:
            raise TimeoutError("native probe deadline")
        proc = subprocess.run(args, check=True, stdout=subprocess.PIPE, text=True, timeout=remaining)
        expected = [key for key in order if group is None or key[0] == group]
        result.update(parse_rows(proc.stdout, reverse, expected))
    return result


def score(pair):
    before, after = pair
    if min(before + after) <= 0:
        return {"status": "timer-resolution"}
    ratios = [b / a for a, b in zip(before, after, strict=True)]
    faster = sum(r < 1 for r in ratios)
    slower = sum(r > 1 for r in ratios)
    ratio = median(ratios)
    status = "inconclusive"
    if faster >= 12 and ratio < 1:
        status = "win"
    elif slower >= 12 and ratio > 1.05:
        status = "regression"
    return dict(status=status, median_ratio=ratio, faster=faster, slower=slower)


def paired(candidate, baseline, validation=False, fields=False, scopes=False):
    """Run both orders for each matrix direction, comparing identical heap work."""
    start = time.monotonic()
    binaries = (baseline, candidate)
    digests = [sha256(p.read_bytes()).hexdigest() for p in binaries]
    counters = {}
    series = {k: [] for k in matrix(validation, fields, scopes)}
    for trial in range(-2, 16):
        reverse = bool(trial % 2)
        runs = [None, None]
        for side in ((1, 0) if trial % 4 in (1, 2) else (0, 1)):
            runs[side] = sample(binaries[side], reverse, validation, start, fields, scopes)
        for key in series:
            before, after = (run[key] for run in runs)
            for row in (before, after):
                values = {k: row[k] for k in COUNTERS}
                if counters.setdefault(key, values) != values:
                    raise ValueError("heap accounting differs across samples")
            if trial >= 0:
                series[key].append((before, after))
    if digests != [sha256(p.read_bytes()).hexdigest() for p in binaries]:
        raise ValueError("native executable changed")
    result = dict(schema="scopes-pair-v1" if scopes else "fields-pair-v1" if fields else "native-pair-v1", baseline_sha256=digests[0],
                  candidate_sha256=digests[1], rounds=16, warmups=2,
                  order="ABBA", validation=validation, cases=len(series),
                  wall_seconds=time.monotonic()-start)
    if validation:
        result["totals_ns"] = {
            t: [[sum(rows[i][side][t] for rows in series.values()) for i in range(16)]
                for side in (0, 1)] for t in TIMES}
    else:
        result["rows"] = [
            dict(kind=k[0], count=k[1], counters=counters[k],
                 samples={t: [[pair[side][t] for pair in pairs] for side in (0, 1)]
                          for t in TIMES})
            for k, pairs in series.items()]
    for row in ([result] if validation else result["rows"]):
        samples = row["totals_ns" if validation else "samples"]
        row["comparisons"] = {t: score(samples[t]) for t in TIMES}
    return result


def measure(binary, validation=False, fields=False, scopes=False):
    start = time.monotonic()
    digest = sha256(binary.read_bytes()).hexdigest()
    samples = {key: [] for key in matrix(validation, fields, scopes)}
    for trial in range(-2, 16):
        reverse = bool(trial % 2)
        for key, data in sample(binary, reverse, validation, start, fields, scopes).items():
            if trial >= 0:
                samples[key].append(data)
    if sha256(binary.read_bytes()).hexdigest() != digest:
        raise ValueError("native executable changed")
    rows = []
    for (kind, count), series in samples.items():
        if any(len({row[k] for row in series}) != 1 for k in COUNTERS):
            raise ValueError("unstable heap accounting")
        rows.append(dict(kind=kind, count=count, counters={k: series[0][k] for k in COUNTERS},
                         median={k: median(r[k] for r in series) for k in TIMES},
                         samples={k: [r[k] for r in series] for k in TIMES}))
    if validation:
        return dict(schema="scopes-validation-v1" if scopes else "fields-validation-v1" if fields else "native-validation-v1", binary_sha256=digest, rounds=16,
                    warmups=2, cases=len(rows), wall_seconds=time.monotonic()-start,
                    totals_ns={k: [sum(r["samples"][k][i] for r in rows) for i in range(16)]
                               for k in TIMES},
                    total_live_bytes=sum(r["counters"]["live_bytes"] for r in rows),
                    max_peak_bytes=max(r["counters"]["peak_bytes"] for r in rows))
    return dict(schema="scopes-heap-v1" if scopes else "fields-heap-v1" if fields else "native-heap-v1", binary_sha256=digest, rounds=16, warmups=2,
                order="alternating-forward-reverse", wall_seconds=time.monotonic()-start, rows=rows)


def layout(binary, validation):
    digest = sha256(binary.read_bytes()).hexdigest()
    cmd = "layout-validation" if validation else "layout"
    proc = subprocess.run([binary, cmd], check=True, capture_output=True, text=True, timeout=270)
    rows = [list(map(int, line.split())) for line in proc.stdout.splitlines()]
    count = LAYOUTS[int(validation)]
    if (len(rows) != 16 or any(len(r) != 3 or r[0] != count or min(r[1:]) <= 0 for r in rows)
            or sha256(binary.read_bytes()).hexdigest() != digest):
        raise ValueError("invalid layout measurement")
    return dict(schema="layout-v1", binary_sha256=digest, layouts=count, validation=validation,
                rounds=16, warmups=2, continuous_ns=[r[1] for r in rows],
                resume_each_word_ns=[r[2] for r in rows])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--validation", action="store_true")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--layout", action="store_true")
    mode.add_argument("--scopes", action="store_true", help="Measure lexical environment storage")
    mode.add_argument("--fields", action="store_true", help="Measure initial descriptor creation")
    parser.add_argument("--baseline", type=Path, help="Run paired native heap measurements")
    args = parser.parse_args()
    if args.baseline:
        if args.layout:
            parser.error("--baseline requires native heap measurements")
        print(json.dumps(paired(args.binary.resolve(), args.baseline.resolve(), args.validation, args.fields, args.scopes), indent=2))
        raise SystemExit
    binary = args.binary.resolve()
    report = layout(binary, args.validation) if args.layout else measure(binary, args.validation, args.fields, args.scopes)
    print(json.dumps(report, indent=2))
