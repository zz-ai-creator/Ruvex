"""Check ordered_storage against a Python insertion-order model.

Run python -B tools/ordered_check.py --bin-dir DIR [--seed U32 ...].
Repeat --seed to replace the default seed list. Each seed runs all eight
modes and all three layouts serially. Elapsed times are checked for syntax
only. The checker requires no reference executable and produces no files.
"""

import argparse
from pathlib import Path
import subprocess
import sys
from time import monotonic

from layout_check import ARMS, MASK, Failure, binary, bits, require, same, unsigned


NAME = "ordered_storage"
SEEDS = (0, 1, 4_091_952_262, 4_294_967_295)
WIDTHS = (1, 3, 4, 7, 8, 9, 17, 31, 64, 127, 257, 1024, 4093)
DIGESTS = ("hit", "miss", "scan_before", "scan_after")
INVALID = ((), (1,), (-1, 0), (0, -1), (0, 8), (0, 2, "bogus"), (0, 1, "wide", "extra"))


def order(width, state):
    indices = list(range(width))
    for j in range(width - 1, 0, -1):
        state = (state * 1_664_525 + 1_013_904_223) & 0xFFFFFFFF
        k = state * (j + 1) >> 32
        indices[j], indices[k] = indices[k], indices[j]
    return indices


def fold(word):
    return word ^ (word >> 32)


# Undefined, null, false, true, canonical zero, canonical NaN and infinities.
MIXED = (1, 2, 3, 4, 0, fold(0x7FF8000000000000), fold(bits(float("inf"))),
         fold(bits(float("-inf"))))


def key_code(i, seed, mixed):
    if mixed and i < len(MIXED):
        return MIXED[(i + seed) & 7]
    return fold(bits((seed & 0xFFFF) * 8192 + i + 0.375))


def digest(seed, terms, receivers):
    # Every receiver presents the same sequence. Compose its affine update
    # by squaring instead of rebuilding the dictionary for each receiver.
    factor, delta = 1, 0
    for term in terms:
        factor = factor * 31 & MASK
        delta = (delta * 31 + term) & MASK
    while receivers:
        if receivers & 1:
            seed = (seed * factor + delta) & MASK
        factor, delta = factor * factor & MASK, (delta * factor + delta) & MASK
        receivers >>= 1
    return seed


def expected_row(seed, mode, width):
    is_set, mixed = mode & 1, mode & 2
    count = 16_384 // width
    limit = width if mode & 4 else 131_072
    edits = (width + 1) // 2
    # Use ordinals for distinct key classes. Python otherwise equates False
    # with zero and treats distinct NaN payloads as unequal.
    model = {i: i + 0.5 for i in order(width, seed)}
    queries = order(width, seed ^ 0x361C83F5)
    hit = digest(seed, (i + 1 if is_set else fold(bits(model[i])) for i in queries), count)
    miss = digest(seed, (i + 1 for i in queries), count)

    def scan():
        for i, value in model.items():
            yield key_code(i, seed, mixed)
            if not is_set:
                yield fold(bits(value))

    # Assignment preserves position. Removing and reinserting moves a key
    # to the end, independent of whether its backing slot was reused.
    for i in order(width, seed ^ 0x7D4BE90B):
        model[i] = i + 1.25
    before = digest(seed, scan(), count)
    for i in order(width, seed ^ 0x21CA9BF3)[:edits]:
        del model[i]
        model[i] = i + 2.75
    after = digest(seed, scan(), count)
    return width, count, limit, edits, hit, miss, before, after


def check_output(raw, expected, mode, arm, command):
    require(raw.isascii(), f"{command} non-ASCII output")
    text = raw.decode("ascii").replace("\r\n", "\n")
    require(text.endswith("\n") and "\r" not in text, f"{command} incomplete output")
    lines = text[:-1].split("\n")
    same(len(lines), len(expected), f"{command} row count")
    cell_bytes = 16 if arm == "wide" else 8
    stride = 1 if mode & 1 else 2
    for row, line in zip(expected, lines):
        where = f"{command} width {row[0]}"
        fields = line.split(" ")
        same(len(fields), 18, f"{where} field count")
        data = tuple(unsigned(token, f"{where} field {i}")
                     for i, token in enumerate(fields, 1))
        same(data[:4], row[:4], f"{where} width, receivers, budget and edits")
        minimum = row[0] * row[1] * cell_bytes * stride
        require(data[13] >= minimum, f"{where} missing backing storage")
        for name, actual, wanted in zip(DIGESTS, data[14:], row[4:]):
            same(actual, wanted, f"{where} {name} digest")
    return len(lines)


def invoke(image, args, deadline, reject=False):
    command = " ".join([NAME, *map(str, args)])
    remaining = deadline - monotonic()
    require(remaining > 0, "overall deadline exceeded")
    try:
        result = subprocess.run(
            [image, *map(str, args)], stdin=subprocess.DEVNULL, capture_output=True,
            timeout=min(60, remaining),
        )
    except subprocess.TimeoutExpired as error:
        raise Failure(f"{command} exceeded its deadline") from error
    require(monotonic() < deadline, "overall deadline exceeded")
    if reject:
        require(result.returncode == 1 and not result.stdout
                and b"ordered_storage SEED MODE " in result.stderr,
                f"{command} expected usage error, got {result.returncode} {result.stderr[:400]!r}")
        return
    require(result.returncode == 0 and not result.stderr,
            f"{command} failed or emitted diagnostics ({result.returncode}) {result.stderr[:400]!r}")
    return result.stdout, command


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--bin-dir", required=True, type=Path)
    parser.add_argument("--seed", action="append", help="unsigned 32-bit integer, repeatable")
    args = parser.parse_args(argv)
    seeds = [unsigned(s, "--seed") for s in args.seed] if args.seed else SEEDS
    require(all(seed < 1 << 32 for seed in seeds), "--seed must fit in 32 bits")
    image = binary(args.bin_dir, NAME)
    deadline = monotonic() + 260
    for invalid in INVALID:
        invoke(image, invalid, deadline, reject=True)
    rows = processes = 0
    for seed in seeds:
        for mode in range(8):
            expected = [expected_row(seed, mode, width) for width in WIDTHS]
            for arm in ARMS:
                raw, command = invoke(image, (seed, mode, arm), deadline)
                rows += check_output(raw, expected, mode, arm, command)
                processes += 1
    print(f"seeds={len(seeds)} modes=8 layouts={len(ARMS)} widths={len(WIDTHS)} "
          f"validated={rows} digests={rows * len(DIGESTS)} rejected={len(INVALID)} "
          f"processes={processes + len(INVALID)}")


if __name__ == "__main__":
    try:
        main()
    except (Failure, OSError, UnicodeError) as error:
        print(f"ordered storage check failed: {error}", file=sys.stderr)
        sys.exit(1)
