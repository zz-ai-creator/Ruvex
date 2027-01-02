"""Compare paired clock profiles, preserving failures and validating coverage."""

import json
import sys
from pathlib import Path

from run import cases


def load(path, flags):
    rows = {}
    for row in map(json.loads, Path(path).read_text().splitlines()):
        name = row["case"]
        if name in rows or row["flags"] != flags:
            raise ValueError(f"unexpected record {name}")
        if row["work_initial"] - row["work_left"] != row["integer_work"]:
            raise ValueError(f"invalid work balance {name}")
        rows[name] = row
    return rows


def compare(left, right):
    a = load(left, ["--restart"])
    b = load(right, ["--clock", "--restart"])
    expected = {
        key for mode in ("array", "kernel", "once") for key, _, _ in cases(mode, False)
    }
    if set(a) != expected or set(b) != expected:
        raise ValueError("incomplete profiles")
    if len({row["sha256"] for row in [*a.values(), *b.values()]}) != 1:
        raise ValueError("mixed binaries")
    fields = [
        "case",
        "outcome",
        "fuel",
        "allocations",
        "peak_bytes",
        "work_left",
        "restart_work",
        "restart_outcome",
        "restart_work_left",
    ]
    print(*fields, "clock_outcome", "clock_fuel", sep="\t")
    for name, r in a.items():
        print(
            *(r.get(k, "-") for k in fields),
            b[name]["outcome"],
            b[name]["fuel"],
            sep="\t",
        )


if __name__ == "__main__":
    compare(*sys.argv[1:])
