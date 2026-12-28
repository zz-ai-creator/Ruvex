"""Paired native site probes. Pass a directory containing the release executables."""
import argparse
import random
from statistics import median
import subprocess
from pathlib import Path
from selection import EXE, counters, save

# width, layouts, run, key period, reset, delete/reinsert period
CASES = {
    "tiny": (2, 1, 1, 0, 0, 0),
    "small": (4, 1, 1, 0, 0, 0),
    "stable": (16, 1, 1, 0, 0, 0),
    "large": (128, 1, 1, 0, 0, 0),
    "alternate": (16, 2, 1, 0, 0, 0),
    "pairs": (16, 2, 2, 0, 0, 0),
    "runs10": (16, 2, 10, 0, 0, 0),
    "runs100": (16, 2, 100, 0, 0, 0),
    "four": (16, 4, 1, 0, 0, 0),
    "eight": (16, 8, 1, 0, 0, 0),
    "names": (16, 1, 1, 1, 0, 0),
    "flush": (16, 1, 1, 0, 1, 0),
    "clear32": (16, 1, 1, 0, 32, 0),
    "mutate": (16, 1, 1, 0, 0, 64),
    "hold-short": (13, 4, 7, 31, 0, 0),
    "hold-long": (127, 8, 19, 53, 0, 0),
}
ARMS = {
    "before-shape": ("before", "shape"), "before-direct": ("before", "direct"),
    **{k: ("rust", k) for k in (
        "zero", "discard", "shape", "mono", "poly", "heap", "heap-hint", "direct", "hint", "inline", "inline-hint")},
    "ng": ("ng", "0"), "ng1": ("ng", "1"), "ng4": ("ng", "4"),
}


def summarize(results, resources):
    """Process counters cover both passes. Elapsed time covers only the second."""
    by_case, by_arm = {}, {}
    for row in results:
        key = row["case"], row["arm"]
        by_case.setdefault(key, []).append(row)
        totals = by_arm.setdefault(row["arm"], {})
        totals[row["trial"]] = totals.get(row["trial"], 0) + row["ns"]
    cases = []
    for (name, arm), samples in sorted(by_case.items()):
        steps = samples[0]["steps"]
        cases.append(dict(case=name, arm=arm, ns=median(s["ns"] for s in samples) / steps,
                          hit_pct=100 * median(s["hits"] for s in samples) / steps,
                          retained=median(s["retained"] for s in samples), site=samples[0]["site"]))
    totals = []
    for arm, launches in sorted(by_arm.items()):
        group = [s for s in resources if s["arm"] == arm]
        counts = {key: median(s[key] for s in group) if group[0][key] is not None else None
                  for key in ("cycles", "cpu_ns", "peak")}
        totals.append(dict(arm=arm, ns=median(launches.values()), **counts))
    return cases, totals


def run(folder, arms, matrix, pairs, steps, prefix):
    results, resources = [], []
    for trial in range(2 * pairs):
        seed = (97 + trial // 2 * 179) if trial // 2 != pairs - 1 else 93719
        rng = random.Random(seed)
        jobs = list(arms.items())
        cases = list(matrix.items())
        rng.shuffle(jobs)
        rng.shuffle(cases)
        if trial % 2:
            jobs.reverse()
            cases.reverse()
        payload = "".join(" ".join(map(str, (*spec, steps))) + "\n" for _, spec in cases)
        check = {}
        for arm, (exe, option) in jobs:
            with subprocess.Popen([folder / (exe + EXE), option, str(seed)], text=True,
                                  stdin=subprocess.PIPE, stdout=subprocess.PIPE) as proc:
                output, _ = proc.communicate(payload)
                if proc.returncode:
                    raise RuntimeError((arm, trial, proc.returncode))
                cycles, cpu_ns, peak = counters(proc)
            resources.append(dict(trial=trial, arm=arm, cycles=cycles, cpu_ns=cpu_ns, peak=peak))
            for (name, spec), line in zip(cases, output.splitlines(), strict=True):
                ns, hits, retained, site, digest = map(int, line.split())
                if check.setdefault(name, digest) != digest or not 0 <= hits <= steps:
                    raise ValueError((trial, name, arm, digest, check[name]))
                if prefix == "objects" and arm in ("mono", "ng1") and not any(spec[3:6]):
                    expected = steps - (1 if spec[1] == 1 else (steps + spec[2] - 1) // spec[2])
                    if hits != expected:
                        raise ValueError((name, arm, hits, expected))
                if prefix != "objects" and arm in ("feedback", "ng-feedback"):
                    if check.setdefault(("hits", name), hits) != hits:
                        raise ValueError((name, arm, hits, "feedback disagreement"))
                results.append(dict(trial=trial, seed=seed, arm=arm, case=name, steps=steps,
                                    ns=ns, hits=hits, retained=retained, site=site, digest=digest))
        print(prefix, trial, len(results), flush=True)
    save(folder / (prefix + ".csv"), results)
    save(folder / (prefix + "-process.csv"), resources)
    summary, totals = summarize(results, resources)
    save(folder / (prefix + "-cases.csv"), summary)
    save(folder / (prefix + "-totals.csv"), totals)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--pairs", type=int, default=4)
    parser.add_argument("--steps", type=int, default=131072)
    parser.add_argument("--types", action="store_true")
    parser.add_argument("--current-only", action="store_true",
                        help="omit the independent frozen build, retaining all ordinary controls")
    args = parser.parse_args()
    if not 1 <= args.steps <= 1 << 22 or args.pairs < 1:
        parser.error("invalid sample size")
    matrix = {op + "-" + name: (*spec, write)
              for name, spec in CASES.items() for write, op in enumerate(("read", "write"))}
    if args.types:
        arms = {"before": ("before-types", "0"), "plain": ("types", "0"),
                "feedback": ("types", "1"), "ng": ("ng-types", "0"), "ng-feedback": ("ng-types", "1")}
        types = ("dense", "holes", "sparse", "map", "text", "value", "bigint")
        series = {"fixed": (0, 0), "random": (1, 0), "runs": (10, 0), "clear": (0, 1)}
        cases = {kind + "-" + name: (i, period, reset)
                 for i, kind in enumerate(types) for name, (period, reset) in series.items()}
        if args.current_only:
            del arms["before"]
        for kind in types:
            subset = {k: v for k, v in cases.items() if k.startswith(kind + "-")}
            run(args.folder, arms, subset, args.pairs, args.steps, kind)
    else:
        arms = {k: v for k, v in ARMS.items() if not args.current_only or v[0] != "before"}
        run(args.folder, arms, matrix, args.pairs, args.steps, "objects")
