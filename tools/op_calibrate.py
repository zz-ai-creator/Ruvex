"""Measure isolated and concurrent paired ratios without granting pass credits."""
import argparse
from concurrent.futures import ProcessPoolExecutor
import json
import math
import multiprocessing
from pathlib import Path
from statistics import median
import time

import engine_matrix
import engine_report
import op_baseline
import op_identity
import op_topology

PROBES = ("number-add", "array-stack", "object-read", "string-code")


def worker(folder, paths, cpu, case, first, stop, gate):
    import psutil
    process = psutil.Process()
    process.cpu_affinity([cpu])
    if process.cpu_affinity() != [cpu]:
        raise RuntimeError("cannot pin worker")
    token = op_identity.start(paths, op_baseline.SUITE)
    gate.wait(timeout=30)
    begin = time.monotonic_ns()
    engine_matrix.run_trials(folder, paths, op_baseline.workloads(), [case], first, stop)
    end = time.monotonic_ns()
    op_identity.finish(folder, token, paths)
    return begin, end, token["engines"]


def evaluate(serial, concurrent):
    if len(serial) != len(concurrent) or len(serial) != 16:
        raise ValueError("incomplete calibration")
    if not all(math.isfinite(x) and x > 0 for values in (serial, concurrent) for x in values):
        raise ValueError("invalid paired ratio")
    centers = [median(group) for group in (serial, concurrent)]
    deviations = [[abs(x / center - 1) for x in group]
                  for group, center in zip((serial, concurrent), centers)]
    drift = abs(centers[1] / centers[0] - 1)
    dispersion = max(map(median, deviations))
    outliers = max(sum(x > 0.15 for x in group)/len(group) for group in deviations)
    stable = drift <= .03 and dispersion <= .05 and outliers <= .10
    return dict(drift=drift, dispersion=dispersion, outliers=outliers, stable=stable)


def choose(reports):
    expected = {case + "/" + role for case in PROBES for role in op_identity.ROLES[1:4]}
    eligible = {1: 1.}
    for width, report in reports.items():
        if (width in (2, 4) and math.isfinite(report["speedup"]) and report["speedup"] > 1
                and report["metrics"].keys() == expected
                and all(item["stable"] for item in report["metrics"].values())):
            eligible[width] = report["speedup"]
    return max(eligible, key=eligible.get)


def group_plan(reports, durations, probes=PROBES):
    """Minimize elapsed time using only measured groups, never a subset of a cohort."""
    if len(set(probes)) != len(probes) or not probes:
        raise ValueError("invalid probes")
    best = {len(probes): (0., [])}
    for pos in reversed(range(len(probes))):
        options = []
        for width in (1, 2, 4):
            if pos % width or pos + width > len(probes):
                continue
            group = probes[pos:pos+width]
            seconds = durations.get(group)
            if seconds is None or not math.isfinite(seconds) or seconds <= 0:
                if width == 1:
                    raise ValueError("missing serial timing")
                continue
            if width > 1:
                metrics = reports.get(width, {}).get("metrics", {})
                if not all(metrics.get(case + "/" + role, {}).get("stable") is True
                           for case in group for role in op_identity.ROLES[1:4]):
                    continue
            cost, tail = best[pos + width]
            options.append((seconds + cost, [group] + tail))
        best[pos] = min(options, key=lambda item: item[0])
    return best[0]


def run_group(pool, manager, root, paths, mapping, engines, group, first, stop):
    gate = manager.Barrier(len(group))
    tasks = {}
    for case in group:
        folder = root / f"w{len(group)}-{first}-{case}"
        tasks[folder] = pool.submit(worker, folder, paths, mapping[case],
                                    case, first, stop, gate)
    spans = [task.result() for task in tasks.values()]
    if any(build != engines for _, _, build in spans):
        raise ValueError("adapter changed")
    if max(a for a, _, _ in spans) >= min(b for _, b, _ in spans):
        raise ValueError("no worker overlap")
    elapsed = (max(b for _, b, _ in spans) - min(a for a, _, _ in spans)) / 1e9
    values = {}
    names = [p.stem for p in paths]
    for folder, case in zip(tasks, group, strict=True):
        expected = [(trial, name) for trial in range(first, stop)
                    for name in names[trial % len(names):] + names[:trial % len(names)]]
        hosts = engine_report.read_hosts(folder / "hosts.json")
        if list(hosts) != names or list(hosts.values()) != [item["binary"] for item in engines]:
            raise ValueError("unexpected adapter order or identity")
        if (folder / (case + ".js")).read_bytes() != op_baseline.workloads()[case][0].encode():
            raise ValueError("probe source changed")
        content = (folder / "runs.jsonl").read_bytes()
        receipt = op_identity.validate([folder], [(hosts, [], op_identity.digest(content))], op_baseline.SUITE)
        if not receipt or receipt["engines"] != engines:
            raise ValueError("unverified worker receipt")
        for line, (trial, name) in zip(content.splitlines(), expected, strict=True):
            row = engine_report.read_row(line)
            if (row["case"], row["trial"], row["engine"]) != (case, trial, name):
                raise ValueError("unexpected calibration record")
            values[case, name, trial] = row["ns"]
    return elapsed, values


def calibrate(root, paths):
    cores = op_topology.available()
    if len(cores) < 4:
        raise RuntimeError("insufficient verified cores; retain serial execution")
    if len(paths) != 4 or len({p.stem for p in paths}) != 4:
        raise ValueError("expected four distinct adapters")
    engines = op_identity.build_records(paths)
    if any(not item["build"] for item in engines) or len({e["binary"] for e in engines}) != 4:
        raise ValueError("distinct builds with receipts required")
    root.mkdir(parents=True, exist_ok=False)
    machine = op_identity.environment()
    mapping = dict(zip(PROBES, cores[-4:]))
    costs = {1: 0., 2: 0., 4: 0.}
    durations = {}
    rows = {}
    ctx = multiprocessing.get_context("spawn")
    with ctx.Manager() as manager, ProcessPoolExecutor(4, mp_context=ctx) as pool:
        for first in range(0, 16, 4):
            widths = (1, 2, 4) if first in (0, 12) else (4, 2, 1)
            for width in widths:
                for pos in range(0, len(PROBES), width):
                    group = PROBES[pos:pos+width]
                    elapsed, values = run_group(pool, manager, root, paths, mapping, engines,
                                                group, first, first+4)
                    costs[width] += elapsed
                    durations[group] = durations.get(group, 0.) + elapsed
                    for key, value in values.items():
                        rows[width, *key] = value
    if machine != op_identity.environment() or len(rows) != 3*4*4*16:
        raise ValueError("incomplete or unstable measurement environment")
    reports = {}
    for width in (2, 4):
        metrics = {}
        for case in PROBES:
            for other, role in zip(paths[1:], op_identity.ROLES[1:4]):
                ratios = [[rows[w, case, paths[0].stem, i] / rows[w, case, other.stem, i]
                           for i in range(16)] for w in (1, width)]
                metrics[case + "/" + role] = evaluate(*ratios)
        reports[width] = dict(speedup=costs[1]/costs[width], metrics=metrics)
    predicted, groups = group_plan(reports, durations)
    result = dict(groups=groups, predicted=predicted,
                  timings=[dict(cases=k, seconds=v) for k, v in durations.items()],
                  trials=16, protocol=op_identity.PROTOCOL, environment=machine, engines=engines, cores=mapping, suite=op_baseline.SUITE,
                  costs=costs, candidates=reports, selected=choose(reports))
    with (root / "calibration.json").open("x") as output:
        json.dump(result, output, indent=2, allow_nan=False)
    return result


def verify_plan(root, paths, calibration):
    """Repeat the proposed assignment against a fresh serial control."""
    engines = op_identity.build_records(paths)
    machine = op_identity.environment()
    mapping = dict(zip(PROBES, op_topology.available()[-4:]))
    if (calibration["trials"] != 16 or calibration["protocol"] != op_identity.PROTOCOL
            or calibration["environment"] != machine or calibration["engines"] != engines
            or calibration["cores"] != mapping or calibration["suite"] != op_baseline.SUITE):
        raise ValueError("expired calibration")
    proposals = [tuple(group) for group in calibration["groups"]]
    if tuple(case for group in proposals for case in group) != PROBES:
        raise ValueError("invalid probe assignment")
    serial = [(case,) for case in PROBES]
    if proposals == serial:
        return dict(groups=serial, status="serial-only")
    root.mkdir(parents=True, exist_ok=False)
    durations = {}
    samples = {}
    ctx = multiprocessing.get_context("spawn")
    with ctx.Manager() as manager, ProcessPoolExecutor(4, mp_context=ctx) as pool:
        for first in range(0, 16, 4):
            modes = ("serial", "candidate") if first in (4, 8) else ("candidate", "serial")
            for mode in modes:
                for group in (serial if mode == "serial" else proposals):
                    elapsed, batch = run_group(pool, manager, root / mode, paths, mapping,
                                               engines, group, first, first+4)
                    key = mode, group
                    durations[key] = durations.get(key, 0.) + elapsed
                    for key, value in batch.items():
                        samples[mode, *key] = value
    if machine != op_identity.environment():
        raise ValueError("environment changed during verification")
    metrics = {}
    accepted = []
    for group in proposals:
        stable = durations["candidate", group] < sum(durations["serial", (c,)] for c in group)
        for case in group:
            for other, role in zip(paths[1:], op_identity.ROLES[1:4], strict=True):
                pair = evaluate(*[[samples[m, case, paths[0].stem, i] / samples[m, case, other.stem, i]
                                   for i in range(16)] for m in ("serial", "candidate")])
                metrics[case + "/" + role] = pair
                stable &= pair["stable"]
        accepted.extend([group] if stable else [(case,) for case in group])
    times = {mode: sum(v for (m, _), v in durations.items() if m == mode)
             for mode in ("serial", "candidate")}
    result = dict(groups=accepted, proposed=proposals, seconds=times, metrics=metrics,
                  status="verified" if any(len(g) > 1 for g in accepted) else "serial-only")
    with (root / "verification.json").open("x") as output:
        json.dump(result, output, indent=2, allow_nan=False)
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("adapters", nargs=4, type=Path)
    args = parser.parse_args()
    result = calibrate(args.output, [p.resolve(strict=True) for p in args.adapters])
    print(result["costs"], result["selected"])
    print(verify_plan(args.output / "verification", [p.resolve(strict=True) for p in args.adapters], result)["groups"])
