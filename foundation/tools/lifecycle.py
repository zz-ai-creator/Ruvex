"""Validate paired lifecycle traces and match timed batches to capacity events."""

import argparse
import json
from pathlib import Path
from statistics import median


def parse(text):
    frames = []
    for line in text.splitlines():
        row = tuple(map(int, line.split()))
        if len(row) != 13 or min(row) < 0:
            raise ValueError("expected 13 unsigned fields per frame")
        if frames and row[0] <= frames[-1][0]:
            raise ValueError("frame identifiers must increase")
        if any(t and not n for n, t in zip(row[1:5], row[5:9])):
            raise ValueError("timed empty phase")
        if row[9] > row[2] or row[10] > row[2] or bool(row[10]) != bool(row[11]):
            raise ValueError("invalid append counters")
        frames.append(row)
    if not frames or sum(r[1] for r in frames) != 4096 or sum(r[4] for r in frames) != 4096:
        raise ValueError("incomplete population")
    if not any(r[2] for r in frames):
        raise ValueError("missing writes")
    return frames


def signature(rows):
    return [(r[:5], r[-1]) for r in rows]


def p99(samples):
    if not samples:
        return None
    return sorted(samples)[(99 * len(samples) - 1) // 100]


def summarize(rows, audit):
    if signature(rows) != signature(audit):
        raise ValueError("audit plan or digest mismatch")
    if any(any(row[9:12]) for row in rows):
        raise ValueError("instrumented data in timed input")
    growth = [row[6] for row, diag in zip(rows, audit) if diag[9]]
    if not growth:
        raise ValueError("missing growth audit")
    batches = [sum(row[5:9]) for row in rows]
    return dict(
        total_ns=sum(batches),
        create_ns=sum(r[5] for r in rows),
        append_ns=sum(r[6] for r in rows),
        exchange_ns=sum(r[7] for r in rows),
        release_ns=sum(r[8] for r in rows),
        peak_ns=max(batches),
        frame_p99_ns=p99(batches),
        growth_batches=len(growth),
        growth_p99_ns=p99(growth),
        growth_max_ns=max(growth),
        growth_count=sum(r[9] for r in audit),
        relocated_count=sum(r[10] for r in audit),
        relocated_bytes=sum(r[11] for r in audit),
    )


def compare(pairs):
    expected = signature(pairs[0][0])
    if any(signature(rows) != expected for rows, _ in pairs):
        raise ValueError("cross-arm plan or digest mismatch")
    return [summarize(rows, audit) for rows, audit in pairs]


def aggregate(runs):
    """Pool individual events across matched runs, keeping each arm separate."""
    if not runs or not runs[0] or any(len(run) != len(runs[0]) for run in runs):
        raise ValueError("incomplete comparison")
    results = [compare(run) for run in runs]
    output = []
    for arm, samples in enumerate(zip(*results)):
        batches = []
        growth = []
        for run in runs:
            rows, audit = run[arm]
            batches.extend(sum(r[5:9]) for r in rows)
            growth.extend(r[6] for r, a in zip(rows, audit) if a[9])
        record = {key: median(s[key] for s in samples) for key in samples[0]}
        record.update(
            runs=len(runs),
            growth_batches=len(growth),
            peak_ns=max(batches),
            frame_p99_ns=p99(batches),
            growth_p99_ns=p99(growth),
            growth_max_ns=max(growth),
        )
        output.append(record)
    return output


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("traces", nargs="+", type=Path, help="timed and audit files per arm")
    parser.add_argument("--arms", type=int, help="number of pairs per run, in fixed order")
    args = parser.parse_args()
    paths = args.traces
    arms = len(paths) // 2 if args.arms is None else args.arms
    if arms < 2 or len(paths) % (2 * arms):
        parser.error("provide at least two pairs per run, with complete runs")
    traces = [parse(path.read_text(encoding="utf-8")) for path in paths]
    pairs = list(zip(traces[::2], traces[1::2]))
    runs = [pairs[i:i + arms] for i in range(0, len(pairs), arms)]
    print(json.dumps(aggregate(runs), indent=2))


if __name__ == "__main__":
    main()
