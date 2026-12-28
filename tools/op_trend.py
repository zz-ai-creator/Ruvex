"""Descriptive trends between two independently verified operation sessions."""
import argparse
import json
from pathlib import Path
from statistics import median

import engine_report
import op_baseline


def verified(root, suite):
    folders = sorted(root.glob("trials-*"))
    if not folders:
        raise ValueError("missing operation trials")
    stems = list(engine_report.read_hosts(folders[0] / "hosts.json"))
    report = op_baseline.verify(folders, stems, suite=suite)
    if not report.get("session") or any(not r["build"] for r in report["session"]["engines"]):
        raise ValueError("build receipts required for trend")
    return report


def trend(previous, current):
    if any(r.get("suite") in {v[0] for k, v in op_baseline.SUITES.items()
                              if op_baseline.reserved(k)} for r in (previous, current)):
        raise ValueError("holdout results are aggregate only")
    a, b = previous["session"], current["session"]
    if (any(a[k] != b[k] for k in ("protocol", "environment", "suite"))
            or a["engines"][1:] != b["engines"][1:]
            or a["run"] == b["run"] or previous["cases"].keys() != current["cases"].keys()):
        raise ValueError("incompatible trend sessions")
    changes = {}
    for role, stem in current["roles"].items():
        if role == "ruvex":
            continue
        old = previous["scorecard"][previous["roles"][role]]
        new = current["scorecard"][stem]
        changes[role] = dict(wins=[old["stable_wins"], new["stable_wins"]],
                             median_ratio=[old["median_ratio"], new["median_ratio"]],
                             gained=sorted(set(old["remaining"]) - set(new["remaining"])),
                             lost=sorted(set(new["remaining"]) - set(old["remaining"])))
    rows = {}
    for name in current["cases"]:
        lhs, rhs = [report["cases"][name][report["roles"]["ruvex"]] for report in (previous, current)]
        rows[name] = dict(ns=[lhs["ns"], rhs["ns"]], ratio=rhs["ns"]/lhs["ns"],
                          rss=[lhs["rss"], rhs["rss"]])
    ratios = [r["ratio"] for name, r in rows.items() if not name.startswith("control-")]
    return dict(suite=b["suite"], comparison="unpaired-session-medians", median_ratio=median(ratios),
                changes=changes, paired_regressions=current["regressions"], cases=rows)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("previous", type=Path)
    parser.add_argument("current", type=Path)
    parser.add_argument("--suite", choices=op_baseline.SUITES, default="frozen")
    args = parser.parse_args()
    result = trend(verified(args.previous, args.suite), verified(args.current, args.suite))
    print(json.dumps(result, indent=2, allow_nan=False))
