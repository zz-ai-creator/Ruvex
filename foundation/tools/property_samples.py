"""Collect serial, checksum-verified property diagnostics in a new CSV.

Use an ignored output directory. Round zero is warm-up. Each six measured
rounds cover all arm orders. Times are raw batch nanoseconds. Rust charges
rounded-up dynamic store capacity per receiver, while QuickJS-NG reports
the first receiver's private property buffers. Do not compare byte counts
across those scopes. This diagnostic cannot establish hardware isolation.
"""

import argparse
import csv
import hashlib
import os
from pathlib import Path
import sys
from time import monotonic
from types import SimpleNamespace

from differential import DEADLINE_SECONDS, LAYOUTS, Failure, Runner, field_mutation


REFERENCE = "quickjs-ng"
BINARIES = {REFERENCE: "ruvex-field-mutation", "shared": "field_mutation",
            "dictionary": "dictionary"}
FLEXIBLE_SCANS = ("direct", "linear")
MODES = ("basic", "split-delete", "varied-read", "scatter-miss")
POLICIES = ("1", "existing", "batch")


RESERVATIONS = {
    "none": {}, "shared": {"FIELD_RESERVE_PROPERTIES": "1"},
    "indices": {"FIELD_RESERVE_INDICES": "1"},
    "both": {"FIELD_RESERVE_PROPERTIES": "1", "FIELD_RESERVE_INDICES": "1"},
}
CASE_ORDERS = ("forward", "widths", "strides", "both")
SCANS = {"direct": {}, "linear": {"FIELD_LINEAR_SCAN": "1"}, "prepared": {"FIELD_PREPARE_SCAN": "1"},
         "projected": {"FIELD_PROJECT_SCAN": "1"},
         "interleaved": {"FIELD_INTERLEAVE_SCAN": "1"},
         **{k: {"FIELD_PREPARE_SCAN": "1", "FIELD_SCAN_REBUILD": k} for k in ("fresh", "reuse")}}


for group in (2, 4, 8):
    SCANS[f"interleaved-{group}"] = {**SCANS["interleaved"], "FIELD_SCAN_GROUP": str(group)}

for policy in ("fresh", "reuse"):
    for passes in (1, 2, 4, 8, 16, 32):
        SCANS[f"{policy}-{passes}"] = {**SCANS[policy], "FIELD_SCAN_PASSES": str(passes)}
        SCANS[f"keys-{policy}-{passes}"] = {
            **SCANS[f"{policy}-{passes}"], "FIELD_PREPARE_SCAN": "keys"
        }


def case_indices(count, direction):
    """Map canonical cases to launch positions. Each reversal is its own inverse."""
    if direction not in CASE_ORDERS or count % 2:
        raise Failure("invalid paired case order")
    widths = range(0, count, 2)
    if direction in ("widths", "both"):
        widths = reversed(widths)
    offsets = (1, 0) if direction in ("strides", "both") else (0, 1)
    return [i + offset for i in widths for offset in offsets]


def matrix(mode):
    """Collect the checker's exact row order and field types without launching it."""
    flags = () if mode == "basic" else ("--" + mode,)
    rows = []

    def collect(suite, options, schema, variants, **kwargs):
        if options == flags:
            rows.extend(schema)

    field_mutation(SimpleNamespace(layouts=(), args=SimpleNamespace(dictionary=False),
                                   pair=collect))
    if len(rows) != 34 or len({row[:2] for row in rows}) != 34:
        raise Failure("expected 34 distinct field cases")
    return flags, rows


def fingerprints(args, binaries):
    hashes = {}
    for arm, name in binaries.items():
        folder = args.reference_dir if arm == REFERENCE else args.bin_dir
        for suffix in ((".exe", "") if os.name == "nt" else ("", ".exe")):
            binary = folder / (name + suffix)
            if binary.is_file():
                hashes[arm] = hashlib.sha256(binary.read_bytes()).hexdigest()
                break
        else:
            raise Failure(f"missing executable {name}")
    return hashes


def order(index, binaries=BINARIES):
    arms = tuple(binaries)
    if index == 0:
        return arms
    start = (index - 1) % 6
    step = 1 if start < 3 else -1
    return tuple(arms[(start + i * step) % 3] for i in range(3))


def samples(args, deadline):
    if args.rounds <= 0 or args.rounds % 6:
        raise Failure("rounds must be a positive multiple of six")
    if not 0 <= args.seed < 1 << 32:
        raise Failure("seed must fit an unsigned 32-bit integer")
    if args.held_write is not None and (args.mode != "basic" or args.held_write not in POLICIES):
        raise Failure("held writes require basic mode and a policy of 1, existing or batch")
    requested = getattr(args, "rust_order", "forward")
    paired = requested == "paired"
    if paired and args.rounds % 24:
        raise Failure("paired order requires a multiple of 24 measured rounds")
    scan = getattr(args, "scan", "direct")
    flexible = getattr(args, "flexible", False)
    flexible_scan = getattr(args, "flexible_scan", None)
    if flexible_scan is not None and (not flexible or flexible_scan not in FLEXIBLE_SCANS):
        raise Failure("flexible scan requires --flexible and a direct or linear policy")
    scans = {"dictionary": scan, "flexible": flexible_scan or "direct"}
    binaries = BINARIES
    if flexible:
        binaries = {REFERENCE: BINARIES[REFERENCE], "flexible": "flexible",
                    "dictionary": BINARIES["dictionary"]}
    reserve = getattr(args, "reserve", "none")
    if reserve not in RESERVATIONS:
        raise Failure("unknown reservation policy")
    allowance = getattr(args, "growth_bytes", None)
    if allowance is not None and (not 0 <= allowance <= sys.maxsize or reserve != "none"):
        raise Failure("growth bytes require a nonnegative size and no reservation")
    global_limits = getattr(args, "global_limits", False)
    if scan not in SCANS or (args.mode == "basic" and any(s != "direct" for s in scans.values())):
        raise Failure("scan options require a split mode")
    flags, schema = matrix(args.mode)
    directions = CASE_ORDERS if paired else (requested,)
    permutations = {d: case_indices(len(schema), d) for d in directions}
    stages = (("build", "update", "churn") if not flags else
              ("build", "first_edit", "second_edit", "later_edits", "scan", "reads"))
    runner = Runner(SimpleNamespace(bin_dir=args.bin_dir, reference_dir=args.reference_dir,
                                    layout=(args.layout,)), deadline)
    clean = {k: v for k, v in runner.env.items() if not k.startswith("FIELD_")}
    hashes = fingerprints(args, binaries)
    base = None
    for index in range(args.rounds + 1):
        trial = index - 1
        direction = directions[0]
        if paired and index:
            # Repeat each seed at the same arm position in four blocks of six.
            # Change direction between neighbors and rotate the starting order.
            cycle, offset = divmod(trial, 24)
            block, arm_order = divmod(offset, 6)
            trial = 6 * cycle + arm_order
            direction = directions[(block + arm_order + cycle) % 4]
        positions = permutations[direction]
        runner.args.seed = (args.seed + trial * 33533) & 0xffffffff
        outputs = {}
        for arm in order(index, binaries):
            runner.env = clean.copy()
            if arm != REFERENCE:
                if global_limits:
                    runner.env["FIELD_GLOBAL_LIMITS"] = "1"
                if direction in ("widths", "both"):
                    runner.env["FIELD_REVERSE_WIDTHS"] = "1"
                if direction in ("strides", "both"):
                    runner.env["FIELD_REVERSE_STRIDES"] = "1"
            runner.env.update(SCANS[scans.get(arm, "direct")])
            if arm == "dictionary":
                runner.env.update(RESERVATIONS[reserve])
                if allowance is not None:
                    runner.env["FIELD_GROWTH_BYTES"] = str(allowance)
                if args.held_write:
                    runner.env["FIELD_HELD_WRITE"] = args.held_write
            params = flags if arm == REFERENCE else (base, *flags, args.layout)
            runner.check_deadline()
            try:
                output = runner.run(binaries[arm], *params)
            except Failure as error:
                # The child's stderr can contain local paths.
                raise Failure(f"{arm} failed or timed out in round {index}") from error
            atom = output.atom_base()
            if base is None:
                base = atom
            if atom != base:
                raise Failure(f"{arm} changed atom base in round {index}")
            outputs[arm] = output
        checks = outputs[REFERENCE].read(schema)
        for position, (arm, output) in enumerate(outputs.items(), 1):
            if arm != REFERENCE:
                if len(output.lines) != len(schema):
                    raise Failure("incomplete property matrix")
                output.lines = [output.lines[i] for i in positions]
                runner.compare(output, schema, checks)
            for case, (line, check) in enumerate(zip(output.lines, checks, strict=True)):
                width, stride, before, after, *tail = map(int, line.split())
                yield dict(
                    round=index, warmup=int(index == 0), position=position,
                    seed=runner.args.seed, atom_base=base, mode=args.mode,
                    rust_layout=args.layout, dictionary_held_write=args.held_write or "",
                    case_position=1 + (case if arm == REFERENCE else positions[case]),
                    case_order="forward" if arm == REFERENCE else direction,
                    scan_policy=scans.get(arm, "direct"),
                    growth_bytes=allowance if arm == "dictionary" and allowance is not None else "",
                    dictionary_reservation=reserve if arm == "dictionary" else "none",
                    rust_global_limits=int(global_limits),
                    arm=arm, sha256=hashes[arm], width=width, stride=stride,
                    byte_scope=("first_private_buffers" if arm == REFERENCE
                                else "store_capacity_per_receiver_ceil"),
                    before_bytes=before, after_bytes=after,
                    **dict(zip((s + "_ns" for s in stages), tail[:len(stages)], strict=True)),
                    **dict(zip((s + "_checksum" for s in stages), check, strict=True)),
                )
    if fingerprints(args, binaries) != hashes:
        raise Failure("an executable changed during sampling")
    runner.check_deadline()


def main():
    deadline = monotonic() + DEADLINE_SECONDS
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--bin-dir", type=Path, required=True)
    parser.add_argument("--reference-dir", type=Path, required=True)
    parser.add_argument("--seed", type=int, required=True)
    parser.add_argument("--rounds", type=int, required=True, help="multiple of six, excluding warm-up")
    parser.add_argument("--mode", choices=MODES, required=True)
    parser.add_argument("--layout", choices=LAYOUTS, required=True)
    parser.add_argument("--held-write", choices=POLICIES, default=os.getenv("FIELD_HELD_WRITE"),
                        help="dictionary update policy in basic mode only, default checks each row")
    parser.add_argument("--rust-order", choices=(*CASE_ORDERS, "paired"), default="forward",
                        help="paired repeats each seed in all four orders, in multiples of 24 rounds")
    parser.add_argument("--flexible", action="store_true",
                        help="replace the shared arm with the flexible executable")
    parser.add_argument("--flexible-scan", choices=FLEXIBLE_SCANS,
                        help="scan policy for --flexible only (default direct, linear in split modes)")
    parser.add_argument("--scan", choices=tuple(SCANS), default="direct",
                        help="dictionary scan policy (default direct)")
    parser.add_argument("--reserve", choices=tuple(RESERVATIONS), default="none",
                        help="use known lengths to reserve dictionary capacity inside build")
    parser.add_argument("--growth-bytes", type=int, help="extra bytes per automatic dictionary growth")
    parser.add_argument("--global-limits", action="store_true")
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if (args.output.suffix.lower() != ".csv" or not args.output.parent.is_dir()
            or args.output.exists()):
        raise Failure("output must be a new CSV in an existing directory")
    # Exhaust all checks before opening the destination. No partial matrix on mismatch.
    rows = list(samples(args, deadline))
    with args.output.open("x", newline="", encoding="utf-8") as stream:
        writer = csv.DictWriter(stream, fieldnames=list(rows[0]))
        writer.writeheader()
        writer.writerows(rows)
    extra = f" flexible_scan={args.flexible_scan or 'direct'}" if args.flexible else ""
    print(f"mode={args.mode} rounds={args.rounds} warmup=1 rows={len(rows)}{extra}")


if __name__ == "__main__":
    try:
        main()
    except Failure as error:
        sys.exit(f"property sampling failed: {error}")
    except (OSError, UnicodeError) as error:
        sys.exit(f"property sampling failed: {type(error).__name__}")
