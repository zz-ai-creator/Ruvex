"""Summarize only complete rotations. Never substitute a success for a failure."""

import collections
import json
import statistics
import sys
from pathlib import Path

from run import cases


def reason(row):
    error = row["error"]
    for key in (
        "timeout",
        "Paused",
        "Failed(Limit)",
        "Failed(Work)",
        "Unsupported(HostBinding)",
    ):
        if key in error:
            return key
    return "other"


def summarize(path):
    records = list(map(json.loads, Path(path).read_text().splitlines()))
    mode = records[0]["mode"]
    hashes = {}
    results = collections.defaultdict(dict)
    names = [key for key, _, _ in cases(mode, False)]
    subset = records[0].get("subset")
    if subset is not None:
        if not subset or not set(subset).issubset(names):
            raise ValueError("invalid subset")
        names = [name for name in names if name in subset]
        print("Subset only", *names, sep="\t")
    for row in records:
        engine, name, trial = row["engine"], row["case"], row["trial"]
        if (
            row["mode"] != mode
            or row.get("subset") != subset
            or name not in names
            or hashes.setdefault(engine, row["sha256"]) != row["sha256"]
            or row["cpu"] != records[0]["cpu"]
            or row["batch"] != records[0]["batch"]
            or row.get("rounds") != records[0].get("rounds")
            or row.get("engines") != records[0].get("engines")
            or engine not in row.get("engines", [engine])
            or trial in results[name, engine]
        ):
            raise ValueError("mixed or duplicate records")
        results[name, engine][trial] = row
    n = records[0].get("rounds", 1 if mode == "probe" else 6)
    engines = records[0].get("engines", list(hashes))
    field = "first_ns" if mode == "once" else "median_ns"
    paired = len(engines) == 2 and n == 16
    extra = ["paired_ratio", "slower_pairs", "review"] if paired else []
    print("case", *engines, *extra, sep="\t")
    for name in names:
        cells = []
        for engine in engines:
            group = results[name, engine]
            if sorted(group) != list(range(n)):
                raise ValueError(f"incomplete {name} {engine}")
            errors = [reason(r) for r in group.values() if "error" in r]
            if errors:
                cells.append("/".join(sorted(set(errors))) + f" ({len(errors)}/{n})")
            else:
                cells.append(
                    "%.3f"
                    % (statistics.median(r[field] for r in group.values()) / 1000)
                )
        if paired:
            old, new = (results[name, engine] for engine in engines)
            if any("error" in row for group in (old, new) for row in group.values()):
                cells.extend(["-", "-", "incomplete"])
            else:
                ratios = [new[i][field] / old[i][field] for i in range(n)]
                median = statistics.median(ratios)
                slower = sum(r > 1 for r in ratios)
                review = "regression" if median > 1.05 and slower >= 12 else "-"
                cells.extend([f"{median:.4f}", str(slower), review])
        print(name, *cells, sep="\t")
    print(f"Microseconds per wrapped script ({field}). No official score.")


if __name__ == "__main__":
    summarize(sys.argv[1])
