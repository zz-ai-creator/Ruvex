"""Serial own-property probes. Use release access_sites binaries named rust and ng."""
import argparse
from pathlib import Path
from access_sites import run
from simple_read import STABLE, DYNAMIC, verify

READ = {**STABLE, "width-4": (4, 1, 1, 0, 0, 0, 0), **DYNAMIC}
MATRIX = {
    **READ,
    "edit": (16, 1, 1, 0, 0, 64, 0),
    "edit-rotate": (16, 1, 1, 31, 0, 127, 0),
    "overwrite": (16, 1, 1, 0, 0, 0, 1),
    "write-runs": (16, 2, 10, 0, 0, 0, 1),
}
FINAL = {arm: ("rust", arm) for arm in ("plain", "plain-ic", "direct", "hint", "shape", "mono")}
FINAL.update(ng=("ng", "0"), ng1=("ng", "1"))
STAGES = {
    "fixed": ("rust", "simple-packed-handle"),
    "fixed-search": ("rust", "simple-packed-search-handle"),
    **{arm + mode: ("rust", "layers-" + arm + mode)
       for arm in ("std", "two", "four", "shared", "indexed") for mode in ("", "-ic")},
    **{arm: FINAL[arm] for arm in ("plain", "plain-ic")},
}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--pairs", type=int, default=4)
    parser.add_argument("--steps", type=int, default=262144)
    parser.add_argument("--snapshots", action="store_true",
                        help="also use frozen baseline, bridge, ordered and fair executables")
    args = parser.parse_args()
    if not 0 < args.steps <= 1 << 22 or args.pairs < 1:
        parser.error("invalid sample size")
    stages, final = STAGES.copy(), FINAL.copy()
    if args.snapshots:
        stages["fixed"] = ("baseline", "simple-packed-handle")
        for name in ("shape", "mono", "direct", "hint"):
            final["original-" + name] = ("baseline", name)
        for name in ("bridge", "ordered"):
            for mode in ("", "-ic"):
                stages[name + mode] = (name, "plain" + mode)
        for arm in ("hint", "mono"):
            final["inline-" + arm] = ("fair", arm)
    run(args.folder, stages, READ, args.pairs, args.steps, "layers")
    run(args.folder, final, MATRIX, args.pairs, args.steps, "access")
    verify(args.folder, "layers", READ, args.steps, stages)
    verify(args.folder, "access", MATRIX, args.steps, final)


if __name__ == "__main__":
    main()
