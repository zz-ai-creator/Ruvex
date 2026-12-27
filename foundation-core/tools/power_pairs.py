"""Compare native power kernels in paired, reversed order. Write raw batch means to stdout."""

import argparse
import csv
import math
import random
import struct
import subprocess
import sys
import time


def fp(x):
    return struct.pack(">d", x).hex()


def big(x, n, count, label=None):
    width = 8 * max(1, (abs(x).bit_length() + 31) // 32)
    value = ("-" if x < 0 else "") + f"{abs(x):0{width}x}"
    return label or f"{x}^{n}", "B", value, str(n), count


def num(x, y):
    return f"{x}^{y}", "N", fp(x), fp(y), 48_000


CASES = [
    big(0, 0, 45000),
    big(0, 7, 40000),
    big(-1, 99999, 30000),
    big(-37, 1, 35000),
    big(3, 5, 40000),
    big(7, 12, 35000),
    big(-19, 13, 30000),
    big(13, 32, 12000),
    big(2, 256, 25000),
    big(-2, 2047, 4000),
    big(4, 1400, 2200),
    big(13, 64, 5200),
    big(13, 128, 3500),
    big(13, 255, 1300),
    big(13, 256, 2300),
    big(13, 257, 1500),
    big(-13, 255, 1300),
    big(-13, 256, 2000),
    big(3, 1024, 800),
    big(3, 4096, 70),
    big(37, 43, 4000),
    big(97, 127, 1700),
    big(2 ** 32 - 1, 17, 2900),
    big(-(2 ** 64 - 59), 31, 500, '-u64prime^31'),
    big(2 ** 96 - 1, 2, 8000, 'mask96^2'),
    big(2 ** 128 + 19, 3, 5200, 'wide129^3'),
    big(2 ** 255 - 19, 8, 690, 'wide255^8'),
    big(2 ** 512 - 1, 2, 2200, 'mask512^2'),
    big(2 ** 1024 - 109, 2, 850, 'wide1024^2'),
    big(2 ** 1024 + 7, 5, 180, 'wide1025^5'),
    big(2 ** 2048 - 1, 2, 240, 'mask2048^2'),
    big(2 ** 8192 - 1, 2, 18, 'mask8192^2'),
    *[num(x, y) for x, y in (
        (0, 0),
        (-0.0, 3),
        (-0.0, -3),
        (1, math.inf),
        (-1, math.inf),
        (math.nan, 0),
        (math.inf, -2),
        (2, 10),
        (13, 256),
        (-13, 255),
        (3, -5),
        (1.25, 2),
        (5.5, 3),
        (1.0001, 10000),
        (2, 1024),
        (2, -1074),
        (2, -1075),
        (7, 0.5),
        (-2, 0.5),
        (3.75, -0.125),
        (10, math.pi),
        (0.5, -12.25),
        (math.nextafter(1.0, 0.0), 1e18),
        (math.nextafter(1.0, 0.0), -1e18),
        (math.nextafter(1.0, 2.0), 1e18),
        (math.nextafter(1.0, 2.0), -1e18),
    )],
]

def run(executable, mode, batch):
    lines = "".join(f"{kind} {x} {y} {n}\n" for _, kind, x, y, n in batch)
    proc = subprocess.run(
        [executable, mode], input=lines, text=True, capture_output=True, check=True, timeout=30
    )
    rows = []
    for (label, kind, x, y, n), line in zip(batch, proc.stdout.splitlines(), strict=True):
        value, elapsed, retained = line.split()
        if kind == "B":
            if int(value, 16) != int(x, 16) ** int(y):
                raise ValueError(f"incorrect BigInt result for {label}")
            value = "exact"
        elif math.isnan(struct.unpack(">d", bytes.fromhex(value))[0]):
            value = "nan"
        rows.append((kind, label, int(elapsed) / n, int(retained), value))
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for exe in ["before", "current", "ng"]:
        parser.add_argument(exe)
    parser.add_argument("--rounds", type=int, default=24)
    parser.add_argument("--mode", choices=["blocks", "owned", "pool", "destination", "direct"], default="owned")
    opts = parser.parse_args()
    if opts.rounds < 2 or opts.rounds % 2:
        parser.error("use an even number of rounds")
    rng = random.Random(8445)
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(["round", "engine", "kind", "case", "ns", "retained", "result"])
    start = time.monotonic()
    engines = ["before", "current", "ng"]
    batch = [c for c in CASES if opts.mode in ("blocks", "owned") or c[1] == "B"]
    for i in range(opts.rounds):
        if i % 2:
            engines.reverse()
            batch.reverse()
        else:
            rng.shuffle(engines)
            rng.shuffle(batch)
        for name in engines:
            if time.monotonic() - start > 240:
                raise TimeoutError("reduce the round count")
            # Only the candidate uses the host block cache. Keep both
            # references on their ordinary independent-result paths.
            mode = "owned" if opts.mode == "blocks" and name != "current" else opts.mode
            for row in run(getattr(opts, name), mode, batch):
                writer.writerow([i, name, *row])


if __name__ == "__main__":
    main()
