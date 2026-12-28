"""Compare dispatch configurations on identical workloads and normal fuel."""
import argparse
import json
import os
from pathlib import Path
from statistics import median

import engine_matrix
import engine_report
import op_baseline
import op_build
import op_identity


def measure(output, suite, reverse=False):
    root = op_build.prepare.ROOT
    suffix = ".exe" if os.name == "nt" else ""
    binaries = [root / "target" / sub / "release" / ("measure-ruvex"+suffix)
                for sub in ("unfused", "")]
    directory = op_build.prepare.OUT / "ruvex"
    builds = [op_identity.build_records([p])[0] for p in binaries]
    for i, record in enumerate(builds):
        if record["build"] != op_build.fingerprint(directory, "ruvex", i == 0):
            raise ValueError("rebuild both adapters from the current inputs")
    cases = op_baseline.workloads(suite)
    output.mkdir(parents=True, exist_ok=False)
    paths = [output / (name+suffix) for name in ("unfused", "default")]
    for src, dst, record in zip(binaries, paths, builds):
        data = src.read_bytes()
        if op_identity.digest(data) != record["binary"]:
            raise ValueError("binary changed")
        dst.write_bytes(data)
        dst.chmod(0o700)
    env = op_identity.environment()
    folders = []
    for first in range(0, 16, 2):
        folder = output / f"trials-{first:02}"
        engine_matrix.run_trials(folder, paths[::-1] if reverse else paths, cases, list(cases), first, first+2)
        if env != op_identity.environment() or any(
                op_identity.digest(p.read_bytes()) != r["binary"] for p,r in zip(paths,builds)):
            raise ValueError("environment changed")
        folders.append(folder)
    rows = engine_report.summarize(Path(), folders, paired=("unfused", "default"),
                                   operation_suite=((k,*v) for k,v in cases.items()))
    pairs = [row["paired"] for row in rows.values()]
    return dict(suite=op_baseline.SUITES[suite][0], builds=builds, environment=env,
                reverse=reverse, trials=16, cases=len(pairs), default_over_unfused=median(p["ratio"] for p in pairs),
                wins=sum(p["ratio"] < 1 and p["faster"] >= 12 for p in pairs),
                regressions=sum(p["ratio"] > 1.05 and p["slower"] >= 12 for p in pairs))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--suite", choices=op_baseline.SUITES, required=True)
    parser.add_argument("--reverse", action="store_true")
    args = parser.parse_args()
    data = json.dumps(measure(args.output, args.suite, args.reverse), indent=2, allow_nan=False)
    (args.output / "summary.json").write_text(data, encoding="ascii")
    print(data)
