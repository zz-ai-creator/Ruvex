"""Replay every fuel pause in separate processes, never replacing the primary ledger."""
import argparse
from collections import Counter
from hashlib import sha256
import json
from pathlib import Path
import subprocess
from time import perf_counter

import compare
import run


def unpack(reply, initial_pc, *, fuel_only=False):
    fields = reply.decode("ascii").split()
    if (len(fields) != (8 if fuel_only else 6) or fields[0] not in run.STATUS
            or not all(field.isdecimal() for field in fields[1:])):
        raise ValueError("bad continuation reply")
    status = fields[0]
    offset, first_pc, pauses, depth, used = map(int, fields[1:6])
    if first_pc != initial_pc or not 1 <= pauses <= (63 if fuel_only else 7):
        raise ValueError("initial suspension did not reproduce")
    if not pauses * 1_000_000 <= used <= (pauses + 1) * 1_000_000:
        raise ValueError("inconsistent work accounting")
    result = dict(status=status, offset=offset, first_pc=first_pc, pauses=pauses,
                  sampled_depth=depth, used=used)
    if fuel_only:
        result.update(peak=int(fields[6]), collections=int(fields[7]))
    return result


def replay(archive, inventory, candidate, host, output, *, fuel_only=False):
    deadline = perf_counter() + 255
    run.check_output(output)
    outcomes, details = compare.load(candidate)
    identity = json.loads((candidate / "summary.json").read_bytes())
    if run.digest(host) != identity["driver"]:
        raise ValueError("host differs from primary execution")
    pending = {}
    for row in map(json.loads, (candidate / "ledger.jsonl").read_bytes().splitlines()):
        key = row["path"], row["mode"]
        if details[key] == "limit-fuel":
            if outcomes[key] != "limit":
                raise ValueError("wrong primary category")
            pending[key] = row["offset"]
    if not pending:
        raise ValueError("no fuel pauses")
    output.mkdir(parents=True, exist_ok=False)
    # Keep long diagnostics separate from standard continuation evidence.
    profile = "fuel-only" if fuel_only else "resume"
    ledger = output / f"{profile}.jsonl"
    counts = Counter()
    with ledger.open("x", encoding="utf8", newline="\n") as log:
        for case, mode, packet in run.linked_sources(archive, inventory):
            key = case["path"], mode
            if key not in pending:
                continue
            remaining = deadline - perf_counter()
            if remaining <= 0:
                raise TimeoutError("continuation deadline")
            proc = subprocess.run([host, f"--{profile}"], check=True, input=packet,
                                  capture_output=True, timeout=min(remaining, 5))
            if proc.stderr:
                raise ValueError("unexpected diagnostic")
            stats = unpack(proc.stdout, pending.pop(key), fuel_only=fuel_only)
            outcome = run.classify(case, stats["status"])
            counts[outcome] += 1
            print(json.dumps(dict(path=key[0], mode=mode, delivered=sha256(packet).hexdigest(),
                                  outcome=outcome, **stats), sort_keys=True), file=log)
    if pending or run.digest(host) != identity["driver"]:
        raise ValueError("unreproduced inputs or changed host")
    summary = dict(candidate=identity["ledger"], driver=identity["driver"],
                   runner=run.digest(Path(__file__)), counts=counts, ledger=run.digest(ledger))
    if fuel_only:
        summary.update(profile=profile, max_resumes=63)
    (output / ("fuel-only.json" if fuel_only else "summary.json")).write_text(json.dumps(summary, indent=2), encoding="utf8")
    print(json.dumps(summary))
    return set(counts) == {"execution-match"}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("archive", "inventory", "candidate", "host", "output"):
        parser.add_argument(name, type=Path)
    parser.add_argument("--fuel-only", action="store_true",
                        help="diagnose up to 63 resumptions with unchanged storage and work limits")
    args = parser.parse_args()
    ok = replay(args.archive, args.inventory, args.candidate, args.host.resolve(), args.output,
                fuel_only=args.fuel_only)
    raise SystemExit(0 if ok else 1)
