"""Report measured size sensitivity of individually verified array workloads."""
import argparse
import json
from math import log
from pathlib import Path
from statistics import median

from engine_composite import SIZES
import op_baseline
import op_trend


def summarize(report):
    expected = op_baseline.workloads("scaling")
    if report["suite"] != op_baseline.SUITES["scaling"][0] or report["cases"].keys() != expected.keys():
        raise ValueError("expected the complete scaling matrix")
    stages = sorted({name.rsplit("-", 1)[0] for name in expected})
    engines = {}
    for role, stem in report["roles"].items():
        results = {}
        for stage in stages:
            rows = [report["cases"][f"{stage}-{n}"][stem] for n in SIZES]
            elapsed = [row["ns"] for row in rows]
            slopes = [log(elapsed[j]/elapsed[i], b/a) for i, a in enumerate(SIZES)
                      for j, b in enumerate(SIZES) if j > i]
            # Map and reduce operate only on the odd half of the original input.
            counts = [n//2 if stage in ("map", "reduce") else n for n in SIZES]
            results[stage] = dict(total_ns=elapsed, processed=counts,
                                  ns_per_input=[v/n for v,n in zip(elapsed, counts, strict=True)],
                                  median_log_slope=median(slopes),
                                  adjacent_growth=[b/a for a,b in zip(elapsed,elapsed[1:])],
                                  process_rss=[row["rss"] for row in rows])
        engines[role] = results
    return dict(suite=report["suite"], input_sizes=SIZES, engines=engines)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    args = parser.parse_args()
    print(json.dumps(summarize(op_trend.verified(args.directory, "scaling")),
                     indent=2, allow_nan=False))
