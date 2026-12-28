"""Pair native conversion and retained-access workloads across storage policies."""
import argparse
import csv
import hashlib
import os
from pathlib import Path
import random
import subprocess
import sys
import time


DIGITS = (0, 8, 32, 33, 128, 1024)
OPERATIONS = {"parse": DIGITS, "compare": DIGITS, "format": (1, 2, 4, 16, 64),
              "roots": (1, 8, 64, 256)}
LOOKUPS = ("read", "pages", "wrapped", "spill")


def decode(raw, retained, expected):
    groups = {**OPERATIONS}
    if retained:
        groups.update(dict.fromkeys(LOOKUPS, (16, 256, 4096, 65536)))
    pending = {(label, width) for label, sizes in groups.items() for width in sizes}
    for line in raw.splitlines():
        label, *data = line.split()
        width, reps, digest, ns = map(int, data)
        key = label, width
        if key not in pending or reps <= 0 or ns <= 0:
            raise ValueError(f"invalid or repeated case {key}")
        pending.remove(key)
        control = ("read", width) if label in LOOKUPS else key
        if expected.setdefault(control, (reps, digest)) != (reps, digest):
            raise ValueError(f"unequal work or checksum for {key}")
        if retained == (label in LOOKUPS):
            yield label, width, reps, digest, ns / reps
    if pending:
        raise ValueError(f"missing cases {pending}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--rounds", type=int, default=12)
    args = parser.parse_args()
    if args.rounds < 2 or args.rounds % 2:
        parser.error("use a positive even number of rounds")
    order = ["original", "migrated", "external"]
    suffix = ".exe" if os.name == "nt" else ""
    paths = {a: (args.directory / (a + suffix)).resolve() for a in order}

    def hashes():
        return {a: hashlib.sha256(p.read_bytes()).hexdigest() for a, p in paths.items()}

    start = hashes()
    rows = []
    deadline = time.monotonic() + 260
    for seed in (47549, 8123, 513239):
        order = list(paths)
        rng = random.Random(seed)
        expected = {}
        for j in range(args.rounds):
            if j % 2:
                order.reverse()
            else:
                rng.shuffle(order)
            for arm in [*order, "retained"]:
                retained = arm == "retained"
                exe = "external" if retained else arm
                cmd = [paths[exe], str(seed)]
                if retained:
                    cmd.append("retained")
                budget = deadline - time.monotonic()
                if budget <= 0:
                    raise TimeoutError("collection trial expired")
                output = subprocess.check_output(cmd, text=True, timeout=budget)
                for case in decode(output, retained, expected):
                    rows.append((seed, j, arm, *case, start[exe]))
    if start != hashes():
        raise RuntimeError("driver changed during measurement")
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("seed", "run", "arm", "kind", "width", "reps", "digest", "ns", "sha256"))
    writer.writerows(rows)


if __name__ == "__main__":
    main()
