"""Paired independent-result measurements for native integer operations."""

import argparse
import csv
import random
import subprocess
import sys
import time
from typing import NamedTuple


OPS = "add sub mul div rem neg and or xor not shl shr".split()
WIDTHS = (1, 2, 3, 4, 5, 7, 8, 9, 12, 15, 16, 17, 31, 32, 64, 128)


def signed_hex(n):
    width = 8 * max(1, (abs(n).bit_length() + 31) // 32)
    return ("-" if n < 0 else "") + f"{abs(n):0{width}x}"


def expected(op, x, y):
    if op in ("div", "rem"):
        q = abs(x) // abs(y)
        if (x < 0) != (y < 0):
            q = -q
        return q if op == "div" else x - q * y
    if op in ("shr", "shl"):
        return x << abs(y) if (op == "shl") != (y < 0) else x >> abs(y)
    return {
        "add": lambda: x + y, "sub": lambda: x - y, "mul": lambda: x * y,
        "neg": lambda: -x, "not": lambda: ~x, "and": lambda: x & y,
        "or": lambda: x | y, "xor": lambda: x ^ y,
    }[op]()


class Case(NamedTuple):
    name: str
    op: str
    x: int
    y: int
    reps: int

    def line(self, live):
        if self.reps <= 0 or self.reps % live:
            raise ValueError("live count must divide repetitions")
        return f"{self.op} {signed_hex(self.x)} {signed_hex(self.y)} {self.reps} {live}\n"


def cases(seed):
    rng = random.Random(seed)

    def magnitude(words):
        return (1 << (32 * words - 2)) | rng.getrandbits(32 * words - 2)

    for i, width in enumerate(WIDTHS):
        for pattern in ("equal", "mixed"):
            other = width if pattern == "equal" else max(1, width // 2)
            a, b = magnitude(width), magnitude(other)
            # Cover useful quotients as well as small ones.
            if a < b:
                a, b = b, a
            if pattern == "mixed":
                a = -a
            if i % 2:
                b = -b
            for op in OPS:
                y = b
                if op in ("shl", "shr"):
                    y = 13 if pattern == "equal" else 32
                elif op in ("not", "neg"):
                    y = 0
                reps = 4096
                if op in ("mul", "div", "rem"):
                    reps = max(64, min(reps, (65536 // (width * other)) // 64 * 64))
                yield Case(f"{op}-{width}-{pattern}", op, a, y, reps)


def decode(items, stdout):
    for case, line in zip(items, stdout.splitlines(), strict=True):
        text, ns, retained = line.split()
        if int(text, 16) != expected(case.op, case.x, case.y):
            raise ValueError(f"incorrect result for {case.name}")
        yield case.name, int(ns) / case.reps, int(retained)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("before", "current", "ng"):
        parser.add_argument(name)
    parser.add_argument("--seed", type=int, default=74461)
    parser.add_argument("--rounds", type=int, default=16)
    parser.add_argument("--scale", type=int, default=1, help="operation count multiplier")
    parser.add_argument("--live", type=int, default=1, choices=[1, 8, 64])
    modes = ("owned", "pool", "blocks", "batch")
    parser.add_argument("--mode", choices=modes, default="blocks")
    parser.add_argument("--before-mode", choices=modes, default="owned",
                        help="select the baseline result lifetime independently")
    args = parser.parse_args()
    if args.rounds < 2 or args.rounds % 2:
        parser.error("use a positive even number of rounds")
    rng = random.Random(args.seed)
    if not 1 <= args.scale <= 0xffffffff // 4096:
        parser.error("operation counts must be positive and fit in 32 bits")
    rows = [case._replace(reps=case.reps * args.scale) for case in cases(args.seed)]
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(["round", "engine", "case", "ns", "idle_bytes"])
    start = time.monotonic()
    order = ["before", "current", "ng"]
    lifetimes = {"before": args.before_mode, "current": args.mode, "ng": "owned"}
    for i in range(args.rounds):
        if i % 2:
            rows.reverse()
            order.reverse()
        else:
            rng.shuffle(rows)
            rng.shuffle(order)
        stdin = "".join(case.line(args.live) for case in rows)
        for engine in order:
            if time.monotonic() - start > 240:
                raise TimeoutError("reduce the number of rounds")
            mode = lifetimes[engine]
            result = subprocess.run(
                [getattr(args, engine), mode], input=stdin, capture_output=True,
                check=True, text=True, timeout=30,
            )
            for item in decode(rows, result.stdout):
                writer.writerow([i, engine, *item])


if __name__ == "__main__":
    main()
