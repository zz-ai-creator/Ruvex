"""Check paired copy and root-walk probes and print per-case batch ratios."""

import argparse
from collections import defaultdict
from pathlib import Path
from statistics import median
import subprocess

from layout_check import ARMS, MASK, binary, require, same, unsigned


def copies(lines):
    same(len(lines), 26 * 4 * 3 * 3 * 2, "copy rows")
    pairs = defaultdict(list)
    rows = iter(lines)
    for run in range(26):
        for n in (4, 32, 2048, 16384):
            for stride in (0, 64, 4):
                for layout in ("wide", "mixed", "packed"):
                    times = {}
                    retained = set()
                    case = (layout, n, stride)
                    for batch in (run % 2 == 0, run % 2 != 0):
                        fields = next(rows).split(",")
                        same(len(fields), 6, case)
                        same(fields[:4], [layout, str(n), str(stride), str(batch).lower()], case)
                        times[batch] = unsigned(fields[4], case)
                        size = unsigned(fields[5], case)
                        require(size >= 3 * n * (16 if layout == "wide" else 8), case)
                        retained.add(size)
                    same(len(retained), 1, case)
                    if run >= 2:
                        pairs[case].append((times[True], times[False]))
    return pairs


def root_digest(seed, threshold):
    total = 0
    for _ in range(8192):
        seed = (seed * 6364136223846793005 + 1) & MASK
        if seed >> 56 < threshold:
            kind = (seed >> 32) % 5
            total += kind + 1 if kind < 3 else 4 + (seed & 1)
    return total * 96


def roots(lines):
    same(len(lines), 1 + 34 * 2 * 6 * 2, "root rows")
    same(lines[0], "seed,layout,escape_inputs,reference_threshold_256,checksum,ns", "header")
    rows = iter(lines[1:])
    pairs = defaultdict(list)
    for seed in range(34):
        for escape in ("false", "true"):
            for threshold in (0, 16, 64, 128, 240, 256):
                expected = root_digest(seed, threshold)
                times = {}
                for layout in ARMS[:2][::1 if seed % 2 == 0 else -1]:
                    fields = next(rows).split(",")
                    same(len(fields), 6, "root columns")
                    same(fields[:5], [str(seed), layout, escape, str(threshold), str(expected)], "root")
                    times[layout] = unsigned(fields[5], "root time")
                if seed >= 2:
                    pairs[escape, threshold].append((times["packed"], times["wide"]))
    return pairs


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin-dir", type=Path, required=True)
    args = parser.parse_args()
    print("probe,case,median_ratio,wins,pairs")
    for name, validate in (("column_copy", copies), ("root_density", roots)):
        data = subprocess.check_output([binary(args.bin_dir, name)], text=True, timeout=90)
        for case, samples in validate(data.splitlines()).items():
            require(all(min(pair) > 0 for pair in samples), "timer resolution insufficient")
            ratios = [a / b for a, b in samples]
            print(name, "/".join(map(str, case)), median(ratios),
                  sum(x < 1 for x in ratios), len(samples), sep=",")


if __name__ == "__main__":
    main()
