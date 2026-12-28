"""Compare release probes with independently built QuickJS-NG drivers.

Run with --bin-dir DIR --reference-dir DIR. Both extensionless names and
.exe names are supported. The drivers must be runnable on the current host.
The compact matrix covers every family, input mode and layout. --large
adds sizes, placement offsets, complete signed limb streams and lifetimes.
--suite and --layout can be repeated to partition a run.
--dictionary and --flexible add property stores to field-mutation. All stores
use the same reference output for each mode and report separate totals.

Counts refer to Rust data rows validated against the reference. Durations
and implementation-specific storage sizes are checked for format only.
No files are produced. A timeout fails the selected matrix.
"""

import argparse
from collections import Counter
import itertools
import os
from pathlib import Path
import re
import subprocess
import sys
from time import monotonic


LAYOUTS = ("wide", "packed", "mixed")
DEADLINE_SECONDS = 270
CHILD_SECONDS = 75

# Literal fields must match exactly, including all leading dimensions.
# Only the result columns are compared across implementations. Byte charges
# can include different owners, capacities and allocator bookkeeping.
CHECK, TIME, BYTES = "checksum", "nanoseconds", "storage"


class Failure(Exception):
    pass


def unsigned(value, where):
    if not value.isdigit() or len(value) > 20 or int(value) >= 1 << 64:
        raise Failure(f"{where} expected an unsigned 64-bit integer, got {value[:60]!r}")
    return int(value)


class Output:
    def __init__(self, command, raw):
        self.command = command
        self.lines = raw.decode("ascii").splitlines()

    def atom_base(self):
        if not self.lines:
            raise Failure(f"{self.command} missing the atom base")
        base = unsigned(self.lines.pop(0), self.command)
        if not 0 < base < 1 << 32:
            raise Failure(f"{self.command} invalid atom base {base}")
        return base

    def read(self, schema):
        if not schema or len(self.lines) != len(schema):
            raise Failure(f"{self.command} expected {len(schema)} rows, got {len(self.lines)}")
        results = []
        for number, (line, fields) in enumerate(zip(self.lines, schema), 1):
            where = f"{self.command} row {number}"
            # A full signed limb stream has no metadata or duration fields.
            if isinstance(fields, int):
                if len(line) != fields or not re.fullmatch("[0-9a-f]+", line):
                    raise Failure(f"{where} expected {fields} hexadecimal digits")
                results.append(line)
                continue
            tokens = line.split()
            if len(tokens) != len(fields):
                raise Failure(f"{where} expected {len(fields)} fields, got {len(tokens)}")
            checks = []
            for column, (token, field) in enumerate(zip(tokens, fields), 1):
                location = f"{where} column {column}"
                if field in (CHECK, TIME, BYTES):
                    value = unsigned(token, location)
                    if field == CHECK:
                        checks.append(value)
                elif token != str(field):
                    raise Failure(f"{location} expected {field!s}, got {token[:60]!r}")
            if not checks:
                raise Failure(f"{where} has no result fields")
            results.append(tuple(checks))
        return results


class Runner:
    def __init__(self, args, deadline):
        self.args = args
        self.deadline = deadline
        self.layouts = selected(args.layout, LAYOUTS)
        self.processes = 0
        self.validated = 0
        self.additional = Counter()
        self.env = os.environ.copy()
        for name in ("FIELD_LAYOUT", "FIELD_LOOKUP_SCAN", "FIELD_LINEAR_SCAN", "FIELD_GROWTH_BYTES", "FIELD_RESERVE_INDICES", "FIELD_RESERVE_PROPERTIES",
                     "FIELD_REVERSE_WIDTHS", "FIELD_REVERSE_STRIDES"):
            self.env.pop(name, None)

    def check_deadline(self):
        remaining = self.deadline - monotonic()
        if remaining <= 0:
            raise Failure("overall deadline exceeded, partition with --suite or --layout")
        return remaining

    def run(self, name, *args):
        folder = self.args.reference_dir if name.startswith("ruvex-") else self.args.bin_dir
        suffixes = (".exe", "") if os.name == "nt" else ("", ".exe")
        for suffix in suffixes:
            binary = folder / (name + suffix)
            if binary.is_file():
                break
        else:
            raise Failure(f"missing executable {name} in {folder}")
        params = [str(self.args.seed), *map(str, args)]
        command = " ".join([name, *params])
        timeout = min(CHILD_SECONDS, self.check_deadline())
        try:
            process = subprocess.run(
                [str(binary.resolve()), *params],
                stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                env=self.env,
                timeout=timeout,
            )
        except subprocess.TimeoutExpired as error:
            raise Failure(f"{command} exceeded its deadline") from error
        self.check_deadline()
        self.processes += 1
        if process.returncode:
            detail = process.stderr[:400].decode("utf-8", errors="replace").strip()
            raise Failure(f"{command} exited with {process.returncode} {detail}")
        return Output(command, process.stdout)

    def compare(self, output, schema, expected):
        actual = output.read(schema)
        if len(actual) != len(expected):
            raise Failure(f"{output.command} reference and candidate row counts differ")
        for i, (got, want) in enumerate(zip(actual, expected), 1):
            if got != want:
                if isinstance(want, str):
                    pos = next(j for j, (a, b) in enumerate(zip(got, want)) if a != b)
                    raise Failure(f"{output.command} row {i} differs at limb {pos // 8}")
                raise Failure(f"{output.command} row {i} expected {want}, got {got}")
        self.validated += len(actual)

    def pair(self, suite, args, schema, variants=((),), *, atom=False, rust_schema=None, also=()):
        reference = self.run(f"ruvex-{suite}", *args)
        base = (reference.atom_base(),) if atom else ()
        expected = reference.read(schema)
        primary = suite.replace("-", "_")
        for variant in variants:
            for name in (primary, *also):
                output = self.run(name, *base, *args, *variant)
                if atom and output.atom_base() != base[0]:
                    raise Failure(f"{output.command} disagrees with the reference atom base")
                self.compare(output, schema if rust_schema is None else rust_schema, expected)
                if name != primary:
                    self.additional[name] += len(expected)


def primitive(r):
    names = ("point", "nullish", "truth", "add", "pair", "chain", "field", "dense")
    controls = ("scalar", *r.layouts)
    groups = (
        ("arithmetic", ("nullish", "add", "pair", "chain"), (*controls, "primitive")),
        ("observations", ("point", "truth"), controls),
        ("properties", ("field", "dense", "borrowed"), controls),
    )
    counts = (1009, 8191, 32749) if r.args.large else (1009,)
    for n, mode in itertools.product(counts, range(7)):
        ref = r.run("ruvex-probe", n, mode)
        checks = dict(zip(names, ref.read([(key, CHECK, TIME) for key in names])))
        checks["borrowed"] = checks["field"]
        for binary, keys, arms in groups:
            for arm in arms:
                output = r.run(binary, n, mode, arm)
                r.compare(output, [(key, CHECK, TIME) for key in keys], [checks[k] for k in keys])
                if binary == "arithmetic" and arm in r.layouts:
                    for flag in ("--fold", "--column"):
                        output = r.run(binary, n, mode, arm, flag)
                        r.compare(output, [(key, CHECK, TIME) for key in keys], [checks[k] for k in keys])



def text_batches(r):
    arms = ["flat", "exact", "managed"]
    if not r.args.skip_pooled:
        arms.append("pooled")
    sizes = (8, 11, 12, 22, 23, 64, 1024, 8192) if r.args.large else (8, 64)
    common = (CHECK, TIME, TIME, TIME, TIME)
    for n, mode in itertools.product(sizes, range(3)):
        ref = r.run("ruvex-text-batches", n, mode)
        expected = ref.read([(*common, 0, 0, 0)])
        for arm in arms:
            retained = 0 if arm in ("flat", "exact") else BYTES
            output = r.run("text_batches", n, mode, arm)
            r.compare(output, [(*common, BYTES, BYTES, retained)], expected)


def buffer_storage(r):
    variants = ((), ("--lanes",))
    dimensions = tuple(itertools.product((64, 1024, 16384, 65536), (1, 2, 4, 8)))
    for prefix, args in [((), ()), (("sum",), ("--sum",))]:
        schema = [(*prefix, n, w, TIME, TIME, CHECK, CHECK) for n, w in dimensions]
        r.pair("buffer-storage", args, schema, variants)
    for offset in ((0, 64, 2048, 4088) if r.args.large else (0, 4088)):
        schema = [
            ("layout", n, w, 0, offset, TIME, TIME, TIME, CHECK, CHECK)
            for n, w in dimensions if n >= 16384
        ]
        r.pair("buffer-storage", ("--layout", offset), schema, variants)


SIGNED_SIZES = (
    (1, 1), (2, 2), (4, 4), (8, 8), (16, 16), (32, 32), (64, 64), (128, 128),
    (16, 1), (64, 3), (128, 16), (3, 64), (3, 2), (7, 3), (13, 6), (15, 14),
    (17, 2), (23, 7), (31, 16), (47, 5), (63, 31), (96, 17), (127, 65), (128, 127),
)


def signed_integer(r):
    variants = ((), ("--spare-words=1024",))
    if r.args.large:
        variants += (("--spare-words=0",), ("--spare-words=3",))
    for group in ("", "--logic", "--shifts", "--division"):
        args = (group,) if group else ()
        sizes = SIGNED_SIZES if group == "--division" else SIGNED_SIZES[:12]
        schema, words = [], []
        for n, m in sizes:
            for op in range(4 if group == "--logic" else 2):
                passes = 256
                if group == "--division":
                    passes = min(256, max(8, 8192 // (n * m)))
                elif not group and op == 1:
                    passes = max(2, 8192 // (n * m))
                schema.append((n, m, op, passes, TIME, CHECK, CHECK))
                words.append(64 * (n + m + 1) * 8)
        modes = variants + (("--destination",),)
        single = modes + (("--slot",),)
        r.pair("signed-integer", args, schema, single)
        if r.args.large and group:
            r.pair("signed-integer", (*args, "--words"), words, single)
        if r.args.large and group in ("", "--logic"):
            # Eight live values with three retained for three batches.
            live = [(3, (row[3] * 8 + 2) // 3, "scatter", 3, 8, *row) for row in schema]
            flags = ("--live=8", "--retain=3", "--scatter", "--duration=3")
            r.pair("signed-integer", (*args, *flags), live, modes)


def integer_number(r):
    for args in [(), ("--cycle",)]:
        schema = []
        for width in (1, 2, 3, 4, 8, 16, 32, 33, 64):
            if not args:
                schema.append(("to", width, TIME, 32768, CHECK, 8, 0))
            if width <= 32:
                prefix = ("cycle",) if args else ()
                schema.append((*prefix, "from", width, TIME, 32768, CHECK, BYTES, BYTES))
        r.pair("integer-number", args, schema)


def array_group(r):
    widths = (4, 16, 63, 128, 257, 1024, 4096, 16385)
    edges = (1, 3, 5, 7, 8, 9, 15, 17, 31, 32, 33, 64, 65, 97, 513, 5003)
    for args, sizes in [((), widths), (("--lifetime",), widths), (("--boundary",), edges)]:
        times = (TIME,) * (5 if args else 3)
        schema = [(n, 131072 // n, *times, BYTES, CHECK, CHECK) for n in sizes]
        r.pair("array-group", args, schema, [(arm,) for arm in r.layouts])


def field_mutation(r):
    variants = [(arm,) for arm in r.layouts]
    additional = tuple(name for name in ("dictionary", "flexible") if getattr(r.args, name, False))

    def check(flag, rows):
        args = (flag,) if flag else ()
        r.pair("field-mutation", args, rows, variants, atom=True, also=additional)

    strides = (1, 7919)
    for flag, limit in [("--growth", 33), ("--extended-growth", 96)]:
        rows = [(i, s, TIME, BYTES if i else 0, CHECK) for s in strides for i in range(limit + 1)]
        check(flag, rows)
    for flag, steps in [("--mixed-growth", strides), ("--mixed-holdout", (64, 0))]:
        rows = [(w, s, TIME, TIME, BYTES, CHECK) for w in (2, 8, 32, 128) for s in steps]
        check(flag, rows)
    sizes = (8, 64, 512, 4096, 13, 257, 3001, 1, 2, 3, 4, 5, 6, 7, 9, 17, 33)
    for flag in ("", "--split-delete", "--independent-read", "--varied-read",
                 "--scatter-read", "--scatter-miss"):
        steps = (4, 0) if flag.startswith("--scatter-") else strides
        count = 6 if flag else 3
        tail = (TIME,) * count + (CHECK,) * count
        rows = [(n, s, BYTES, BYTES, *tail) for n in sizes for s in steps]
        check(flag, rows)


def symbols(r):
    names = ("anonymous", "described", "sparse", "mixed", "registered", "repeated")
    for flag in ("--direct", "--repeat"):
        for access, index in itertools.product(("--once", "--full", "--many"), range(12)):
            count = 128 if index < 6 else 4096
            samples = 65536 if access == "--many" else count
            tail = (names[index % 6], count, samples, TIME, TIME, TIME, CHECK)
            label = "ng" if flag == "--direct" else "repeat"
            r.pair("symbols", (flag, access, index), [(label, *tail)],
                   rust_schema=[(flag[2:], *tail)])


SUITES = {
    "primitive": primitive,
    "text-batches": text_batches,
    "buffer-storage": buffer_storage,
    "signed-integer": signed_integer,
    "integer-number": integer_number,
    "array-group": array_group,
    "field-mutation": field_mutation,
    "symbols": symbols,
}


def selected(names, available):
    return tuple(available) if not names or "all" in names else tuple(dict.fromkeys(names))


def main():
    deadline = monotonic() + DEADLINE_SECONDS
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--bin-dir", type=Path, required=True)
    parser.add_argument("--reference-dir", type=Path, required=True)
    parser.add_argument("--seed", type=int, default=12345)
    parser.add_argument("--suite", action="append", choices=("all", *SUITES),
                        type=lambda name: name.replace("_", "-"))
    parser.add_argument("--layout", action="append", choices=("all", *LAYOUTS),
                        help="column layouts to check, retaining scalar and primitive controls")
    parser.add_argument("--large", action="store_true", help="include the expanded matrix")
    parser.add_argument("--dictionary", action="store_true",
                        help="also check the dictionary executable for every field-mutation mode")
    parser.add_argument("--flexible", action="store_true",
                        help="also check shared prefixes with per-receiver edits")
    parser.add_argument("--skip-pooled", action="store_true",
                        help="explicitly omit pooled text for archived binaries")
    args = parser.parse_args()
    if not 0 <= args.seed < 1 << 32:
        parser.error("--seed must fit an unsigned 32-bit integer")
    runner = Runner(args, deadline)
    suites = selected(args.suite, SUITES)
    if args.flexible and "field-mutation" not in suites:
        parser.error("--flexible requires the field-mutation suite")
    if args.dictionary and "field-mutation" not in suites:
        parser.error("--dictionary requires the field-mutation suite")
    print(f"seed={args.seed} matrix={'large' if args.large else 'compact'} "
          f"layouts={','.join(runner.layouts)} suites={','.join(suites)}", flush=True)
    if args.skip_pooled and "text-batches" in suites:
        print("skipped text-batches/pooled by explicit request", flush=True)
    for suite in suites:
        start = runner.validated
        runner.additional.clear()
        SUITES[suite](runner)
        runner.check_deadline()
        primary = runner.validated - start - sum(runner.additional.values())
        print(f"{suite} validated={primary}", flush=True)
        for name, count in runner.additional.items():
            print(f"{name} validated={count}", flush=True)
    print(f"total validated={runner.validated} processes={runner.processes}")


if __name__ == "__main__":
    try:
        main()
    except (Failure, OSError, UnicodeError) as error:
        print(f"differential validation failed: {error}", file=sys.stderr)
        sys.exit(1)
