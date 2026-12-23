"""Run or verify the fixed JavaScript operation scorecard."""
import argparse
import hashlib
import json
from pathlib import Path

import engine_matrix
import engine_report
from engine_types import TRIPS, typed_operations

SUITE = "66c0a2147350fb0b40c329439fa7fcfdcdbd2bb3e6a13659fc4e9d4ad8be387f"
ROLES = ("ruvex", "quickjs-ng", "boa", "v8", "before")


def workloads():
    rows = list(typed_operations())
    digest = hashlib.sha256(json.dumps(rows, separators=(",", ":")).encode()).hexdigest()
    if digest != SUITE:
        raise ValueError("operation suite changed; establish a new baseline")
    return {name: (source, answer) for name, source, answer in rows}


def verify(folders, adapters):
    names = list(workloads())
    if len(adapters) not in (4, 5) or len(set(adapters)) != len(adapters):
        raise ValueError("expected distinct adapters for each role")
    data = engine_report.summarize(Path(), folders, candidate=adapters[0], typed=True)
    for folder in folders:
        hosts = json.loads((folder / "hosts.json").read_bytes())
        if list(hosts) != adapters:
            raise ValueError("adapter order changed")
        rows = [json.loads(line) for line in (folder / "runs.jsonl").read_bytes().splitlines()]
        actual = [(r["trial"], r["case"], r["engine"]) for r in rows]
        expected = []
        for i in sorted({r["trial"] for r in rows}):
            j = i % len(adapters)
            expected.extend((i, n, a) for n in names[i:] + names[:i]
                            for a in adapters[j:] + adapters[:j])
        if not actual or actual != expected:
            raise ValueError("incomplete or out-of-order rotation")
    scored = {k: v for k, v in data.items() if not k.startswith("control-")}
    summary = dict(engine_report.scorecard(scored))
    regressions = None
    if len(adapters) == 5:
        regressions = []
        for name, row in data.items():
            pair = row["comparisons"][adapters[-1]]
            if pair["ratio"] > 1.05 and pair["slower"] >= 12:
                regressions.append(name)
    return dict(suite=SUITE, roles=dict(zip(ROLES, adapters)), hashes=hosts,
                iterations=TRIPS, trials=16, unit="ns/script", scorecard=summary,
                regressions=regressions, cases=data)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("adapters", nargs="+", help="Ruvex QuickJS-NG Boa V8 [before]")
    parser.add_argument("--verify", nargs="+", type=Path, help="verify existing trial directories using adapter stems")
    args = parser.parse_args()
    if len(args.adapters) not in (4, 5):
        parser.error("expected four engines and optionally a previous build")
    if args.verify:
        report = verify(args.verify, args.adapters)
    else:
        paths = [Path(p).resolve(strict=True) for p in args.adapters]
        stems = [p.stem for p in paths]
        if len(set(stems)) != len(paths):
            parser.error("use distinct adapter stems")
        cases = workloads()
        args.output.mkdir(parents=True, exist_ok=False)
        folders = []
        for i in range(0, 16, 2):
            folder = args.output / f"trials-{i:02}"
            engine_matrix.run_trials(folder, paths, cases, list(cases), i, i + 2)
            folders.append(folder)
        report = verify(folders, stems)
    args.output.mkdir(parents=True, exist_ok=True)
    with (args.output / "summary.json").open("x", encoding="utf8") as out:
        json.dump(report, out, indent=2)
    print(json.dumps(report["scorecard"], indent=2))


if __name__ == "__main__":
    main()
