"""Separate task creation from execution in fresh processes on the realm suite."""

import argparse
import hashlib
import json
from pathlib import Path
from statistics import median
import subprocess
from time import monotonic

from realm_workloads import CASES


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def run(binary, output, rounds):
    root = Path(__file__).resolve().parents[1]
    if output.resolve().is_relative_to(root):
        raise ValueError("write raw observations outside the repository")
    if output.exists():
        raise FileExistsError(output)
    deadline = monotonic() + 240
    names = list(CASES)
    raw = {k: [] for k in names}
    counters = {}
    before = digest(binary)
    for i in range(rounds):
        shift = i % len(names)
        order = names[shift:] + names[:shift]
        if i // len(names) % 2:
            order.reverse()
        for name in order:
            src, expected = CASES[name]
            left = deadline - monotonic()
            if left <= 0:
                raise TimeoutError("diagnostic batch expired")
            result = subprocess.run([binary], text=True, input=f"{expected}\t{src}\n",
                                    timeout=min(4, left), check=True, capture_output=True)
            row = list(map(int, result.stdout.split()))
            if len(row) != 7 or min(row) < 0 or not row[4] or result.stderr:
                raise ValueError(f"invalid observation for {name}")
            if row[4:] != counters.setdefault(name, row[4:]):
                raise ValueError(f"counter drift for {name}")
            raw[name].append(row[:4])
    if digest(binary) != before:
        raise ValueError("probe changed during measurement")
    medians = {k: list(map(median, zip(*v, strict=True))) for k, v in raw.items()}
    report = dict(binary=before, driver=digest(Path(__file__)),
                  corpus=hashlib.sha256(json.dumps(CASES).encode()).hexdigest(),
                  rounds=rounds, counters=counters, times=raw, median_ns=medians)
    with output.open("x", encoding="utf8") as stream:
        json.dump(report, stream, indent=2)
    return medians


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--rounds", type=int, choices=(16, 32, 64), default=32)
    args = parser.parse_args()
    print(json.dumps(run(args.binary.resolve(), args.output, args.rounds)))
