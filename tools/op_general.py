"""Check transfer and regression evidence without exposing holdout cases."""
import argparse
import json
from pathlib import Path
from statistics import median

import op_trend


SUITES = ("combined", "fallback", "holdout")


def assess(reports):
    base = reports["combined"]["session"]
    results = {}
    for suite in SUITES:
        report = reports[suite]
        if any(report["session"][key] != base[key]
               for key in ("protocol", "environment", "engines")):
            raise ValueError("different builds or measurement environment")
        roles = report["roles"]
        if "before" not in roles or report["trials"] != 16:
            raise ValueError("paired baseline required")
        rows = list(report["cases"].values())
        pairs = [r["comparisons"][roles["before"]] for r in rows]
        losses = sum(p["ratio"] > 1.05 and p["slower"] >= 12 for p in pairs)
        wins = sum(p["ratio"] < 1 and p["faster"] >= 12 for p in pairs)
        results[suite] = dict(cases=len(rows), wins=wins, regressions=losses,
                              median_ratio=median(p["ratio"] for p in pairs),
                              worst_ratio=max(p["ratio"] for p in pairs),
                              ng_ratio=median(r["comparisons"][roles["quickjs-ng"]]["ratio"]
                                              for r in rows))
    clean = all(not r["regressions"] for r in results.values())
    transfer = all(results[s]["wins"] and results[s]["median_ratio"] < 1
                   for s in ("combined", "holdout"))
    return dict(no_stable_regression=clean, transfer_signal=transfer, suites=results)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for suite in SUITES:
        parser.add_argument(suite, type=Path)
    args = parser.parse_args()
    result = assess({s: op_trend.verified(getattr(args, s), s) for s in SUITES})
    print(json.dumps(result, indent=2, allow_nan=False))
    return 0 if result["no_stable_regression"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
