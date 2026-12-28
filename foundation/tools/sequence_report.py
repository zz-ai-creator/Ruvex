"""Compare matched storage workloads by lifetime. Never select an owner at runtime."""
import argparse
import csv
import math
from pathlib import Path
from statistics import median
import sys

from retention_pairs import SEQUENCES, COUNTS, WIDTHS


def summarize(rows):
    samples = {}
    hashes = {}
    for row in rows:
        arm = row["arm"]
        run, n, live, rolling = (int(row[k]) for k in ("run", "words", "live", "rolling"))
        cost = float(row["ns"])
        key = run, arm, n, live, rolling
        if arm not in SEQUENCES or key in samples or run < 0 or cost <= 0 or not math.isfinite(cost):
            raise ValueError(f"Invalid sample {key}")
        digest = row["sha256"]
        if not digest or hashes.setdefault(arm, digest) != digest:
            raise ValueError(f"Changed executable {arm}")
        samples[key] = cost
    rounds = max((key[0] for key in samples), default=-1) + 1
    if not rounds or rounds % 2 or len(samples) != rounds * len(SEQUENCES) * len(WIDTHS) * len(COUNTS) * 2:
        raise ValueError("Incomplete paired matrix")
    for n in WIDTHS:
        for live in COUNTS:
            for rolling in (0, 1):
                for arm in SEQUENCES:
                    baseline = "reused_std" if arm in ("reusable", "frozen_reusable", "reused_std") else "growing"
                    try:
                        times, ratios = zip(*(
                            (samples[i, arm, n, live, rolling],
                             samples[i, arm, n, live, rolling] / samples[i, baseline, n, live, rolling])
                            for i in range(rounds)))
                    except KeyError as error:
                        raise ValueError("Unmatched input") from error
                    yield n, live, rolling, arm, median(times), baseline, median(ratios), rounds


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("input", type=Path)
    args = parser.parse_args()
    with args.input.open(encoding="utf-8-sig", newline="") as source:
        report = list(summarize(csv.DictReader(source)))
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("words", "live", "rolling", "arm", "median_ns", "control", "paired_ratio", "rounds"))
    writer.writerows(report)
