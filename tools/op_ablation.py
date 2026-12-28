"""Verify the isolated cost of a guard across linked, paired builds."""
import argparse
import json
from pathlib import Path

import op_general
import op_trend


def evaluate(parent, guard, total):
    summaries = [op_general.assess(r) for r in (parent, guard, total)]
    a, b, c = [r["combined"]["session"] for r in (parent, guard, total)]
    for s in (b, c):
        if (s["protocol"] != a["protocol"] or s["environment"] != a["environment"]
                or s["engines"][1:4] != a["engines"][1:4]):
            raise ValueError("changed environment or reference engines")
    def pair(session):
        engines = session["engines"]
        return engines[0]["binary"], engines[4]["binary"]
    general, previous = pair(a)
    specialized, control = pair(b)
    if (control != general or pair(c) != (specialized, previous)
            or len({previous, general, specialized}) != 3):
        raise ValueError("expected three distinct linked builds")
    clean = all(r["no_stable_regression"] for r in summaries)
    return dict(general_vs_parent=summaries[0], specialized_vs_general=summaries[1],
                specialized_vs_parent=summaries[2],
                performance_evidence=clean and summaries[1]["transfer_signal"]
                and summaries[2]["transfer_signal"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for stage in ("general", "specialized", "total"):
        parser.add_argument(stage, type=Path)
    args = parser.parse_args()
    result = evaluate(*({s: op_trend.verified(root / s, s) for s in op_general.SUITES}
                        for root in (args.general, args.specialized, args.total)))
    print(json.dumps(result, indent=2, allow_nan=False))
    return 0 if result["performance_evidence"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
