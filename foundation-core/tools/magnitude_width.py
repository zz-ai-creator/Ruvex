"""Run isolated magnitude allocation probes, keeping all process-level samples."""

import argparse
import json
from pathlib import Path
from statistics import median
import subprocess


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--rounds", type=int, default=8)
    parser.add_argument("--widths", type=int, nargs="+", default=list(range(14, 20)))
    parser.add_argument("--live", type=int, nargs="+", default=[63, 64, 65])
    args = parser.parse_args()
    if not 1 <= args.rounds <= 100:
        parser.error("expected 1 to 100 rounds")
    pairs = [(w, n) for w in args.widths for n in args.live]
    samples = {pair: [] for pair in pairs}
    if len(samples) != len(pairs):
        parser.error("duplicate dimension")
    for i in range(args.rounds):
        for w, n in pairs[::1 - 2 * (i % 2)]:
            output = subprocess.check_output(
                [str(args.binary.resolve()), str(n), str(w)], text=True, timeout=10
            )
            row = list(map(int, output.split()))
            if len(row) != 6 or row[:2] != [w, n] or min(row[2:]) <= 0:
                raise ValueError(f"invalid probe response {row}")
            samples[w, n].append(row[2:])
    for (width, live), rows in samples.items():
        print(json.dumps(dict(words=width, live=live, operations=16384,
                              layers=["reserve", "copy", "construct", "complement"],
                              median_ns=[median(v) / 16384 for v in zip(*rows)],
                              batch_ns=rows)))


if __name__ == "__main__":
    main()
