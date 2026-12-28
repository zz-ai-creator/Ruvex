"""Read-only slot experiment. Use the access_sites Rust and C executables."""
import argparse
from pathlib import Path
from access_sites import run

STABLE = {f"width-{width}": (width, 1, 1, 0, 0, 0, 0) for width in (2, 16, 127)}
DYNAMIC = {
    "rotate": (16, 1, 1, 1024, 0, 0, 0),
    "two-layouts": (16, 2, 1, 0, 0, 0, 0),
    "runs": (16, 2, 10, 0, 0, 0, 0),
    "new-key": (16, 1, 1, 1, 0, 0, 0),
    "clear": (16, 1, 1, 0, 1, 0, 0),
    "hold": (127, 8, 19, 53, 0, 0, 0),
}
ARMS = {
    **{name: ("rust", "simple-" + name) for name in (
        "search", "raw", "scalar", "packed", "numeric",
        "raw-handle", "packed-handle", "numeric-handle")},
    **{name: ("rust", name) for name in ("shape", "mono", "direct", "hint")},
    "ng": ("ng", "0"), "ng1": ("ng", "1"),
}


def verify(folder, prefix, matrix, steps, arms=ARMS):
    """Check the two different validity rules independently of the probes."""
    import csv
    with (folder / (prefix + ".csv")).open(newline="", encoding="utf-8") as source:
        rows = list(csv.DictReader(source))
    for name, (width, layouts, run_len, period, reset, edit, _) in matrix.items():
        if edit:
            continue
        last = None
        position_hits = shape_hits = prefix_hits = 0
        previous_shared = None
        for i in range(steps):
            layout = i // run_len % layouts
            key = i // period % width if period else 0
            position = (key - layout) % width
            if last and not (reset and i % reset == 0):
                position_hits += last[2] == position
                shape_hits += last[:2] == (layout, key)
            # Direct predicts only the common prefix. Diverging layouts
            # in these rotated traces are private from their first key.
            if reset and i % reset == 0:
                previous_shared = None
            if layout == 0:
                prefix_hits += previous_shared == key
                previous_shared = key
            last = layout, key, position
        for row in rows:
            if row["case"] != name:
                continue
            arm = row["arm"]
            option = arms.get(arm, ("", ""))[1]
            if option in ("mono", "1"):
                expected = shape_hits
            elif option == "hint":
                expected = prefix_hits
            elif option.endswith("-ic") or (option.startswith("simple-") and "search" not in option and option != "simple-known"):
                expected = position_hits
            else:
                expected = 0
            if int(row["hits"]) != expected:
                raise ValueError((name, arm, expected, row["hits"]))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--pairs", type=int, default=4)
    parser.add_argument("--steps", type=int, default=524288)
    parser.add_argument("--inline-control", action="store_true",
                        help="also run an independent build named inline with read_at and read_site forced inline")
    args = parser.parse_args()
    if args.pairs < 1 or not 1 <= args.steps <= 1 << 22:
        parser.error("invalid sample size")
    arms = ARMS.copy()
    if args.inline_control:
        arms.update({"inline-hint": ("inline", "hint"), "inline-mono": ("inline", "mono")})
    stable = {**arms, "known": ("rust", "simple-known")}
    run(args.folder, stable, STABLE, args.pairs, args.steps, "stable")
    run(args.folder, arms, DYNAMIC, args.pairs, args.steps, "dynamic")
    verify(args.folder, "stable", STABLE, args.steps, stable)
    verify(args.folder, "dynamic", DYNAMIC, args.steps, arms)


if __name__ == "__main__":
    main()
