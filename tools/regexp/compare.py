"""Alternate two release benchmark binaries and retain raw CSV on stdout."""
import argparse
import csv
from collections import defaultdict
from io import StringIO
from statistics import median
import subprocess
import sys


def measure(before, after, pairs=16, *, holdout=False):
    writer = None
    series = defaultdict(list)
    keys = None
    for pair in range(pairs):
        order = [("before", before), ("after", after)]
        if before is None:
            order = order[1:]
        for version, binary in order[::1 if pair % 2 == 0 else -1]:
            cmd = [binary, "--holdout"] if holdout else [binary]
            raw = subprocess.check_output(cmd, timeout=10, text=True)
            rows = csv.DictReader(StringIO(raw))
            if writer is None:
                writer = csv.DictWriter(sys.stdout, ["pair", "version", *rows.fieldnames],
                                        lineterminator="\n")
                writer.writeheader()
            groups = defaultdict(list)
            rounds = defaultdict(set)
            for row in rows:
                rounds[row["case"], row["engine"]].add(int(row["round"]))
                writer.writerow(dict(row, pair=pair, version=version))
                groups[row["case"], row["engine"]].append(int(row["batch_ns"]) / int(row["count"]))
            if any(v != set(range(1, 19)) for v in rounds.values()):
                raise ValueError("Missing round or repeated round")
            if holdout:
                names = {case for case, _ in groups}
                engines = {"ruvex", "regress", "regex", "utf16-to-utf8"}
                if len(names) != 16 or set(groups) != {(c, e) for c in names for e in engines}:
                    raise ValueError("Incomplete holdout")
            if keys is None:
                keys = set(groups)
            if not groups or keys != set(groups) or any(len(v) != 18 for v in groups.values()):
                raise ValueError("Missing or inconsistent measurements")
            for (case, engine), values in groups.items():
                series[case, engine, version].append(median(values))
    print("case before after regress regex transcode wins", file=sys.stderr)
    for case in sorted({key[0] for key in series}):
        old, new = (series[case, "ruvex", version] for version in ("before", "after"))
        values = [old, new, *(series.get((case, engine, "after"))
                             for engine in ("regress", "regex", "utf16-to-utf8"))]
        print(case, *(round(median(v)) if v else "-" for v in values),
              sum(a < b for a, b in zip(new, old, strict=True)) if old else "-", file=sys.stderr)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--holdout", action="store_true")
    parser.add_argument("before", nargs="?")
    parser.add_argument("after")
    args = parser.parse_args()
    measure(args.before, args.after, holdout=args.holdout)
