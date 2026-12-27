"""Verify signed logic under operand reversal and unequal word widths."""

import argparse
from pathlib import Path
import subprocess

SIZES = (
    (1, 1), (2, 2), (4, 4), (8, 8), (16, 16), (32, 32), (64, 64), (128, 128),
    (16, 1), (64, 3), (128, 16), (3, 64), (3, 2), (7, 3), (13, 6), (15, 14),
    (17, 2), (23, 7), (31, 16), (47, 5), (63, 31), (96, 17), (127, 65), (128, 127),
)


def oracle(seed, n, m, swap):
    state = seed

    def operand(width, negative):
        nonlocal state
        value = 0
        for i in range(width):
            state = (1664525 * state + 1013904223) & 0xffffffff
            word = (state & 0x1fffffff) | 0x20000000 if i == width - 1 else state
            value |= word << (32 * i)
        return -value if negative else value

    rows = [[] for _ in range(4)]
    for index in range(64):
        x, y = operand(n, index & 1), operand(m, index & 2)
        if swap:
            x, y = y, x
        for row, result in zip(rows, (x & y, x | y, x ^ y, ~x), strict=True):
            raw = result.to_bytes(4 * (n + m + 1), "big", signed=True).hex()
            row.extend(raw[i - 8:i] for i in range(len(raw), 0, -8))
    return ["".join(row) for row in rows]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--seed", type=int, default=781813)
    args = parser.parse_args()
    checked = 0
    for swap in (False, True):
        cmd = [args.binary.resolve(), str(args.seed), "--logic-grid", "--words"]
        if swap:
            cmd.append("--swap")
        expected = [row for n, m in SIZES for row in oracle(args.seed, n, m, swap)]
        for mode in ([], ["--slot"], ["--destination"], ["--spare-words=0"],
                     ["--spare-words=1024"]):
            rows = subprocess.check_output(cmd + mode, text=True, timeout=30).splitlines()
            for i, (row, wanted) in enumerate(zip(rows, expected, strict=True)):
                if row != wanted:
                    raise ValueError(f"mismatch at {SIZES[i // 4]} op={i % 4} {swap=} {mode=}")
                checked += 64
    print(f"{checked} signed logic results matched Python integer arithmetic")


if __name__ == "__main__":
    main()
