"""Serial diagnostic for scheduling sensitivity, excluded from ranking."""
import argparse
from pathlib import Path
from statistics import median
import json
import time

import engine_matrix
import engine_report
import op_baseline
import op_identity
import op_topology


def compare(output, paths, names, cpu, reference):
    import psutil

    process = psutil.Process()
    original = process.cpu_affinity()
    if len(original) <= 1 or cpu not in op_topology.available():
        raise ValueError("need a verified physical core and a wider process mask")
    if len(paths) != 2 or paths[0].stem == paths[1].stem:
        raise ValueError("expected distinct candidate and reference adapters")
    cases = op_baseline.workloads()
    if not names or len(set(names)) != len(names) or not set(names) <= cases.keys():
        raise ValueError("invalid workloads")
    output.mkdir(parents=True, exist_ok=False)
    folders = {"default": [], "pinned": []}
    times = {}
    try:
        for first in range(0, 16, 2):
            modes = list(folders)
            if first % 8 in (2, 4):
                modes.reverse()
            for mode in modes:
                mask = original if mode == "default" else [cpu]
                process.cpu_affinity(mask)
                if sorted(process.cpu_affinity()) != sorted(mask):
                    raise RuntimeError("affinity assignment failed")
                folder = output / f"{mode}-{first}"
                start = time.monotonic()
                engine_matrix.run_trials(folder, paths, cases, names, first, first+2)
                times[mode] = times.get(mode, 0.) + time.monotonic() - start
                folders[mode].append(folder)
    finally:
        process.cpu_affinity(original)
    return summarize(output, paths, names, cpu, reference, folders, times)


def summarize(output, paths, names, cpu, reference, folders, times):
    hashes = op_identity.build_records(paths, ("ruvex", reference))
    result = dict(seconds=times, cpu=cpu, engines=hashes, cases={})
    for mode, batches in folders.items():
        captured = []
        report = engine_report.summarize(Path(), batches, candidate=paths[0].stem, typed=True,
                                         cases=names, capture=captured)
        if any(list(hosts.values()) != [r["binary"] for r in hashes] for hosts, _, _ in captured):
            raise ValueError("adapter changed")
        for case, stats in report.items():
            result["cases"].setdefault(case, {})[mode] = dict(
                candidate_ns=stats[paths[0].stem]["ns"], reference_ns=stats[paths[1].stem]["ns"],
                ratio=stats["comparisons"][paths[1].stem]["ratio"])
    with (output / "sensitivity.json").open("x") as file:
        json.dump(result, file, indent=2, allow_nan=False)
    return {mode: median(pair[mode]["ratio"] for pair in result["cases"].values())
            for mode in folders}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("adapters", nargs=2, type=Path)
    parser.add_argument("--reference", choices=op_identity.ROLES[1:4], required=True)
    parser.add_argument("--cpu", type=int, required=True)
    parser.add_argument("--cases", nargs="+", required=True)
    args = parser.parse_args()
    print(compare(args.output, args.adapters, args.cases, args.cpu, args.reference))
