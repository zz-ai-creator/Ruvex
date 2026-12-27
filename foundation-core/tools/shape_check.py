"""Validate shape_cost and optionally history with ordered dictionaries and independent row checksums.

Run python -B -O tools/shape_check.py --bin-dir DIR [--seed U32] [--large] [--history].
The compact matrix covers both index boundaries, short chains and repeated
layouts. The large matrix adds 4096 and 8192 keys at the maximum edit count.
Every layout runs both orders of the prefix control. Processes run serially.
Elapsed fields are checked for syntax only. No files are generated.
"""

import argparse
from array import array
from pathlib import Path
import subprocess
import sys
from time import monotonic

from layout_check import ARMS, MASK, Failure, Runner, binary, bits, require, same, unsigned


NAME = "shape_cost"
FLAG = "--prefix-control"
HEADER = ("seed,width,layout,band,phase,ops,ns,checksum,bytes_before,bytes_after,"
          "shapes_before,shapes_after,keys_before,keys_after,roots_before,roots_after,"
          "properties_before,properties_after")
QUERIES = 131_072
EMPTY = (0, 0, 0, 0)


def fold(words):
    total = 0
    for word in words:
        total = (31 * total + word) & MASK
    return total


def term(key, value):
    raw = bits(value)
    return key + ((raw >> 24 | raw << 40) & MASK)


def chain(seed, width, edits):
    values = {key: key + 0.5 for key in range(width)}
    removed = []
    for i in range(QUERIES):
        seed = (1664525 * seed + 1013904223) & 0xFFFFFFFF
        key = seed * width >> 32
        values[key] = i
        if i < edits:
            removed.append(key)
    assigned = fold(term(k, v) for k, v in values.items())
    # Each complete permutation uniquely determines its penultimate layout.
    # A new permutation adds one deletion fork and an append to that fork.
    # All key ordinals fit in 16 bits. Keep exact orders without retaining
    # a pointer per key for each permutation in the large matrix.
    orders = {array("H", values).tobytes()}
    for i, key in enumerate(removed):
        del values[key]
        values[key] = i + 0.5
        orders.add(array("H", values).tobytes())
    changed = fold(term(k, v) for k, v in values.items())
    pairs = len(orders) - 1
    logical = width * (width + 1) // 2
    start = (width + 1, logical, width, 2 * width)
    end = (width + 1 + 2 * pairs, logical + pairs * (2 * width - 1),
           width * (pairs + 1), 2 * width)
    return [("chain", "assign", QUERIES, assigned, start, start),
            ("chain", "discover", edits, changed, start, end),
            ("chain", "replay", edits, changed, end, end)]


def expected_rows(seed, n, edits, boundary):
    normal = chain(seed, n, edits)
    control = []
    count = min(edits, 64, (n - 1) // 3)
    right = n - count - 1
    logical = n * (n + 1) // 2
    words = [term(i, i + 0.5) for i in range(n)]
    for band, start in (("front", 0), ("middle", right // 2), ("back", right)):
        dropped, appended = [], []
        for i in range(start, start + count):
            part = fold(words[:i] + words[i + 1:])
            dropped.append(part)
            appended.append(31 * part + words[i])
        deleted, extended = fold(dropped), fold(appended)
        for phase in ("copy_reserved", "copy_allocate"):
            normal.append((band, phase, count, deleted, EMPTY, EMPTY))
        # Count interned shapes, logical entries, physical keys and live
        # properties separately. A fresh append adds only one physical key.
        before = (n + 1, logical, n, 2 * count * n)
        for phase, fresh, growth, delta in [
                ("fork_delete", n - 1, n - 1, -1), ("cached_delete", 0, 0, -1),
                ("extend", n, 1, 1), ("cached_extend", 0, 0, 1),
                ("known_layout", 0, 0, -1), ("cached_tail_delete", 0, 0, -1)]:
            after = (before[0] + (count if fresh else 0), before[1] + count * fresh,
                     before[2] + count * growth, before[3] + count * delta)
            checksum = extended if delta == 1 else deleted
            normal.append((band, phase, count, checksum, before, after))
            before = after

        # The two siblings add lengths n-1 and n. The common helper adds
        # n, n+1, n+2. Both sibling extensions contribute another n+1.
        extra = sum((n - 1, n, n, n + 1, n + 2, n + 1, n + 1))
        roots = n + (n + 1) + (n + 2) + (n + 1)
        before = (n + 8, logical + extra, roots, count * n + 4 * (n + 1))
        added = count * (n - 1)
        after = (before[0] + count, before[1] + added, roots + added, before[3] - count)
        for phase in ("tip_fork_delete", "prefix_fork_delete"):
            control.append((f"{band}_{boundary}", phase, count, deleted, before, after))
    return normal, control


HISTORY = "history"
HISTORY_HEADER = ("seed,width,layout,depth,query,access,ops,hits,ns,checksum,bytes,"
                  "shapes,shape_keys,properties")


def history_work(seed, width):
    # Shuffle ordinals once. Each distribution maps the same permutation
    # to a different independently known sequence of scalar values.
    order = list(range(QUERIES))
    for i in range(QUERIES):
        seed = (1664525 * seed + 1013904223) & 0xffffffff
        pos = (seed * (i + 1)) >> 32
        order[pos], order[i] = order[i], order[pos]
    words = [term(0, i + 0.5) for i in range(width)]
    return [
        ("hit", QUERIES, fold(words[i % width] for i in order)),
        ("miss", 0, fold(MASK for _ in order)),
        ("mixed", QUERIES // 2,
         fold(MASK if i & 1 else words[(i // 2) % width] for i in order)),
    ]


class ShapeRunner(Runner):
    def __init__(self, folder, deadline):
        self.bins = {NAME: binary(folder, NAME)}
        self.deadline = deadline
        self.processes = self.rows = self.rejections = 0

    def invalid_arguments(self):
        for args in [(), (0,), (-1, 4), (1 << 32, 4), (0, 3), (0, 8193),
                     (0, 4, 0), (0, 4, 513), (0, 4, "other"), (0, 4, 2, "other"),
                     (0, 4, "wide", "extra"), (0, 4, FLAG, FLAG), (0, 3, FLAG)]:
            self.invoke(NAME, *args, reject=True)

    def output(self, name, args, expected_header):
        command = " ".join([name, *args])
        try:
            result = subprocess.run(
                [self.bins[name], *args], stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                timeout=min(60, self.remaining()),
            )
        except subprocess.TimeoutExpired as error:
            raise Failure(f"{command} exceeded its deadline") from error
        self.remaining()
        self.processes += 1
        require(result.returncode == 0 and not result.stderr,
                f"{command} failed ({result.returncode}) {result.stderr[:400]!r}")
        raw = result.stdout.decode("ascii").replace("\r\n", "\n")
        require(raw.endswith("\n") and "\r" not in raw, f"{command} incomplete output")
        header, *lines = raw[:-1].split("\n")
        same(header, expected_header, f"{command} header")
        return command, lines

    def history(self, folder, seed, large):
        self.bins[HISTORY] = binary(folder, HISTORY)
        for args in [(), (0, 256), (-1, 257, "wide"), (1 << 32, 257, "packed"),
                     (1, 255, "mixed"), (2, 8193, "wide"), (0, 256, "other"),
                     (1, 256, "wide", "extra")]:
            self.invoke(HISTORY, *args, reject=True)
        for width in ([256, 257, 2731, 4096, 8192] if large else [256, 257]):
            for trial in (seed, seed ^ 1):
                expected = history_work(trial, width)
                for arm in ARMS:
                    self.check_history(trial, width, arm, expected)

    def check_history(self, seed, width, arm, expected):
        args = [str(seed), str(width), arm]
        command, lines = self.output(HISTORY, args, HISTORY_HEADER)
        same(len(lines), 36, f"{command} row count")
        order = ("object", "fields") if seed & 1 else ("fields", "object")
        cursor = iter(lines)
        for depth in range(6):
            sizes = set()
            for kind, hits, checksum in expected:
                for access in order:
                    where = f"{command} depth {depth} {kind} {access}"
                    fields = next(cursor).split(",")
                    same(len(fields), 14, f"{where} field count")
                    same(fields[:6], [*args, str(depth), kind, access], f"{where} identity")
                    values = [unsigned(x, where) for x in fields[6:]]
                    same((values[0], values[1], values[3]), (QUERIES, hits, checksum),
                         f"{where} workload")
                    triangular = width * (width + 1) // 2
                    counts = [1 + width + 2 * depth, triangular + depth * (2 * width - 1),
                              2 * width]
                    same(values[5:], counts, f"{where} shapes and properties")
                    minimum = 8 * width + counts[-1] * (16 if arm == "wide" else 8)
                    require(values[4] >= minimum, f"{where} missing backing storage")
                    sizes.add(values[4])
            same(len(sizes), 1, f"{command} retained bytes at depth {depth}")
        self.rows += len(lines)

    def check(self, seed, n, edits, arm, rows, prefix=False):
        args = [str(seed), str(n)]
        if edits != 512 or n != 4:
            args.append(str(edits))
        if arm != "wide" or n > 5:
            args.append(arm)
        if prefix:
            args.append(FLAG)
        command, lines = self.output(NAME, args, HEADER)
        same(len(lines), len(rows), f"{command} row count")
        previous = None
        retained = {}
        for i, line in enumerate(lines):
            # Reverse within each band, retaining front-to-back band order.
            band, phase, ops, checksum, before, after = rows[i ^ (seed & 1) if prefix else i]
            where = f"{command} row {i + 1} {band}/{phase}"
            fields = line.split(",")
            same(len(fields), 18, f"{where} field count")
            same(fields[:5], [str(seed), str(n), arm, band, phase], f"{where} identity")
            values = [unsigned(v, f"{where} field {j}") for j, v in enumerate(fields[5:], 6)]
            same((values[0], values[2]), (ops, checksum), f"{where} operations and checksum")
            same(tuple(values[5::2]), before, f"{where} counts before")
            same(tuple(values[6::2]), after, f"{where} counts after")
            start, end = values[3:5]
            retained[band, phase] = start, end
            if phase.startswith("copy_"):
                size = 8 * n * ops
                same((start, end), (size if phase == "copy_reserved" else 0, size),
                     f"{where} key buffer bytes")
                continue
            if not prefix and phase not in ("assign", "fork_delete"):
                same(start, previous, f"{where} storage continuity")
            for size, counts in ((start, before), (end, after)):
                minimum = 8 * counts[2] + (16 if arm == "wide" else 8) * counts[3]
                require(size >= minimum, f"{where} missing key or value storage")
            if before[0] == after[0]:
                same(end, start, f"{where} retained bytes on reuse")
            else:
                require(end >= start, f"{where} unexpected storage loss")
            previous = end
        self.rows += len(lines)
        return retained


def main():
    deadline = monotonic() + 225
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--bin-dir", required=True, type=Path)
    parser.add_argument("--seed", default="12345")
    parser.add_argument("--large", action="store_true")
    parser.add_argument("--history", action="store_true")
    args = parser.parse_args()
    seed = unsigned(args.seed, "--seed")
    require(seed < 1 << 32, "--seed must fit in 32 bits")
    runner = ShapeRunner(args.bin_dir, deadline)
    runner.invalid_arguments()
    cases = [(4, 512, "matched"), (5, 1, "parent_capacity"), (6, 2, "child_capacity"),
             (255, 17, "parent_width"), (256, 17, "child_width"), (257, 65, "matched"),
             (2730, 5, "parent_capacity"), (2731, 5, "child_capacity"), (2732, 5, "matched")]
    if args.large:
        cases.extend([(4096, 512, "matched"), (8192, 512, "matched")])
    for n, edits, boundary in cases:
        runner.remaining()
        normal, control = expected_rows(seed, n, edits, boundary)
        for arm in ARMS:
            runner.check(seed, n, edits, arm, normal)
            first = runner.check(seed, n, edits, arm, control, prefix=True)
            second = runner.check(seed ^ 1, n, edits, arm, control, prefix=True)
            same(second, first, f"width {n} {arm} retained bytes in reverse order")
    if args.history:
        runner.history(args.bin_dir, seed, args.large)
    runner.remaining()
    print(f"matrix={'large' if args.large else 'compact'} seed={seed} "
          f"validated={runner.rows} rejected={runner.rejections} processes={runner.processes}")


if __name__ == "__main__":
    try:
        main()
    except (Failure, OSError, UnicodeError) as error:
        print(f"shape check failed: {error}", file=sys.stderr)
        sys.exit(1)
