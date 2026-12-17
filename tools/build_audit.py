"""Check a complete build sweep against the current file selector."""
import argparse
from collections import Counter
import json
from pathlib import Path
from statistics import median
from tempfile import TemporaryDirectory

import build_probe
import build_report
import workspace as ws


def audit(directories):
    info, groups = build_report.series(directories)
    if info.get("package") or info.get("action") != "build":
        raise ValueError("expected a workspace build sweep")
    data = ws.metadata()
    graph = ws.validate(data)
    expected = {(edit, scope)
                for edit, scopes in build_probe.matrix(graph, True, None).items()
                for scope in scopes}
    if set(groups) != expected:
        raise ValueError("incomplete shipping graph")
    with TemporaryDirectory() as directory:
        source = build_probe.stage(Path(directory))
    if info["source_sha256"] != source:
        raise ValueError("source differs from measured inputs")
    return verify(directories, data, graph, groups, source)


def verify(directories, data, graph, groups, source):
    plans = {}
    for name, folder in ws.DIRS.items():
        path = folder + ("/src/main.rs" if name == "cli" else "/src/lib.rs")
        plan = ws.impact(data, graph, [path])
        if plan["local_rebuild"] != [name]:
            raise ValueError(f"unexpected local selection for {path}")
        plans[name] = plan["workspace_rebuild"]
    scopes = {"default": ws.closure(graph, ws.DEFAULT), "front": ws.closure(graph, {"syntax"}),
              "whole": set(graph)}
    checked = Counter()
    for directory in directories:
        with (directory / "builds.jsonl").open(encoding="utf8") as log:
            for line in log:
                row = json.loads(line)
                edit, scope = row["edit"], row["scope"]
                if edit in ("fresh", "unchanged"):
                    changed = set(graph) if edit == "fresh" else set()
                else:
                    changed = set(plans[edit])
                expected = sorted(scopes[scope] & changed)
                if row["dirty"] != expected or row["rustc"] != len(expected):
                    raise ValueError(f"unexpected rebuild for {edit}/{scope} at round {row['round']}")
                checked[scope] += 1
    packages = {key: dict(rebuilt=plans[key],
                          workspace_ms=round(median(groups[key, "whole"].values()), 2))
                for key in sorted(graph)}
    return dict(source=source, checked=checked, packages=packages)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("batches", type=Path, nargs="+")
    args = parser.parse_args()
    print(json.dumps(audit(args.batches), indent=2))
