"""Check live shift lifetimes independently of cross-engine benchmark totals."""

import argparse
import subprocess
from pathlib import Path


def word_oracle(seed, width, count, op):
    """Generate 64 independent signed results in low-word-first order."""
    mask = (1 << 32) - 1
    state = seed
    length = width + count + 1
    output = []
    for i in range(64):
        magnitude = 0
        # The driver also generates a second input, unused for shifts.
        for j in range(width + count):
            state = (1664525 * state + 1013904223) & mask
            if j < width:
                limb = state if j + 1 < width else (state & 0x1fffffff) | 0x20000000
                magnitude |= limb << (32 * j)
        value = -magnitude if i & 1 else magnitude
        result = value >> count if op else value << count
        raw = result.to_bytes(4 * length, "big", signed=True).hex()
        output.extend(raw[j - 8:j] for j in range(len(raw), 0, -8))
    return "".join(output)


def verify_grid(binary, seed, dimensions):
    expected = [word_oracle(seed, *case) for case in dimensions]
    for mode in ([], ["--slot"], ["--destination"], ["--spare-words=0"], ["--spare-words=1024"]):
        rows = subprocess.check_output(
            [str(binary.resolve()), str(seed), "--shift-grid", "--words", *mode],
            text=True, timeout=30,
        ).splitlines()
        if len(rows) != len(expected):
            raise ValueError(f"unexpected grid size for {mode}: {len(rows)}")
        for case, row, reference in zip(dimensions, rows, expected):
            if row != reference:
                offset = next((i for i, (a, b) in enumerate(zip(row, reference)) if a != b),
                              min(len(row), len(reference)))
                sample, limb = divmod(offset // 8, case[0] + case[1] + 1)
                raise ValueError(f"shift mismatch {mode} {case} sample {sample} limb {limb}")
    print(f"{len(expected) * 64 * 5} signed shift results matched Python integer arithmetic")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--seed", type=int, default=58133771)
    parser.add_argument("--shift-grid", action="store_true", help="Check the independent word-boundary matrix")
    args = parser.parse_args()
    group = "--shift-grid" if args.shift_grid else "--shifts"
    widths = (1, 2, 3, 4, 5, 6, 7, 8, 9, 15, 16, 17, 31, 65)
    counts = (31, 32, 33, 63, 64, 65, 96, 128)
    expected_grid = [(n, m, op) for n in widths for m in counts for op in (0, 1)]

    def run(*flags):
        output = subprocess.check_output(
            [str(args.binary.resolve()), str(args.seed), group, *flags],
            text=True, timeout=20,
        )
        rows = [line.split() for line in output.splitlines()]
        if len(rows) != (len(expected_grid) if args.shift_grid else 24) or any(len(row) < 7 for row in rows):
            raise ValueError(f"invalid shift output for {flags}")
        if args.shift_grid and [tuple(map(int, row[-7:-4])) for row in rows] != expected_grid:
            raise ValueError(f"unexpected shift dimensions for {flags}")
        return [(row[:-7], row[-7:-3], row[-2], row[-1]) for row in rows]

    if args.shift_grid:
        verify_grid(args.binary, args.seed, expected_grid)
    single = run()
    checked = 0
    for live, retain, duration in [(8, 0, 1), (16, 4, 3), (64, 64, 256)]:
        flags = [f"--live={live}", f"--retain={retain}", f"--duration={duration}", "--scatter"]
        expected = run(*flags)
        for prefix, dims, _, digest in expected:
            batches = int(dims[-1]) * 64 // live
            metadata = ([str(duration), str((batches + duration - 1) // duration)]
                        if duration > 1 else [])
            metadata += ["scatter"] + ([str(retain)] if retain else []) + [str(live)]
            if prefix != metadata:
                raise ValueError(f"invalid lifetime metadata {prefix}")
        for row, baseline in zip(expected, single):
            if row[1] != baseline[1] or row[3] != baseline[3]:
                raise ValueError(f"single-result digest mismatch for {row[1]}")
        for mode in ["--destination", "--spare-words=0", "--spare-words=1024",
                     "--spare-words=1056", "--spare-words=2112"]:
            if run(*flags, mode) != expected:
                raise ValueError(f"live result mismatch for {flags} {mode}")
            checked += len(expected)
    print(f"{checked} Rust live shift rows matched their storage controls")


if __name__ == "__main__":
    main()
