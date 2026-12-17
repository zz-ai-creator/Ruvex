"""Compare build snapshots locally. No machine-specific wall time threshold in CI."""
import argparse
import json
from pathlib import Path

import paired


def snapshot(directory):
    info = json.loads((directory / "summary.json").read_bytes())
    groups = {}
    rounds = set(range(info["offset"], info["rounds"] + info["offset"]))
    expected = {(s["edit"], s["scope"]) for s in info["summary"]}
    if not expected or len(expected) != len(info["summary"]):
        raise ValueError("empty or duplicate build matrix")
    with (directory / "builds.jsonl").open(encoding="utf8") as raw:
        for line in raw:
            row = json.loads(line)
            key = row["edit"], row["scope"]
            trials = groups.setdefault(key, {})
            if row["round"] in trials:
                raise ValueError(f"duplicate trial {key}")
            trials[row["round"]] = row["ms"]
    if set(groups) != expected or any(set(trials) != rounds for trials in groups.values()):
        raise ValueError("incomplete build matrix")
    if info["rows"] != len(expected) * len(rounds):
        raise ValueError("inconsistent row count")
    return info, groups


def series(directories):
    if not directories:
        raise ValueError("missing evidence directory")
    info, rows = snapshot(directories[0])
    for directory in directories[1:]:
        more, extra = snapshot(directory)
        if info.get("action", "build") != more.get("action", "build"):
            raise ValueError("cannot pool checking and compilation")
        if any(info[k] != more[k] for k in ("cargo", "rustc", "source_sha256")):
            raise ValueError("cannot pool unrelated builds")
        if set(rows) != set(extra):
            raise ValueError("inconsistent build scenarios")
        for key, subset in extra.items():
            if rows[key].keys() & subset.keys():
                raise ValueError("overlapping round numbers")
            rows[key].update(subset)
    rounds = sorted(next(iter(rows.values())))
    if rounds != list(range(len(rounds))):
        raise ValueError("missing rounds")
    return info, rows


def report(current, baseline=None):
    info, rows = series(current)
    if baseline:
        other, ref = series(baseline)
        if info.get("action", "build") != other.get("action", "build"):
            raise ValueError("different build actions")
        if any(info[k] != other[k] for k in ("cargo", "rustc")):
            raise ValueError("different toolchains")
        if set(rows) != set(ref):
            raise ValueError("compare identical build scenarios")
    else:
        ref = {k: rows[k[0], "whole"] for k in rows if k[1] != "whole"}
    results = {}
    for k in sorted(ref):
        stats = paired.compare(rows[k], ref[k], regression_limit=1.10)
        stats["delta_ms"] = stats["candidate"] - stats["reference"]
        results["/".join(k)] = stats
    return results


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("current", type=Path, nargs="+")
    parser.add_argument("--baseline", type=Path, nargs="+")
    args = parser.parse_args()
    data = report(args.current, args.baseline)
    print(json.dumps(data, indent=2))
    if args.baseline and any(v["regression"] for v in data.values()):
        raise SystemExit(1)
