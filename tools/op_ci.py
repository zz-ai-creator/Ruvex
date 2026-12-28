"""Fixed-suite CI transport. Only normalized timings leave a measurement runner."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
from statistics import median

import engine_matrix
import engine_report
import op_baseline as ops
import op_topology

ROLES = ops.ROLES[:4]
NAMES = ["measure-" + role.replace("-", "_") for role in ROLES]
SHARDS = 8


def groups():
    return op_topology.partition(list(ops.workloads()), SHARDS)


def binaries(directory):
    paths = [directory / (name + (".exe" if os.name == "nt" else "")) for name in NAMES]
    if any(not p.is_file() or p.is_symlink() for p in paths):
        raise ValueError("missing or linked executable")
    return paths


def fingerprint(paths):
    hashes = [hashlib.sha256(p.read_bytes()).hexdigest() for p in paths]
    if len(set(hashes)) != len(ROLES):
        raise ValueError("duplicate executable")
    return hashlib.sha256("".join(hashes).encode()).hexdigest()


def header(run, build, index, trials):
    if (not re.fullmatch("[0-9]{1,24}", run) or not re.fullmatch("[0-9a-f]{64}", build)
            or type(index) is not int or index not in range(SHARDS) or trials not in (8, 16)):
        raise ValueError("invalid CI identity")
    return dict(run=run, binaries=build, shard=index, trials=trials, suite=ops.SUITE)


def collect(directory, names, paths, trials):
    cases = ops.workloads()
    values = {name: {role: [] for role in ROLES} for name in names}
    hashes = {p.stem: hashlib.sha256(p.read_bytes()).hexdigest() for p in paths}
    for first in range(0, trials, 2):
        folder = directory / f"batch-{first}"
        engine_matrix.run_trials(folder, paths, cases, names, first, first+2)
        if engine_report.read_hosts(folder / "hosts.json") != hashes:
            raise ValueError("binary changed")
        for name in names:
            if (folder / (name + ".js")).read_bytes() != cases[name][0].encode():
                raise ValueError("case changed")
        order = [(t, names[(t+i) % len(names)], (t+j) % len(paths))
                 for t in range(first, first+2) for i in range(len(names)) for j in range(len(paths))]
        with (folder / "runs.jsonl").open("rb") as source:
            for row, (trial, case, slot) in zip(map(engine_report.read_row, source), order, strict=True):
                if (row["case"], row["trial"], row["engine"]) != (case, trial, paths[slot].stem):
                    raise ValueError("invalid trial assignment")
                values[case][ROLES[slot]].append(row["ns"])
    return values


def validate(data, expected):
    if (not isinstance(data, dict) or set(data) != {*expected, "values"}
            or any(type(data[k]) is not type(v) or data[k] != v for k, v in expected.items())):
        raise ValueError("inconsistent shard")
    cases = data["values"]
    if not isinstance(cases, dict) or set(cases) != set(groups()[expected["shard"]]):
        raise ValueError("case membership mismatch")
    for row in cases.values():
        if not isinstance(row, dict) or set(row) != set(ROLES):
            raise ValueError("invalid adapter roles")
        for ns in row.values():
            if (not isinstance(ns, list) or len(ns) != expected["trials"]
                    or not all(type(x) in (int, float) and 0 < x < 2**64 for x in ns)):
                raise ValueError("invalid timing series")
    return cases


def merge(root, run, build, trials):
    files = {f"part-{i}.json" for i in range(SHARDS)}
    if root.is_symlink() or {p.name for p in root.iterdir()} != files:
        raise ValueError("incomplete or unexpected shards")
    cases = {}
    for i in range(SHARDS):
        path = root / f"part-{i}.json"
        if path.is_symlink() or not path.is_file() or path.stat().st_size > 131072:
            raise ValueError("invalid shard file")
        data = json.loads(path.read_bytes(), object_pairs_hook=engine_report.unique_object)
        rows = validate(data, header(run, build, i, trials))
        if cases.keys() & rows.keys():
            raise ValueError("duplicate case")
        cases.update(rows)
    if cases.keys() != ops.workloads().keys():
        raise ValueError("incomplete workload")
    scores = {}
    for role in ROLES[1:]:
        ratios = {}
        wins = 0
        for name, row in cases.items():
            if name.startswith("control-"):
                continue
            pairs = [x/y for x, y in zip(row["ruvex"], row[role], strict=True)]
            ratios[name] = median(pairs)
            if trials == 16 and ratios[name] < 1 and sum(x < 1 for x in pairs) >= 12:
                wins += 1
        scores[role] = dict(median_ratio=median(ratios.values()), total=len(ratios),
                            stable_wins=wins if trials == 16 else None)
    return dict(suite=ops.SUITE, trials=trials, scores=scores)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["fingerprint", "run", "merge"])
    parser.add_argument("--bin", type=Path, default=Path("target/release"))
    parser.add_argument("--parts", type=Path, default=Path("target/parts"))
    parser.add_argument("--build")
    parser.add_argument("--run")
    parser.add_argument("--index", type=int)
    parser.add_argument("--trials", type=int, choices=(8, 16), default=16)
    args = parser.parse_args()
    if args.action == "merge":
        result = merge(args.parts, args.run, args.build, args.trials)
        print(json.dumps(result, indent=2, allow_nan=False))
        return
    paths = binaries(args.bin)
    build = fingerprint(paths)
    if args.action == "fingerprint":
        print(build)
        return
    if build != args.build:
        raise ValueError("unexpected artifact")
    info = header(args.run, build, args.index, args.trials)
    directory = args.parts.parent / f"raw-{args.index}"
    values = collect(directory, groups()[args.index], paths, args.trials)
    data = dict(info, values=values)
    validate(data, info)
    if fingerprint(paths) != build:
        raise ValueError("artifact changed")
    args.parts.mkdir(exist_ok=True, parents=True)
    if args.parts.is_symlink():
        raise ValueError("linked output directory")
    with (args.parts / f"part-{args.index}.json").open("x") as out:
        json.dump(data, out, allow_nan=False)


if __name__ == "__main__":
    main()
