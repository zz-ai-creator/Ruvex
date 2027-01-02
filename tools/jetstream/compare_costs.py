"""Compare the same bounded workload on two instrumented builds."""

import sys

from compare_profiles import load
from run import cases


def compare(parent, candidate):
    before, after = (load(path, ["--restart"]) for path in (parent, candidate))
    names = [
        k for mode in ("array", "kernel", "once") for k, _, _ in cases(mode, False)
    ]
    if set(before) != set(names) or set(after) != set(names):
        raise ValueError("incomplete profiles")
    measures = ("allocations", "peak_bytes", "requested_bytes", "collections")
    fixed = (
        "mode",
        "outcome",
        "fuel",
        "work_initial",
        "work_left",
        "restart_work",
        "restart_outcome",
        "restart_work_left",
    )
    print(
        "case",
        "outcome",
        "fuel",
        "changed",
        *(f"{key}_{build}" for key in measures for build in ("parent", "candidate")),
        sep="\t",
    )
    for name in names:
        a, b = before[name], after[name]
        changed = [key for key in fixed if a.get(key) != b.get(key)]
        if any(
            a.get(key) != b.get(key)
            for key in a.keys() | b.keys()
            if key.startswith("op.")
        ):
            changed.append("dispatch")
        print(
            name,
            b["outcome"],
            b["fuel"],
            ",".join(changed) or "-",
            *(r[key] for key in measures for r in (a, b)),
            sep="\t",
        )


if __name__ == "__main__":
    compare(*sys.argv[1:])
