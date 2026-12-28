"""Check system and transfers across all layouts with independent scalar oracles.

Run with --bin-dir DIR [--seed INTEGER] [--large]. Both executable names and
.exe names are supported. Compact sizes cover one record, a partial stride
and 2048 records. The large matrix adds each program's maximum record count.
Checks include CLI rejection, output schemas, retained storage, checksums
and both the projected and decoded register routes. Elapsed fields are
validated as integers only. Execution is serial and produces no files.
"""

import argparse
import os
from pathlib import Path
import re
import struct
import subprocess
import sys
from time import monotonic


ARMS = ("wide", "packed", "mixed")
LIMITS = {"system": 32_768, "transfers": 262_144}
PATTERNS = {"finite": 0, "inline-64": 64, "conflict-64": 64,
            "inline-4": 4, "conflict-4": 4}
MASK = (1 << 64) - 1
STEP = 0x9E3779B97F4A7C15
PAYLOAD = (1 << 48) - 1


class Failure(Exception):
    pass


def require(ok, message):
    if not ok:
        raise Failure(message)


def same(actual, expected, where):
    if actual != expected:
        raise Failure(f"{where} expected {expected!r}, got {actual!r}")


def unsigned(token, where):
    if not re.fullmatch(r"0|[1-9][0-9]{0,19}", token) or int(token) > MASK:
        raise Failure(f"{where} invalid unsigned 64-bit integer {token[:60]!r}")
    return int(token)


def binary(folder, name):
    for suffix in ((".exe", "") if os.name == "nt" else ("", ".exe")):
        path = folder / (name + suffix)
        if path.is_file():
            return str(path.resolve())
    raise Failure(f"missing {name} executable in {folder}")


class Runner:
    def __init__(self, folder, deadline):
        self.deadline = deadline
        self.bins = {name: binary(folder, name) for name in LIMITS}
        self.processes = self.rejections = self.rows = 0
        self.word = self.escape = None

    def remaining(self):
        left = self.deadline - monotonic()
        require(left > 0, "overall deadline exceeded")
        return left

    def invoke(self, name, *args, reject=False):
        args = list(map(str, args))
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
        detail = result.stderr[:400].decode("utf-8", errors="replace").strip()
        if reject:
            require(result.returncode == 1 and not result.stdout and f"{name} SEED" in detail,
                    f"{command} expected usage error, got {result.returncode} {detail}")
            self.rejections += 1
            return
        require(result.returncode == 0 and not result.stderr,
                f"{command} failed or emitted diagnostics ({result.returncode}) {detail}")
        raw = result.stdout.decode("ascii").replace("\r\n", "\n")
        require(raw.endswith("\n") and "\r" not in raw, f"{command} incomplete output")
        rows = {}
        width = 7 if name == "system" else 19
        for index, line in enumerate(raw[:-1].split("\n"), 1):
            where = f"{command} row {index}"
            fields = line.split(",")
            same(len(fields), width, f"{where} field count")
            case, arm = fields[:2]
            same(arm, args[1], f"{where} layout")
            require(case not in rows, f"{where} duplicate case {case!r}")
            values = tuple(unsigned(s, f"{where} field {i}")
                           for i, s in enumerate(fields[2:], 3))
            rows[case] = values[:4] + values[5:]  # Omit elapsed nanoseconds.
        self.rows += len(rows)
        return rows

    def invalid_arguments(self):
        for name, limit in LIMITS.items():
            for args in [(), (-1, "wide", 1), (1 << 64, "wide", 1),
                         (0, "unknown", 1), (0, "wide", 0), (0, "wide", limit + 1),
                         (0, "wide", 1, "unknown")]:
                self.invoke(name, *args, reject=True)
        self.invoke("system", 0, "wide", 1, "decoded", reject=True)
        self.invoke("transfers", 0, "wide", "decoded", reject=True)
        self.invoke("transfers", 0, "wide", 1, "decoded", "extra", reject=True)


def signed(x, bits):
    high = 1 << (bits - 1)
    return ((x + high) & (2 * high - 1)) - high


def bits(x):
    return int.from_bytes(struct.pack(">d", x), "big")


def random_word(state):
    z = (state ^ (state >> 30)) * 0xBF58476D1CE4E5B9 & MASK
    z = (z ^ (z >> 27)) * 0x94D049BB133111EB & MASK
    return z ^ (z >> 31)


def shuffle(seed, n, word=8):
    order = list(range(n))
    mask = (1 << (word * 8)) - 1
    for i in range(n - 1, 0, -1):
        seed = (seed + STEP) & MASK
        j = (random_word(seed) & mask) % (i + 1)
        order[i], order[j] = order[j], order[i]
    return order, seed


def mix(h, x, rotation=11):
    return (((h << rotation | h >> (64 - rotation)) ^ x) * STEP) & MASK


def nan_count(n, stride):
    return (n + stride - 1) // stride if stride else 0


def capacity(live, limit):
    # The first allocation holds up to four rows. Later growth doubles
    # capacity until it reaches the limit of the owning escape table.
    return min(limit, max(4, 1 << (live - 1).bit_length())) if live else 0


def transfer_checksums(runner, seed, n):
    order, _ = shuffle(seed, n)
    banks = []
    for bank in range(2):
        hashes = dict.fromkeys(PATTERNS, 0)
        for pos, i in enumerate(order):
            if pos % 8192 == 0:
                runner.remaining()
            state = ((seed ^ (i * 0xD1342543DE82EF95)) + STEP) & MASK
            payload = random_word(state) & PAYLOAD
            state ^= bank * 0xA0761D6478BD642F
            x = signed(random_word((state + STEP) & MASK), 16) / 256.0
            y = signed(random_word((state + 2 * STEP) & MASK), 16) / 128.0
            raw = -0.0 if i == 1 else signed(payload, 32) / 128.0
            if bank:
                raw = -raw
            finite = bits(raw)
            score = bits((int(raw) ^ int(y)) * x - y + x)
            # NaNs convert to zero for XOR. The raw copy retains all 64 bits.
            nan_score = bits(int(y) * x - y + x)
            for case, stride in PATTERNS.items():
                if stride and i % stride == 0:
                    tag = 0xFFF9 + (i // stride) % 7 if case.startswith("conflict") else 0xFFF8
                    value, result = (tag << 48) | (payload ^ bank), nan_score
                else:
                    value, result = finite, score
                hashes[case] = mix(mix(hashes[case], value, 17), result, 17)
        banks.append(hashes)
    return {case: mix(banks[0][case], banks[1][case], 17) for case in PATTERNS}


def check_transfers(runner, seed, n):
    expected = transfer_checksums(runner, seed, n)
    names = {f"transfers/{n}/{case}" for case in PATTERNS}
    records, reps = 2 * n, max(16_384 // n, 2)
    for arm in ARMS:
        projected = runner.invoke("transfers", seed, arm, n)
        decoded = runner.invoke("transfers", seed, arm, n, "decoded")
        same(set(projected), names, f"transfers {arm} case set")
        same(set(decoded), names, f"transfers {arm} decoded case set")
        for case, stride in PATTERNS.items():
            name = f"transfers/{n}/{case}"
            where = f"{name} {arm}"
            row = projected[name]
            same(decoded[name], row, f"{where} decoded route")
            total, checksum, cells, regs, spare, escapes, order, live = row[2:10]
            same(row[:2], (records, reps), f"{where} counts")
            same(checksum, expected[case], f"{where} checksum")
            affected = nan_count(n, stride)
            same(row[10:], (2 * affected, records * 3, records * 4, records * 2,
                            records * 2, seed), f"{where} NaNs, operations and seed")
            same(cells, 8 * n * (16 if arm == "wide" else 8), f"{where} cells")
            same(regs, 4 * (8 if arm == "packed" else 16), f"{where} registers")
            same(spare, 0, f"{where} spare bytes")
            if runner.word is None:
                runner.word = order // n
                require(runner.word in (4, 8), f"{where} unsupported index width")
            same(order, runner.word * n, f"{where} permutation")
            banks = {"wide": 0, "packed": 2, "mixed": 3}[arm]
            same(live, affected * banks if case.startswith("conflict") else 0,
                 f"{where} live escapes")
            slots = capacity(live, 3 * n)
            if slots and runner.escape is None:
                # Infer Rust enum padding from the target, independently of
                # the Python interpreter's own architecture.
                runner.escape = escapes // slots
                sizes = (24, 32) if runner.word == 8 else (20, 24, 28, 32)
                require(runner.escape in sizes, f"{where} invalid escape row size")
            same(escapes, slots * (runner.escape or 0), f"{where} escape allocation")
            same(total, cells + regs + spare + escapes + order, f"{where} retained")


def root_checksum(n):
    # Scalar kind numbers in callback order. Both cells and map values
    # preserve duplicate roots. Shared property prefixes retain their keys.
    obj, string, symbol, integer = 4, 5, 6, 7
    h = 0
    for count, pattern in [
        (2 * n, (obj, string, string, integer, symbol)),
        (n + 1, (obj,)), (n, (string, obj)), (n, (integer,)),
        (1, (string, string, symbol, string, symbol, string)),
    ]:
        for _ in range(count):
            for kind in pattern:
                h = mix(h, kind)
    return mix(h, 14 * n + 7)


def system_checksums(order, state, stride, roots):
    first = second = 0
    rows = []
    for i in range(len(order)):
        state = (state + STEP) & MASK
        x = random_word(state)
        state = (state + STEP) & MASK
        word = random_word(state)
        scalar = signed(x, 32) / 256.0
        if stride and i % stride == 0:
            raw, converted = 0xFFFA000000000000 | (word & PAYLOAD), 0
        else:
            number = signed(word, 32) / 128.0
            raw, converted = bits(number), int(number)
        flag = word & 1
        for j, value in enumerate((4, bits(scalar), 5, 5, 7, 6, 32 + flag, raw)):
            first = mix(first, value)
            second = mix(second, value ^ int(j in (1, 6, 7)))
        magnitude = x << 32 | i
        rows.append((scalar, signed(x >> 32, 16), raw, converted, flag,
                     -magnitude if x & 1 else magnitude))
    h = last = 0
    for i in order:
        scalar, digits, raw, converted, flag, integer = rows[i]
        score = scalar + last - digits * -3 + (converted ^ 7) + flag
        last ^= signed(int(score), 32)
        adjusted = integer + last
        h = mix(mix(mix(h, raw), bits(score)), int(adjusted < 0))
        words = abs(adjusted)
        while words:
            h = mix(h, words & 0xFFFFFFFF)
            words >>= 32
    flow = mix(h, roots)
    return {"copy": first, "transfer": first, "roots": roots,
            "materialized": flow, "direct": flow,
            "transfer-disjoint": mix(first, first), "transfer-alternating": mix(first, second)}


def check_system(runner, seed, n):
    order, state = shuffle(seed, n, runner.word)
    roots = root_checksum(n)
    groups = {}
    for stride in (0, 64, 4):
        runner.remaining()
        for case, checksum in system_checksums(order, state, stride, roots).items():
            groups[f"system/{case}/{n}/nan-stride-{stride}"] = case, stride, checksum
    bases = {}
    reps = max(16_384 // n, 2)
    for arm in ARMS:
        rows = runner.invoke("system", seed, arm, n)
        same(set(rows), set(groups), f"system {arm} case set")
        cell = 16 if arm == "wide" else 8
        reg = 8 if arm == "packed" else 16
        base = rows[f"system/copy/{n}/nan-stride-0"][2]
        bases[arm] = base
        # Lower bound from columns, dense records, two collections, object
        # properties, lane buffer and order. The other owners vary by target.
        minimum = (23 * n + 7) * cell + reg + 8 * (n + 1) + runner.word * n
        require(minimum <= base < 1 << (runner.word * 8), f"system {arm} invalid base bytes")
        for name, (case, stride, checksum) in groups.items():
            paired = case.startswith("transfer-")
            count = 16 * n if paired else (8 * n if case in ("copy", "transfer") else n)
            retained = base + (8 * n * cell if paired else 0)
            if stride and arm != "wide":
                affected = nan_count(n, stride)
                # Objects and operand scratch survive all measurements.
                # The legacy transfer aliases its copied NaNs. In the new
                # banks Mixed additionally owns the destination payloads.
                banks = (3 if arm == "mixed" else 2) if paired else 1
                limit = (3 if paired else 2) * n + 1
                slots = capacity(affected, n) + 4 + capacity(banks * affected, limit)
                retained += slots * runner.escape
            expected = (count, (reps + 1) // 2 if paired else reps, retained, checksum)
            same(rows[name], expected, f"{name} {arm} count, reps, retained and checksum")
    same(bases["mixed"], bases["packed"] + 8, f"system/{n} single register delta")
    require(bases["wide"] > bases["mixed"], f"system/{n} inconsistent cell storage")


def main():
    deadline = monotonic() + 260
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--bin-dir", required=True, type=Path)
    parser.add_argument("--seed", default="12345")
    parser.add_argument("--large", action="store_true", help="also check both maximum sizes")
    args = parser.parse_args()
    seed = unsigned(args.seed, "--seed")
    runner = Runner(args.bin_dir, deadline)
    runner.invalid_arguments()
    for size in (1, 67, 2048):
        check_transfers(runner, seed, size)
        check_system(runner, seed, size)
    if args.large:
        check_transfers(runner, seed, LIMITS["transfers"])
        check_system(runner, seed, LIMITS["system"])
    runner.remaining()
    print(f"matrix={'large' if args.large else 'compact'} seed={seed} "
          f"validated={runner.rows} rejected={runner.rejections} processes={runner.processes} "
          f"index_bytes={runner.word} escape_row_bytes={runner.escape}")


if __name__ == "__main__":
    try:
        main()
    except (Failure, OSError, UnicodeError) as error:
        print(f"layout check failed: {error}", file=sys.stderr)
        sys.exit(1)
