"""Repeat prior non-Intl resource failures even when the current primary matched."""
import argparse
from collections import Counter
from hashlib import sha256
import json
from pathlib import Path
from time import perf_counter

import compare
import limits
import run
import trend


def repeat(case, mode, packet, host, deadline, historical, primary, offset):
    # Keep ordinary one-slice measurements independent of recording overhead.
    trials = [limits.measure(host, packet, "primary", deadline) for _ in range(3)]
    row = dict(path=case["path"], mode=mode, packet=sha256(packet).hexdigest(),
               historical=historical, primary=primary, primary_offset=offset, trials=trials)
    statuses = {primary, *(a["status"] for a in trials)}
    varied = len(statuses) > 1 or any(a["offset"] != offset for a in trials)
    # A uniform set of live trials can still be clock-dependent. Probe all
    # historical fuel cases, even those that completed in every single slice.
    if historical != "limit-fuel" or any(
            s != "limit-fuel" and run.classify(case, s) not in compare.MATCHES for s in statuses):
        if varied:
            raise ValueError(f"unexpected resource variation {case['path']} {mode}: {statuses}")
        return row
    attempts = limits.paired_fuel(case, packet, host, deadline)
    limits.replay_attempts(case, attempts)
    first = attempts[0]
    varied |= (first["status"], first["offset"]) != (primary, offset)
    if ((varied and not first["clock_range_ms"]) or attempts[-1]["outcome"] not in compare.MATCHES
            or any(a["profile"] not in {"primary", "fuel-only", "long-fuel"} for a in attempts)):
        raise ValueError(f"unexplained fuel variation {case['path']} {mode}")
    row["varied"] = varied
    row["paired"] = attempts
    return row


def replay_cost(row, prior, current):
    """Compare independent diagnostics without giving either acceptance credit."""
    if prior["packet"] != row["packet"] or prior["historical"] != row["primary"]:
        raise ValueError("resource replay inputs changed")
    a, b = prior["attempts"], current
    fields = ("profile", "status", "offset", "first_pc", "pauses", "used")

    def signature(attempts):
        return [tuple(step.get(k) for k in fields) for step in attempts]

    if signature(a) == signature(b):
        return "repeatable"
    if (row["primary"] == "limit-fuel" and all(
            seq[0].get("clock_range_ms") and seq[-1]["outcome"] in compare.MATCHES
            and all(step["profile"] in {"primary", "fuel-only", "long-fuel"} for step in seq)
            for seq in (a, b))):
        return "varied-with-clock"
    raise ValueError(f"resource replay changed {row['path']} {row['mode']}")


def load_replays(directory, driver, ledger):
    meta = json.loads((directory / "diagnostics.json").read_bytes())
    data = (directory / "diagnostics.jsonl").read_bytes()
    if (meta["driver"] != driver or meta["baseline"] != ledger or meta["index"] != run.INDEX_DIGEST
            or sha256(data).hexdigest() != meta["ledger"]):
        raise ValueError("different resource replay inputs")
    lines = data.splitlines()
    rows = {(r["path"], r["mode"]): r for r in map(json.loads, lines)}
    if len(rows) != meta["total"] or len(rows) != len(lines):
        raise ValueError("incomplete resource replay")
    return rows


def audit(archive, index, core, host, replays=None):
    driver = run.digest(host)
    fingerprint = run.digest(core / "summary.json")
    summary = json.loads((core / "summary.json").read_bytes())
    if driver != summary["driver"] or run.digest(index) != run.INDEX_DIGEST:
        raise ValueError("different primary driver or inventory")
    scopes = {}
    offsets = {}
    _, details = compare.load(core, scopes=scopes, offsets=offsets)
    frozen = trend.frozen_modes()
    pending = {k: status for k, (outcome, status) in frozen.items()
               if outcome == "limit" and scopes[k] != "intl"}
    prior = load_replays(replays, driver, summary["ledger"]) if replays else {}
    required = limits.regression_limits(core) if replays else set()
    rows = []
    deadline = perf_counter() + 240
    for case, mode, packet in run.linked_sources(archive, index):
        key = case["path"], mode
        if key in pending:
            row = repeat(case, mode, packet, host, deadline, pending.pop(key),
                         details[key], offsets[key])
            if key in required and row["primary"] in {"limit-fuel", "limit-work"}:
                if key not in prior:
                    raise ValueError(f"missing independent resource replay {key}")
                control = prior[key]
                limits.replay_attempts(case, control["attempts"])
                if row["primary"] == "limit-work":
                    row["work"] = limits.inspect(case, packet, host, deadline)
                current = row.get("paired") or row.get("work")
                if not current:
                    raise ValueError(f"missing current resource probe {key}")
                row["reproducibility"] = replay_cost(row, control, current)
            rows.append(row)
    if (pending or run.digest(host) != driver or run.digest(core / "summary.json") != fingerprint
            or run.digest(core / "ledger.jsonl") != summary["ledger"]):
        raise ValueError("missing modes or changed inputs")
    return dict(driver=driver, ledger=summary["ledger"], index=run.INDEX_DIGEST,
                conformance="not-evaluated", modes=len(rows), rows=rows)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("archive", "index", "core", "host", "output"):
        parser.add_argument(name, type=Path)
    parser.add_argument("--replays", type=Path, help="compare independent merged diagnostics")
    args = parser.parse_args()
    run.check_output(args.output)
    result = audit(args.archive, args.index, args.core, args.host.resolve(), args.replays)
    with args.output.open("x", encoding="utf8") as output:
        json.dump(result, output, indent=2)
    print("### Independent resource retries")
    print(f"Three fresh primary trials per mode ({result['modes']} modes). No acceptance credit.")
    if args.replays:
        counts = Counter(r["reproducibility"] for r in result["rows"] if "reproducibility" in r)
        print(f"Independent replay costs {dict(counts)}")
    for row in result["rows"]:
        if "paired" in row and (row["varied"] or row["paired"][0]["clock_reads"]):
            counts = Counter(a["status"] for a in row["trials"])
            probe = row["paired"][0]
            print(f"\n- `{row['path']}` {row['mode']} primary {row['primary']}, "
                  f"trials {dict(counts)}, paired clock reads {probe['clock_reads']}, range {probe['clock_range_ms']} ms")
