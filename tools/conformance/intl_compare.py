"""Join the two primary Intl runs without changing either acceptance ledger."""
import argparse
from collections import Counter
import json
from pathlib import Path

import compare
import run


def compare_primary(core, regressions, rows):
    remaining = set(core)
    groups = Counter()
    losses = []
    for row in rows:
        key = row["path"], row["mode"]
        if key not in remaining:
            raise ValueError(f"duplicate or unexpected Intl mode {key}")
        remaining.remove(key)
        primary = row["primary"]
        status = primary["status"]
        # Every pinned Intl helper fits the 4 MiB primary unit. Splitting
        # an oversized helper in a historical replay cannot satisfy this gate.
        if (status not in {"normal", "limit-fuel"}
                or primary["outcome"] != ("execution-match" if status == "normal" else "limit")):
            raise ValueError(f"invalid Intl primary result {key}")
        if core[key] in compare.MATCHES and primary["outcome"] not in compare.MATCHES:
            losses.append(key)
        groups[core[key], key in regressions, status] += 1
    if remaining or not core:
        raise ValueError("incomplete Intl matrix")
    return groups, losses


def report(core_dir, provider_dir):
    scopes = {}
    outcomes, details = compare.load(core_dir, scopes=scopes)
    core = {key: result for key, result in outcomes.items() if scopes[key] == "intl"}
    if any(details[key] == "limit-helper" for key in core):
        raise ValueError("unexpected core Intl helper limit")
    delta = json.loads((core_dir / "trend.json").read_bytes())["delta"]
    regressions = {(r["path"], r["mode"]) for r in delta["regressions"]}
    summary = json.loads((provider_dir / "intl-summary.json").read_bytes())
    ledger = provider_dir / "intl-modes.jsonl"
    if (summary["index"] != run.INDEX_DIGEST or summary["modes"] != len(core)
            or run.digest(ledger) != summary["ledger"]):
        raise ValueError("Intl inventory or ledger changed")
    with ledger.open(encoding="utf8") as data:
        groups, losses = compare_primary(core, regressions, map(json.loads, data))
    totals = Counter()
    for (_, _, status), count in groups.items():
        totals[status] += count
    if totals != summary["primary"]:
        raise ValueError("inconsistent Intl primary counts")
    print("### Intl under the same resource limits")
    print("Core regressions remain blocking. Replays are excluded.\n")
    print("| Core outcome | Core regression | ICU4X status | Modes |")
    print("|---|---|---|---:|")
    for (before, regressed, status), count in sorted(groups.items()):
        print(f"| {before} | {'yes' if regressed else 'no'} | {status} | {count} |")
    for path, mode in losses:
        print(f"\nLost core match in ICU4X primary run `{path}` {mode}")
    return int(bool(losses))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("core", type=Path)
    parser.add_argument("provider", type=Path)
    args = parser.parse_args()
    raise SystemExit(report(args.core, args.provider))
