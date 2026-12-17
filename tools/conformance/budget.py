"""Recheck a historical fuel-limited cohort with the original primary limit."""
import argparse
from hashlib import sha256
import json
from pathlib import Path
import subprocess
from time import perf_counter

import compare
import run


def unpack(reply, status):
    fields = reply.decode("ascii").split()
    if (len(fields) != 6 or fields[0] != status or status not in run.STATUS
            or not all(field.isdecimal() for field in fields[1:])):
        raise ValueError("primary result not reproduced")
    offset, first_pc, pauses, depth, used = map(int, fields[1:])
    if first_pc or pauses or depth or not 0 < used <= 1_000_000:
        raise ValueError("did not finish in the first slice")
    return offset, used


def summary(folder):
    return json.loads((folder / "summary.json").read_bytes())


def historical(baseline, resumed, candidate):
    old, details = compare.load(baseline)
    new, statuses = compare.load(candidate)
    cohort = {k for k, v in details.items() if v == "limit-fuel"}
    if not cohort or old.keys() != new.keys():
        raise ValueError("missing cohort or changed matrix")
    followup = summary(resumed)
    ledger = resumed / "resume.jsonl"
    primary = summary(baseline)
    if (followup["candidate"] != primary["ledger"]
            or followup["driver"] != primary["driver"]
            or followup["ledger"] != run.digest(ledger)):
        raise ValueError("incorrect continuation ledger")
    rows = {}
    for row in map(json.loads, ledger.read_bytes().splitlines()):
        key = row["path"], row["mode"]
        if (key not in cohort or key in rows or old[key] != "limit"
                or row["outcome"] != "execution-match" or row["used"] < 1_000_000
                or new[key] != row["outcome"] or statuses[key] != row["status"]):
            raise ValueError("changed completion or invalid historical row")
        rows[key] = row
    if rows.keys() != cohort:
        raise ValueError("incomplete cohort")
    return rows


def audit(archive, inventory, baseline, resumed, candidate, host, output):
    deadline = perf_counter() + 250
    if output.resolve().is_relative_to(run.ROOT):
        raise ValueError("store evidence outside the repository")
    rows = historical(baseline, resumed, candidate)
    identity = summary(candidate)
    if run.digest(host) != identity["driver"]:
        raise ValueError("host differs from primary execution")
    results = []
    for case, mode, packet in run.sources(archive, inventory):
        key = case["path"], mode
        if key not in rows:
            continue
        row = rows.pop(key)
        if row["delivered"] != sha256(packet).hexdigest():
            raise ValueError("different input bytes")
        remaining = deadline - perf_counter()
        if remaining <= 0:
            raise TimeoutError("budget audit deadline")
        proc = subprocess.run([host, "--resume"], check=True, input=packet,
                              capture_output=True, timeout=min(remaining, 5))
        if proc.stderr or run.classify(case, row["status"]) != "execution-match":
            raise ValueError("unexpected diagnostic or category")
        offset, used = unpack(proc.stdout, row["status"])
        results.append(dict(path=key[0], mode=mode, delivered=row["delivered"],
                            status=row["status"], offset=offset, before=row["used"], used=used))
    if rows or run.digest(host) != identity["driver"]:
        raise ValueError("unreproduced inputs or changed host")
    output.mkdir(parents=True, exist_ok=False)
    ledger = output / "budget.jsonl"
    with ledger.open("x", encoding="utf8", newline="\n") as log:
        for result in results:
            print(json.dumps(result, sort_keys=True), file=log)
    report = dict(baseline=summary(baseline)["ledger"], resumed=summary(resumed)["ledger"],
                  candidate=identity["ledger"], driver=identity["driver"],
                  runner=run.digest(Path(__file__)), ledger=run.digest(ledger),
                  count=len(results), max_used=max(r["used"] for r in results),
                  min_used=min(r["used"] for r in results))
    (output / "summary.json").write_text(json.dumps(report, indent=2), encoding="utf8")
    print(json.dumps(report))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("archive", "inventory", "baseline", "resumed", "candidate", "host", "output"):
        parser.add_argument(name, type=Path)
    audit(**vars(parser.parse_args()))
