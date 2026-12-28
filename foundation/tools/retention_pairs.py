"""Run matched native storage probes. Emit all validated rows as CSV."""
import argparse
import csv
import hashlib
import os
from pathlib import Path
import random
import subprocess
import sys
import time

COPY = ("previous", "direct", "standard", "pages", "retained", "buffers", "reference")
PUSH = ("previous_builder", "growing", "builder", "handoff")
MIXED = (5, 17, 8, 13, 32, 63, 96, 128)
COUNTS = (1, 8, 64, 128)
WIDTHS = (8, 16, 32, 64, 96, 128, 0)
OPS = 65536
SEQUENCES = ("frozen_inline", "inline_vec", "frozen_wrapped", "wrapped",
             "frozen_reusable", "reusable", "growing", "reused_std",
             "small_stream", "thin_stream", "ng_stream")


def decode(text):
    pending = {(n, live, flag) for n in WIDTHS for live in COUNTS for flag in (0, 1)}
    for line in text.splitlines():
        n, live, rolling, total, ns = map(int, line.split())
        key = n, live, rolling
        if key not in pending or ns <= 0:
            raise ValueError(f"invalid or repeated case {line}")
        pending.remove(key)
        expected = sum(n or MIXED[i % len(MIXED)] for i in range(live))
        if total != expected * (OPS // live):
            raise ValueError(f"incorrect checksum for {key}")
        yield n, live, rolling, ns / OPS
    if pending:
        raise ValueError(f"missing cases {pending}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--push", action="store_true")
    mode.add_argument("--consumers", action="store_true")
    mode.add_argument("--collections", action="store_true")
    mode.add_argument("--sequences", action="store_true")
    mode.add_argument("--writers", action="store_true")
    mode.add_argument("--refill", action="store_true")
    mode.add_argument("--owners", action="store_true")
    parser.add_argument("--rounds", type=int, default=12)
    args = parser.parse_args()
    if args.rounds < 2 or args.rounds % 2:
        parser.error("use an even number of rounds")
    order = list(PUSH if args.push else COPY)
    if args.consumers:
        order = ["previous", "direct", "owned", "standard", "small", "thin", "reference"]
    if args.collections:
        order = ["frozen_inline", "inline_vec", "wrapped", "reusable", "growing",
                 "reused_std", "padded", "transferred", "small_stream", "thin_stream", "ng_stream"]
    if args.sequences:
        order = list(SEQUENCES)
    if args.writers:
        order = [*SEQUENCES, "fallible", "checked", "checked_batch", "written",
                 "shared_batch", "shared_std"]
    if args.refill:
        order = ["reusable", "reused_std", "refill", "refill_std"]
    if args.owners:
        order = ["fixed_vec", "inline_vec", "paged_vec", "handoff", "growing"]
    rng = random.Random(14397)
    suffix = ".exe" if os.name == "nt" else ""
    programs = {a: (args.directory / (a + suffix)).resolve() for a in order}

    def hashes():
        return {a: hashlib.sha256(p.read_bytes()).hexdigest() for a, p in programs.items()}

    start = hashes()
    deadline = time.monotonic() + 260
    rows = []
    for i in range(0, args.rounds, 2):
        rng.shuffle(order)
        for j in (i, i + 1):
            for arm in order:
                limit = deadline - time.monotonic()
                if limit <= 0:
                    raise TimeoutError("storage trial expired")
                output = subprocess.check_output([programs[arm]], text=True, timeout=limit)
                rows.extend((j, arm, *row, start[arm]) for row in decode(output))
            order.reverse()
    if start != hashes():
        raise RuntimeError("an executable changed during measurement")
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("run", "arm", "words", "live", "rolling", "ns", "sha256"))
    writer.writerows(rows)


if __name__ == "__main__":
    main()
