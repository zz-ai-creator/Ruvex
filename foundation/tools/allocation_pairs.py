"""Measure signed integer operations and their independent allocation controls."""

import argparse
import os
from pathlib import Path

import subprocess


def sample(binary, seed, group, width, pooled):
    args = [binary, str(seed), "--" + group, "--case=" + width]
    if pooled:
        args.append("--spare-words=1024")
    run = subprocess.run(args, env=dict(os.environ, FOUNDATION_ALLOCATION_CONTROL="1"),
                         check=True, capture_output=True, text=True, timeout=30)
    rows = [tuple(map(int, line.split())) for line in run.stdout.splitlines()]
    controls = [line.split() for line in run.stderr.splitlines()]
    n, m = map(int, width.split("x"))
    count = 4 if group == "logic" else 2
    if len(rows) != count or any(len(r) != 7 or r[:4] != (n, m, i, 256)
                                 for i, r in enumerate(rows)):
        raise ValueError("unexpected result dimensions")
    if len(controls) != 3 or any(len(c) != 4 or c[:3] != ["reserve_u32", str(w), "16384"]
                                 for c, w in zip(controls, (n, m, n))):
        raise ValueError("unexpected allocation controls")
    return rows, [int(c[3]) for c in controls]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--case", default="16x1")
    parser.add_argument("--seed", type=int, default=7773185)
    parser.add_argument("--pairs", type=int, default=24)
    args = parser.parse_args()
    if args.pairs < 2:
        parser.error("at least two pairs required")
    print("group seed pooled code elapsed_ns checksum digest first_ns other_ns last_ns")
    for group in ("logic", "shifts"):
        for j in range(args.pairs):
            seed = args.seed + j
            samples = [sample(args.binary.resolve(), seed, group, args.case, pooled)
                       for pooled in (j % 2, 1 - j % 2)]
            if j % 2:
                samples.reverse()
            for a, b in zip(samples[0][0], samples[1][0], strict=True):
                if a[:4] + a[5:] != b[:4] + b[5:]:
                    raise ValueError(f"result mismatch at {group} {seed} {a[2]}")
            for pooled, (rows, controls) in enumerate(samples):
                for row in rows:
                    print(group, seed, pooled, row[2], *row[4:], *controls)


if __name__ == "__main__":
    main()
