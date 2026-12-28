"""Run each native group in a fresh process and check matched results."""
import argparse
import csv
import hashlib
import os
from pathlib import Path
import random
import subprocess
import sys
import time

GROUPS = {
    "map": ("map",),
    "sparse": ("sparse",),
    "overlap": ("overlap",),
    "flat": ("flat",),
    "scan": ("scan", "bitmap"),
    "walk": ("walk", "walk_cache"),
    "hot": ("hot", "hot_cache"),
    "vec": ("vec", "pages"),
}


def decode(group, text):
    pending = {(label, n) for label in GROUPS[group] for n in (16, 256, 4096)}
    for line in text.splitlines():
        label, *rest = line.split()
        n, checksum, capacity, reps, ns = map(int, rest)
        key = label, n
        if key not in pending or reps != 262144 // n or capacity < 0 or ns <= 0:
            raise ValueError(f"invalid observation {line}")
        pending.remove(key)
        if group == "scan":
            expected = sum(range(0, n, 7))
        elif group in ("map", "flat", "sparse"):
            expected = n
        elif group == "overlap":
            expected = 23 * n
        elif group == "hot":
            expected = n * 7 // 2
        else:
            expected = n * (n - 1) // 2
        if checksum != expected:
            raise ValueError(f"wrong checksum for {key}")
        yield label, n, checksum, capacity, ns / (reps * n)
    if pending:
        raise ValueError(f"missing observations {pending}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--rounds", type=int, default=10)
    args = parser.parse_args()
    if args.rounds < 2 or args.rounds % 2:
        parser.error("use an even number of rounds")
    suffix = ".exe" if os.name == "nt" else ""
    order = list("abc")
    binaries = {a: (args.directory / f"consumer_{a}{suffix}").resolve() for a in order}

    def hashes():
        return {a: hashlib.sha256(p.read_bytes()).hexdigest() for a, p in binaries.items()}

    initial = hashes()
    rng = random.Random(73421)
    end = time.monotonic() + 260
    rows = []
    for i in range(args.rounds):
        if i % 2:
            order.reverse()
        else:
            rng.shuffle(order)
        for group in GROUPS:
            for a in order:
                timeout = end - time.monotonic()
                if timeout <= 0:
                    raise TimeoutError("consumer trial expired")
                result = subprocess.check_output([binaries[a], group], text=True, timeout=timeout)
                rows.extend((i, a, *row, initial[a]) for row in decode(group, result))
    if initial != hashes():
        raise ValueError("executable changed during measurement")
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("round", "arm", "group", "width", "checksum", "bytes", "ns_per_item", "sha256"))
    writer.writerows(rows)


if __name__ == "__main__":
    main()
