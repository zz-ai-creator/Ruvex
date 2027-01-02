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


def audit(archive, index, core, host):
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
    rows = []
    deadline = perf_counter() + 240
    for case, mode, packet in run.linked_sources(archive, index):
        key = case["path"], mode
        if key in pending:
            rows.append(repeat(case, mode, packet, host, deadline, pending.pop(key),
                               details[key], offsets[key]))
    if (pending or run.digest(host) != driver or run.digest(core / "summary.json") != fingerprint
            or run.digest(core / "ledger.jsonl") != summary["ledger"]):
        raise ValueError("missing modes or changed inputs")
    return dict(driver=driver, ledger=summary["ledger"], index=run.INDEX_DIGEST,
                conformance="not-evaluated", modes=len(rows), rows=rows)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("archive", "index", "core", "host", "output"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    run.check_output(args.output)
    result = audit(args.archive, args.index, args.core, args.host.resolve())
    with args.output.open("x", encoding="utf8") as output:
        json.dump(result, output, indent=2)
    print("### Independent resource retries")
    print(f"Three fresh primary trials per mode ({result['modes']} modes). No acceptance credit.")
    for row in result["rows"]:
        if "paired" in row and (row["varied"] or row["paired"][0]["clock_reads"]):
            counts = Counter(a["status"] for a in row["trials"])
            probe = row["paired"][0]
            print(f"\n- `{row['path']}` {row['mode']} primary {row['primary']}, "
                  f"trials {dict(counts)}, paired clock reads {probe['clock_reads']}, range {probe['clock_range_ms']} ms")
