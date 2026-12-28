"""Time construction and invocation separately for repeatable Script inputs."""
import argparse
import json
import statistics
import subprocess
import time
from pathlib import Path

import activation_workloads
import dispatch_probe as probe
import key_growth_workloads
import op_baseline
import paired
import symbol_suffix_workloads

SUITES = {"parameter-spread": activation_workloads.PARAMETER_SPREAD,
          "parameters": activation_workloads.PARAMETER_READS,
          "symbol-position": symbol_suffix_workloads.POSITIONS,
          "symbol-delete": symbol_suffix_workloads.DELETIONS,
          "symbol-write": symbol_suffix_workloads.MUTATIONS,
          "symbol-read": symbol_suffix_workloads.READS,
          "access": op_baseline.workloads("access"),
          "table-width": key_growth_workloads.WIDTHS,
          "table-mutation": key_growth_workloads.MUTATIONS}
COLUMNS = ("start", "first", "restart", "second", "fuel_first", "fuel_second",
           "peak_first", "peak_second")


def decode(line):
    samples = json.loads(line)
    if (not isinstance(samples, list) or len(samples) != 12 or
            any(not isinstance(row, list) or len(row) != len(COLUMNS) or
                any(type(x) is not int or x < 0 for x in row) for row in samples)):
        raise ValueError("bad phase samples")
    for row in samples:
        if row[6] > row[7]:
            raise ValueError("peak decreased")
    return samples


def costs(rows):
    data = rows[3:]
    values = {key: statistics.median(col) for key, col in zip(COLUMNS, zip(*data), strict=True)}
    values["fresh"] = statistics.median(r[0] + r[1] for r in data)
    values["reuse"] = statistics.median(r[2] + r[3] for r in data)
    return values


def report(pair, names):
    result = {}
    for name in names:
        rows = [[costs(t[i][name]) for t in pair] for i in (0, 1)]
        summary = {}
        for key in rows[0][0]:
            a, b = [{n: row[key] for n, row in enumerate(run)} for run in rows]
            if key in ("first", "second", "fresh", "reuse") and min(*a.values(), *b.values()) > 0:
                summary[key] = paired.compare(b, a)
            else:
                summary[key] = dict(reference=statistics.median(a.values()),
                                    candidate=statistics.median(b.values()))
        result[name] = summary
    return result


def access_costs(trials):
    return {
        phase: [probe.access_costs([
            {k: costs(rows)[phase] for k, rows in pair[i].items()}
            for pair in trials]) for i in (0, 1)]
        for phase in ("first", "second")
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("runners", nargs=2, type=Path)
    parser.add_argument("--suite", choices=SUITES, default="access")
    parser.add_argument("--node", default="node")
    parser.add_argument("--reverse", action="store_true")
    args = parser.parse_args()
    if args.output.exists():
        parser.error("use a fresh output")
    start = time.monotonic()
    cases = SUITES[args.suite]
    hashes = [probe.digest(p) for p in args.runners]
    oracle = probe.oracle(args.node, cases)
    trials = []
    for names, order in probe.rotation(list(cases), 2, 16, args.reverse):
        text = "".join(f"{cases[k][1]}\t{cases[k][0]}\n" for k in names)
        row = [None, None]
        for i in order:
            remaining = 250 - (time.monotonic() - start)
            if remaining <= 0:
                raise TimeoutError("phase trial deadline")
            lines = subprocess.run([args.runners[i], "--phases"], input=text, text=True,
                                   stdout=subprocess.PIPE, check=True,
                                   timeout=min(25, remaining)).stdout.splitlines()
            row[i] = {k: decode(line) for k, line in zip(names, lines, strict=True)}
        trials.append(row)
    if hashes != [probe.digest(p) for p in args.runners]:
        raise ValueError("runner changed")
    result = dict(sha256=hashes, driver=probe.digest(__file__), oracle=oracle,
                  suite=args.suite, reverse=args.reverse, columns=COLUMNS, warmup=3,
                  trials=trials, summary=report(trials, list(cases)), cases=cases,
                  seconds=time.monotonic() - start)
    if args.suite == "access":
        result["access_costs"] = access_costs(trials)
    with args.output.open("x", encoding="utf8") as out:
        json.dump(result, out, allow_nan=False)


if __name__ == "__main__":
    main()
