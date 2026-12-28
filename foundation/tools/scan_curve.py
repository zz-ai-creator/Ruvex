"""Measure the cost of rebuilding an ordered dictionary scan over 32 visits."""

import argparse
import csv
import hashlib
from types import SimpleNamespace
from layout_check import binary
from pathlib import Path
from statistics import median
from time import monotonic

from differential import DEADLINE_SECONDS, Failure, LAYOUTS, Runner
from property_samples import matrix, SCANS

PASSES = (1, 2, 4, 8, 16, 32)
ARMS = ("ng", "direct", *PASSES)


def order(i):
    offset = i % len(ARMS)
    arms = ARMS[offset:] + ARMS[:offset]
    return arms[::-1] if (i // len(ARMS)) % 2 else arms


def crossover(ratios):
    """First measured reuse count beating the control at all higher counts."""
    result = None
    for count in reversed(PASSES):
        if ratios[count] >= 1:
            break
        result = count
    return result


def run(args):
    layout = args.layout
    r = Runner(SimpleNamespace(**{**vars(args), "layout": (layout,)}), monotonic() + min(255, DEADLINE_SECONDS))
    flags, schema = matrix("split-delete")
    clean = {k: v for k, v in r.env.items() if not k.startswith("FIELD_")}
    r.env = clean.copy()
    base = r.run("ruvex-field-mutation", *flags).atom_base()
    seed = args.seed
    samples = []
    for i in range(-1, 16):
        r.args.seed = (seed + 33533 * i) & 0xffffffff
        data = {}
        for arm in order(i):
            r.env = clean.copy()
            if arm == "ng":
                output = r.run("ruvex-field-mutation", *flags)
            else:
                r.env["FIELD_GLOBAL_LIMITS"] = "1"
                if arm != "direct":
                    r.env.update(SCANS[f"{args.policy}-{arm}"])
                output = r.run("dictionary", base, *flags, layout)
            if output.atom_base() != base:
                raise Failure("atom base changed")
            data[arm] = output
        expected = data["ng"].read(schema)
        for arm in ARMS[1:]:
            r.compare(data[arm], schema, expected)
        for j, case in enumerate(schema):
            times = [int(data[arm].lines[j].split()[8]) for arm in ARMS]
            if min(times) <= 0:
                raise Failure("insufficient timer resolution")
            samples.append((i, r.args.seed, layout, args.policy, *case[:2], expected[j][4], *times))
    return samples


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--layout", choices=LAYOUTS, required=True)
    parser.add_argument("--policy", choices=("reuse", "fresh", "keys-reuse", "keys-fresh"), default="reuse")
    parser.add_argument("--bin-dir", type=Path, required=True)
    parser.add_argument("--reference-dir", type=Path, required=True)
    parser.add_argument("--seed", type=int, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if not 0 <= args.seed < 2**32 or args.output.exists() or args.output.suffix != ".csv":
        parser.error("supply a u32 seed and a new CSV path")
    def hashes():
        return tuple(hashlib.sha256(Path(binary(folder, name)).read_bytes()).hexdigest()
                     for folder, name in ((args.bin_dir, "dictionary"),
                                          (args.reference_dir, "ruvex-field-mutation")))

    fingerprints = hashes()
    rows = run(args)
    if hashes() != fingerprints:
        raise Failure("binary changed while sampling")
    with args.output.open("x", newline="", encoding="utf-8") as stream:
        writer = csv.writer(stream)
        writer.writerow(("round", "seed", "layout", "policy", "width", "stride", "scan_checksum",
                         *(f"{arm}_ns" for arm in ARMS), "dictionary_sha256", "ng_sha256"))
        writer.writerows((*row, *fingerprints) for row in rows)
    print("width,stride,reference,crossover," + ",".join(map(str, PASSES)))
    for width, stride in sorted({row[4:6] for row in rows}):
        times = [dict(zip(ARMS, row[7:], strict=True)) for row in rows
                 if row[0] >= 0 and row[4:6] == (width, stride)]
        for control in ARMS[:2]:
            ratios = {p: median(t[p] / t[control] for t in times) for p in PASSES}
            print(width, stride, control, crossover(ratios) or "none", *ratios.values(), sep=",")


if __name__ == "__main__":
    main()
