"""Compare complete ledgers and report measured CI time separately from runtime speed."""
import argparse
from collections import Counter
from datetime import datetime
import json
import os
import subprocess
import time
from statistics import median
from pathlib import Path

import compare


def metrics(jobs):
    spans = []
    minutes = Counter()
    for job in jobs:
        if not job.get("completed_at") or not job.get("started_at") or job["conclusion"] == "skipped":
            continue
        start, end = (datetime.fromisoformat(job[k].replace("Z", "+00:00"))
                      for k in ("started_at", "completed_at"))
        label = next((s for s in job["labels"] if s.endswith("-latest")), "other")
        minutes[label] += max(1, int(((end-start).total_seconds()+59)//60))
        if job["name"].startswith("conformance ("):
            spans.append((start, end))
    if len(spans) != 8:
        raise ValueError("expected eight finished partitions")
    wall = (max(b for a,b in spans)-min(a for a,b in spans)).total_seconds()
    return dict(wall_seconds=wall, worker_seconds=sum((b-a).total_seconds() for a,b in spans),
                observed_runner_minutes=dict(minutes))


def coverage(folder):
    scope = json.loads((folder/"summary.json").read_bytes())["scopes"]["edition-review"]
    return sum(scope.get(k, 0) for k in compare.MATCHES), sum(scope.values())


def sample(cli):
    script = "let s=0;for(let i=0;i<10000;i++){s+=i} s"
    times = []
    for _ in range(8):
        start = time.perf_counter()
        result = subprocess.check_output([cli, script], timeout=10)
        times.append((time.perf_counter()-start)*1000)
        if result.strip() != b"49995000":
            raise ValueError("incorrect benchmark result")
    return round(median(times[1:]),3)


def regression_groups(rows, scopes, details):
    """Count every failing mode separately, including both strictness variants."""
    counts = Counter()
    files = {}
    for row in rows:
        key = row["path"], row["mode"]
        group = scopes[key], row["before"], row["after"], details[key]
        counts[group] += 1
        files.setdefault(group, set()).add(row["path"])
    return [dict(scope=scope, before=before, after=after, status=status, modes=count,
                 files=len(files[scope, before, after, status]))
            for (scope, before, after, status), count in sorted(counts.items())]


def regression_preview(rows):
    """Show lost matches first without changing the complete comparison."""
    return sorted(rows, key=lambda row: row["before"] not in compare.MATCHES)[:20]


def frozen_modes():
    """Historical failures for diagnostics. Only gate() can defer a mode."""
    inventory = Path(__file__).with_name("unsupported-50941831779.jsonl")
    known = {}
    for line in inventory.read_text(encoding="utf8").splitlines():
        path, modes = json.loads(line)
        for mode, pair in modes.items():
            known[path, mode] = pair
    if len(known) != 2407:
        raise ValueError("invalid unsupported inventory")
    return known


def gate(rows, details, baseline, development):
    """The exception expires as soon as the successful baseline advances."""
    if not development or str(baseline) != "50941831779":
        return rows
    known = frozen_modes()
    blockers = []
    for row in rows:
        key = row["path"], row["mode"]
        if (row["before"] != "unsupported" or row["after"] not in {"mismatch", "limit"}
                or known.get(key) != [row["after"], details[key]]):
            blockers.append(row)
    return blockers


def split_regressions(rows, scopes):
    """Route only newly executable Intl mismatches to the required provider job."""
    core, intl = [], []
    for row in rows:
        key = row["path"], row["mode"]
        if scopes[key] == "intl" and row["before"] == "unsupported" and row["after"] == "mismatch":
            intl.append(row)
        else:
            core.append(row)
    return core, intl


def report(previous, current, jobs, baseline, cli, development=False, *, split_intl=False):
    old, _ = compare.load(previous)
    scopes = {}
    new, details = compare.load(current, scopes=scopes)
    delta = compare.diff(old,new)
    groups = regression_groups(delta["regressions"], scopes, details)
    delta["regression_groups"] = groups
    core = delta["regressions"]
    if split_intl:
        if development:
            raise ValueError("the separate Intl gate requires strict core checks")
        core, intl = split_regressions(core, scopes)
        delta["intl_gate_count"] = len(intl)
    blockers = gate(core, details, baseline, development)
    delta["blocking_count"] = len(blockers)
    delta["deferred_count"] = len(core) - len(blockers)
    stats = metrics(json.loads(jobs.read_bytes())["jobs"])
    stats["cli_ms"] = sample(cli)
    a, b = coverage(previous), coverage(current)
    if a[1] != b[1]:
        raise ValueError("edition inventory changed")
    prior = previous/"trend.json"
    history = json.loads(prior.read_bytes())["history"] if prior.exists() else []
    history = history[-29:] + [dict(stats, revision=os.environ.get("GITHUB_SHA"), passed=b[0], total=b[1])]
    (current/"trend.json").write_text(json.dumps(dict(history=history, baseline=baseline, delta=delta),indent=2))
    print("## Test262 change report")
    print(f"Baseline run {baseline}. Compared {len(new)} test modes.")
    print(f"\nEdition matches {a[0]} → {b[0]} of {b[1]} ({b[0]/b[1]:.2%}).")
    print(f"\nGains {len(delta['gains'])}, lost matches {delta['lost_matches']}, new faults {sum(delta['new_faults'].values())}.")
    if split_intl:
        print(f"Intl mismatches assigned to the required extension check {len(intl)}.")
    print(f"Deferred unsupported modes {delta['deferred_count']}, core blockers {len(blockers)}.")
    if groups:
        print("\n| Scope | Before | After | Host status | Files | Modes |")
        print("|---|---|---|---|---:|---:|")
        for group in groups:
            print("| {scope} | {before} | {after} | {status} | {files} | {modes} |".format(**group))
    print("\n| Revision | Matches | Eight-job wall seconds | Worker seconds | CLI + loop median ms |")
    print("|---|---:|---:|---:|---:|")
    for item in history[-10:]:
        print(f"| {item['revision'][:10]} | {item['passed']} | {item['wall_seconds']} | {item['worker_seconds']} | {item['cli_ms']} |")
    print("\nRounded runner minutes for completed jobs only (not billing):",stats["observed_runner_minutes"])
    for r in regression_preview(blockers):
        print(f"\n- `{r['path']}` {r['mode']} {r['before']} → {r['after']}")
    return int(bool(blockers))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    for key in ("previous","current","jobs"):
        parser.add_argument(key,type=Path)
    parser.add_argument("baseline")
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--development", action="store_true")
    parser.add_argument("--split-intl", action="store_true",
                        help="require a separate intl_compare --accept-intl job")
    args = parser.parse_args()
    raise SystemExit(report(args.previous,args.current,args.jobs,args.baseline,args.cli,args.development,
                            split_intl=args.split_intl))
