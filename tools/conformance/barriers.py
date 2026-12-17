"""Attribute the first observed barrier without rerunning or rewriting any test."""
import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path
import re
from struct import unpack_from

import compare
import run

IDENT = re.compile(rb"[A-Za-z_$][A-Za-z_$0-9]*")
SPECIFIC = {
    "binding": ("let", "var", "const"),
    "function": ("function", "async", "yield", "await"),
    "class": ("class", "extends", "super"),
    "control": ("if", "else", "for", "do", "while", "switch", "case", "continue", "break", "return"),
    "exception": ("throw", "try", "catch", "finally"),
    "operators": ("new", "delete", "typeof", "void", "instanceof", "in", "this"),
    "module": ("import", "export"),
    "globals": ("NaN", "Infinity", "undefined", "globalThis"),
    "assertion": ("assert", "$ERROR", "$DONOTEVALUATE"),
}
KEYS = {w: k for k, words in SPECIFIC.items() for w in words}


def token(packet, offset):
    # The ledger records byte offsets in the exact delivered source, including
    # any strict-mode prefix. Later packet sections are separate harness files.
    length = unpack_from("<I", packet, 5)[0]
    if not 0 <= offset <= length or 9 + length > len(packet):
        raise ValueError("offset outside delivered script")
    if offset == length:
        return "end", ""
    at = 9 + offset
    first = packet[at]
    if first >= 128:
        return "unicode", ""
    found = IDENT.match(packet, at, 9 + length)
    if found:
        name = found[0].decode("ascii")
        return KEYS.get(name, "identifier"), name
    if ord("0") <= first <= ord("9"):
        return "digit", ""
    return "punctuation", chr(first)


def harness_name(case, packet, index):
    # For a failed helper compilation the host reports its ordinal, not
    # an offset into the test text. Keep these coordinates disjoint.
    count = unpack_from("<I", packet, 1)[0]
    if count != len(case["harness"]) or not 0 <= index < count:
        raise ValueError("unexpected harness index or count")
    return case["harness"][index]


def analyze(archive, inventory, ledger_dir):
    outcomes, statuses = compare.load(ledger_dir)
    with (ledger_dir / "ledger.jsonl").open(encoding="utf8") as f:
        ledger = {(row["path"], row["mode"]): row for row in map(json.loads, f)}
    by_group = defaultdict(Counter)
    blockers = defaultdict(Counter)
    symbols = defaultdict(Counter)
    compile_tokens = defaultdict(Counter)
    harness_files = defaultdict(Counter)
    for case, mode, packet in run.sources(archive, inventory):
        key = case["path"], mode
        if key not in ledger:
            raise ValueError("case inventory changed")
        entry = ledger.pop(key)
        status = statuses[key]
        if (any(case[k] != entry[k] for k in ("phase", "error", "scope"))
                or run.classify(case, status) != outcomes[key]):
            raise ValueError("ledger contradicts pinned metadata")
        groups = ["all", case["scope"]]
        if "BigInt" in case["features"]:
            groups.append("BigInt")
        if status == "unsupported-syntax":
            category, symbol = token(packet, entry["offset"])
            for group in groups:
                blockers[group][category] += 1
                if symbol:
                    symbols[group][symbol] += 1
        elif status == "unsupported-compile":
            category, symbol = token(packet, entry["offset"])
            for group in groups:
                compile_tokens[group][symbol or "<" + category + ">"] += 1
        elif status == "unsupported-harness":
            helper = harness_name(case, packet, entry["offset"])
            for group in groups:
                harness_files[group][helper] += 1
        for group in groups:
            by_group[group][status] += 1
    if ledger:
        raise ValueError("unexpected ledger entries")
    return {k: {"total": sum(entries.values()), "status": dict(entries),
                "compile_starts": compile_tokens[k].most_common(20),
                "harness": dict(harness_files[k]),
                "syntax": dict(blockers[k]), "common_starts": symbols[k].most_common(20)}
            for k, entries in by_group.items()}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("archive", "inventory", "ledger"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    print(json.dumps(analyze(args.archive, args.inventory, args.ledger), indent=2, sort_keys=True))
