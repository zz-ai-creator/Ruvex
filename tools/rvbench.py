"""Run and audit Ruvex benchmarks. Use COMMAND --help for command arguments."""
import argparse
import json
from pathlib import Path
import subprocess
import sys

import op_baseline
import op_build
import op_trend

TOOLS = {
    "fusion-review": "op_fusion_review",
    "shortcuts": "op_shortcuts", "shortcut-review": "op_shortcut_review",
    "fusion": "op_fusion",
    "coverage": "op_coverage",
    "ablation": "op_ablation",
    "general": "op_general",
    "build": "op_build", "calibrate": "op_calibrate", "native": "op_native",
    "phases": "task_phases",
    "profile": "dispatch_probe", "profile-isolated": "isolated_calls",
    "dispatch": "conformance/dispatch", "resident": "op_resident",
    "isolated": "op_baseline", "archive": "op_history", "trend": "op_trend",
    "scale": "op_scale", "ci": "op_ci",
}
MODES = ("smoke", "quick", "compare", "full", "audit", "scheduled", "release", "final", "unknown")


def priorities(report, reference):
    """Select only from known cases. Holdout must not inform tuning."""
    if report["suite"] in {v[0] for k,v in op_baseline.SUITES.items() if op_baseline.reserved(k)}:
        raise ValueError("validation-only inputs cannot select optimizations")
    if reference not in op_baseline.ROLES[1:4]:
        raise ValueError("invalid reference")
    candidate = report["roles"]["ruvex"]
    target = report["roles"][reference]
    regressions = set(report["regressions"] or ())
    groups = {}
    for name, row in report["cases"].items():
        if name.startswith("control-"):
            continue
        pair = row["comparisons"][target]
        if name in regressions:
            state = "regression"
        elif pair["ratio"] < 1 and pair["faster"] >= 12:
            continue
        elif pair["slower"] >= 12 and pair["ratio"] > 1:
            state = "behind"
        else:
            state = "remeasure"
        gap = row[candidate]["ns"] - row[target]["ns"]
        groups.setdefault(name.partition("-")[0], []).append(dict(
            case=name, status=state, gap_ns=gap, ratio=pair["ratio"], slower=pair["slower"]))
    rank = {"regression": 0, "behind": 1, "remeasure": 2}
    for items in groups.values():
        items.sort(key=lambda r: (rank[r["status"]], -r["gap_ns"], -r["ratio"], r["case"]))
    return dict(reference=reference, suite=report["suite"],
                regression_check=report["regressions"] is not None, groups=groups)


def command(name, args):
    if name in MODES:
        module = "op_incremental"
        args = [name, *args]
    else:
        module = TOOLS[name]
    return [sys.executable, "-B", str(Path(__file__).resolve().parent / (module + ".py")), *args]


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=[*MODES, *TOOLS, "list", "priorities"])
    parser.add_argument("args", nargs=argparse.REMAINDER)
    parsed = parser.parse_args(argv)
    if parsed.command == "list":
        argparse.ArgumentParser(prog="rvbench list").parse_args(parsed.args)
        result = {name: digest for name, (digest, _) in op_baseline.SUITES.items()}
    elif parsed.command == "priorities":
        p = argparse.ArgumentParser(prog="rvbench priorities")
        p.add_argument("directory", type=Path)
        p.add_argument("--suite", choices=op_baseline.SUITES, default="frozen")
        p.add_argument("--reference", choices=op_baseline.ROLES[1:4], default="quickjs-ng")
        args = p.parse_args(parsed.args)
        report = op_trend.verified(args.directory, args.suite)
        if not op_build.current_general(report["session"]["engines"][0]):
            p.error("optimization priorities require the current diagnostic-general inventory")
        result = priorities(report, args.reference)
    else:
        return subprocess.run(command(parsed.command, parsed.args), check=False).returncode
    print(json.dumps(result, indent=2, allow_nan=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
