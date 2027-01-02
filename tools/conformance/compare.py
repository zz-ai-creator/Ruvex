"""Compare every test-mode pair in two complete ledgers from the same pin."""
import argparse
from collections import Counter
import json
from pathlib import Path

from run import PIN, INDEX_DIGEST, digest

MATCHES = {"parse-match", "resolution-match", "execution-match"}
FAULTS = {"storage-error", "harness-error", "mismatch", "invalid-bytecode", "timeout", "driver-error", "limit", "unrun"}


def load(directory, *, scopes=None, offsets=None):
    summary = json.loads((directory / "summary.json").read_bytes())
    if "partition" in summary:
        raise ValueError("merge partitions before comparison")
    ledger = directory / "ledger.jsonl"
    if (summary["index"] != INDEX_DIGEST or summary["pin"] != PIN
            or digest(ledger) != summary["ledger"]):
        raise ValueError("pin or ledger changed")
    rows = {}
    details = {}
    by_scope = {}
    with ledger.open(encoding="utf8") as data:
        for line in data:
            entry = json.loads(line)
            key = (entry["path"], entry["mode"])
            if key in rows:
                raise ValueError(f"duplicate entry {key}")
            rows[key] = entry["outcome"]
            details[key] = entry["status"]
            if offsets is not None:
                offset = entry["offset"]
                if type(offset) is not int or offset < 0:
                    raise ValueError(f"invalid offset {key}")
                offsets[key] = offset
            if scopes is not None:
                scopes[key] = entry["scope"]
                by_scope.setdefault(entry["scope"], Counter())[entry["outcome"]] += 1
    if len(rows) != summary["total"] or Counter(rows.values()) != summary["results"]:
        raise ValueError("incomplete ledger")
    if Counter(details.values()) != summary["details"]:
        raise ValueError("invalid detail counts")
    if scopes is not None and by_scope != summary["scopes"]:
        raise ValueError("invalid scope counts")
    return rows, details


def diff(old, new):
    if old.keys() != new.keys():
        raise ValueError("test and mode matrix changed")
    transitions = Counter()
    regressions = []
    gains = []
    for key in sorted(old):
        before, after = old[key], new[key]
        if before == after:
            continue
        transitions[f"{before} -> {after}"] += 1
        item = {"path": key[0], "mode": key[1], "before": before, "after": after}
        if before in MATCHES or (after in FAULTS and before not in FAULTS):
            regressions.append(item)
        if after in MATCHES and before not in MATCHES:
            gains.append(item)
    # Keep the original failure rule. A newly executable failure and a
    # lost match both fail the gate, but need different investigations.
    return {"total": len(old), "transitions": transitions,
            "lost_matches": sum(r["before"] in MATCHES for r in regressions),
            "new_faults": Counter(r["after"] for r in regressions if r["before"] not in MATCHES),
            "regressions": regressions, "gains": gains}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("candidate", type=Path)
    args = parser.parse_args()
    before, old_details = load(args.baseline)
    after, new_details = load(args.candidate)
    report = diff(before, after)
    report["detail_changes"] = Counter(
        f"{s} -> {new_details[key]}" for key, s in old_details.items() if s != new_details[key])
    print(json.dumps(report, indent=2))
    if report["regressions"]:
        raise SystemExit(1)
