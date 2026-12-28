"""Verify all rounds, input identities and executable hashes before aggregation."""
import argparse
import hashlib
from collections import defaultdict
import json
import re
from pathlib import Path
from statistics import median

import engine_matrix


def unique_object(pairs):
    fields = dict(pairs)
    if len(fields) != len(pairs):
        raise ValueError("duplicate JSON field")
    return fields


def read_hosts(path):
    hosts = json.loads(path.read_bytes(), object_pairs_hook=unique_object)
    if not isinstance(hosts, dict) or not hosts or any(
        not name or name == "comparisons" or name == "paired"
        or not isinstance(digest, str) or not re.fullmatch("[0-9a-f]{64}", digest)
        for name, digest in hosts.items()
    ):
        raise ValueError("invalid adapter identity")
    return hosts


def read_row(line):
    row = json.loads(line, object_pairs_hook=unique_object)
    keys = {"case", "trial", "engine", "ns", "batches", "compile_ns", "wall_ns", "rss"}
    if (not isinstance(row, dict) or row.keys() != keys
            or type(row["trial"]) is not int or row["trial"] not in range(16)
            or not isinstance(row["case"], str) or not isinstance(row["engine"], str)
            or not isinstance(row["batches"], list) or len(row["batches"]) != 7):
        raise ValueError("unexpected record")
    values = [*row["batches"], row["ns"], row["rss"], row["wall_ns"], row["compile_ns"]]
    if not all(type(v) in (float, int) and 0 < v < 2**64 for v in values):
        raise ValueError("non-positive or invalid measurement")
    if median(row["batches"]) != row["ns"]:
        raise ValueError("invalid batch summary")
    return row


def operation_costs(rows, hosts):
    """Paired ns per extra JS iteration, including loop control and optimization effects."""
    result = {}
    for op in ("loop", "add", "multiply", "xor", "branch", "local", "read",
               "write", "array", "inline", "call"):
        result[op] = {}
        for name in hosts:
            short = rows[f"op-{op}-32", name]
            long = rows[f"op-{op}-128", name]
            result[op][name] = [(long[i]["ns"] - short[i]["ns"]) / 96 for i in range(16)]
    for op, control in (("call", "inline"), ("read", "local"), ("write", "add")):
        result[f"{op}-minus-{control}"] = {
            name: [x - y for x, y in zip(result[op][name], result[control][name])]
            for name in hosts
        }
    return {key: {name: median(values) for name, values in engines.items()}
            for key, engines in result.items()}


def summarize(fixtures, folders, paired=None, candidate=None, *, data=False,
              serialization=False, records=False, cases=None, operations=False, typed=False, array_diagnostics=False, capture=None, operation_suite=None):
    if operation_suite is not None and any((operations, typed, array_diagnostics, records, data, serialization, cases)):
        raise ValueError("operation suite must be verified independently")
    if operations:
        if cases or data or serialization or paired or candidate or typed or array_diagnostics:
            raise ValueError("operation estimates require the complete operation suite alone")
        records = True
    if operation_suite is not None:
        suite = operation_suite
    elif array_diagnostics:
        from engine_types import array_diagnostics as arrays
        suite = arrays()
    elif typed:
        from engine_types import typed_operations
        suite = typed_operations()
    elif records:
        from engine_records import records as record_suite
        suite = record_suite(fixtures, data, serialization)
    else:
        suite = engine_matrix.select_workloads(fixtures, data, serialization)
    expected = {name: src for name, src, _ in suite}
    if operations:
        expected = {k: v for k, v in expected.items() if k.startswith("op-")}
    if cases is not None:
        if not cases or len(set(cases)) != len(cases) or not set(cases) <= expected.keys():
            raise ValueError("unknown or duplicate workload")
        expected = {name: expected[name] for name in cases}
    hosts = None
    rows = defaultdict(dict)
    checked = set()
    schedule = None
    for folder in folders:
        identity = read_hosts(folder / "hosts.json")
        if not identity or (hosts is not None and hosts != identity):
            raise ValueError("adapter set changed")
        hosts = identity
        plan = folder / "order.json"
        current = ("mirror-pairs", *identity) if plan.exists() else ("rotate",)
        if schedule is not None and schedule != current:
            raise ValueError("mixed measurement schedules")
        schedule = current
        ordered = None
        if plan.exists():
            spec = json.loads(plan.read_bytes(), object_pairs_hook=unique_object)
            first, stop = spec["first"], spec["stop"]
            names = spec["cases"]
            if (spec["protocol"] != "mirror-pairs" or spec["engines"] != list(identity)
                    or not 0 <= first < stop <= 16 or not names
                    or len(names) != len(expected) or set(names) != set(expected)):
                raise ValueError("invalid mirrored schedule")
            ordered = ((trial, case, name) for trial in range(first, stop)
                       for case in names[trial % len(names):] + names[:trial % len(names)]
                       for name in engine_matrix.trial_order(list(identity), trial, True))
        captured = []
        digest = hashlib.sha256()
        with (folder / "runs.jsonl").open("rb") as stream:
            for line in stream:
                if capture is not None:
                    digest.update(line)
                item = read_row(line)
                case, name, trial = item["case"], item["engine"], item["trial"]
                if ordered is not None and next(ordered, None) != (trial, case, name):
                    raise ValueError("unexpected mirrored trial order")
                if case not in expected or name not in hosts or trial not in range(16):
                    raise ValueError("unexpected record")
                if trial in rows[case, name]:
                    raise ValueError("duplicate trial")
                if (folder, case) not in checked:
                    if (folder / (case + ".js")).read_bytes() != expected[case].encode():
                        raise ValueError("script changed")
                    checked.add((folder, case))
                rows[case, name][trial] = item
                if capture is not None:
                    captured.append(item)
        if ordered is not None and next(ordered, None) is not None:
            raise ValueError("incomplete mirrored schedule")
        if capture is not None:
            capture.append((identity, captured, digest.hexdigest()))
    if not hosts or set(rows) != {(case, name) for case in expected for name in hosts}:
        raise ValueError("missing adapter or workload")
    result = {}
    for case in expected:
        result[case] = {}
        for name in hosts:
            trials = rows[case, name]
            if len(trials) != 16:
                raise ValueError("incomplete trial matrix")
            result[case][name] = {key: median(row[key] for row in trials.values())
                                  for key in ("ns", "compile_ns", "rss", "wall_ns")}
        if candidate is not None:
            if candidate not in hosts or len(hosts) < 2 or len(set(hosts.values())) != len(hosts):
                raise ValueError("expected a candidate and distinct reference adapters")
            result[case]["comparisons"] = {
                name: comparison(rows[case, name], rows[case, candidate])
                for name in hosts if name != candidate
            }
        if paired:
            old, new = paired
            if old == new or set(paired) != set(hosts) or hosts[old] == hosts[new]:
                raise ValueError("expected two distinct paired adapters")
            result[case]["paired"] = comparison(rows[case, old], rows[case, new])
    if operations:
        return operation_costs(rows, hosts)
    return result


def comparison(reference, candidate):
    ratios = [candidate[i]["ns"] / reference[i]["ns"] for i in range(16)]
    return dict(ratio=median(ratios), faster=sum(x < 1 for x in ratios),
                slower=sum(x > 1 for x in ratios))


def scorecard(result):
    references = next(iter(result.values()))["comparisons"]
    for name in references:
        cases = {key: row["comparisons"][name] for key, row in result.items()}
        yield name, dict(
            total=len(cases),
            stable_wins=sum(r["ratio"] < 1 and r["faster"] >= 12 for r in cases.values()),
            median_ratio=median(r["ratio"] for r in cases.values()),
            remaining=sorted((key for key, r in cases.items()
                              if r["ratio"] >= 1 or r["faster"] < 12),
                             key=lambda k: cases[k]["ratio"], reverse=True),
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("fixtures", type=Path)
    parser.add_argument("folders", type=Path, nargs="+")
    suites = engine_matrix.suite_options(parser)
    suites.add_argument("--typed", action="store_true", help="fixed-trip JS type operations")
    suites.add_argument(
        "--records", action="store_true", help="use the engine_records workload definitions")
    parser.add_argument("--cases", nargs="+", help="require exactly these workloads in the ledgers")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--operations", action="store_true", help="paired ns per JS loop iteration")
    mode.add_argument("--candidate")
    mode.add_argument("--paired", nargs=2, metavar=("BEFORE", "AFTER"))
    args = parser.parse_args()
    report = summarize(args.fixtures, args.folders, args.paired, args.candidate, data=args.data,
                       serialization=args.serialization, records=args.records, cases=args.cases,
                       operations=args.operations, typed=args.typed, array_diagnostics=args.array_diagnostics)
    if args.candidate:
        report = dict(cases=report, scorecard=dict(scorecard(report)))
    print(json.dumps(report, indent=2))
