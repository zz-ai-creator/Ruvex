"""Recheck a pinned resource-limited cohort without rewriting acceptance data."""
import argparse
from collections import Counter, deque
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
import json
from pathlib import Path
import subprocess
from time import perf_counter

import compare
import run


def regression_limits(baseline):
    """Use the exact path and mode from this run, including staging failures."""
    trend = baseline / "trend.json"
    if not trend.is_file():
        return set()
    rows = json.loads(trend.read_bytes())["delta"]["regressions"]
    return {(r["path"], r["mode"]) for r in rows if r["after"] == "limit"}


def cohort(index, baseline, statuses, part):
    number, total = part
    if not 0 <= number < total or run.digest(index) != run.INDEX_DIGEST:
        raise ValueError("invalid partition or inventory")
    outcomes, details = compare.load(baseline)
    regressions = regression_limits(baseline)
    pending = {}
    with index.open(encoding="utf8") as data:
        for case in map(json.loads, data):
            selected = any(run.partitions([(case,)], number, total))
            for mode in case["modes"]:
                key = case["path"], mode
                status = details.pop(key, None)
                if status not in run.STATUS or run.classify(case, status) != outcomes.get(key):
                    raise ValueError("invalid historical record")
                # The complete edition cohort remains mandatory. Intl has its
                # own negotiated provider run with separate primary evidence.
                eligible = case["scope"] == "edition-review" or (
                    case["scope"] != "intl" and key in regressions)
                if selected and eligible and status in statuses:
                    pending[key] = status
    if details:
        raise ValueError("unexpected historical records")
    return pending


def profiles(status):
    if status == "limit-fuel":
        return ("fuel-only", "long-fuel")
    if status in {"limit-syntax", "limit-compile", "limit-helper"}:
        return ("source-only", "source-functions", "standard-source", "standard-source-resume")
    if status == "limit-work":
        return ("lookup-only", "work-only", "fuel-lookup", "fuel-work")
    return ()


def measure(host, packet, profile, deadline):
    remaining = deadline - perf_counter()
    if remaining <= 0:
        raise TimeoutError("cohort deadline")
    command = [host] if profile == "primary" else [host, "--" + profile]
    proc = subprocess.run(command, input=packet, capture_output=True, check=True,
                          timeout=min(remaining, 15))
    fields = proc.stdout.decode("ascii").split()
    if proc.stderr:
        raise ValueError("unexpected host diagnostics")
    return unpack(profile, fields)


def unpack(profile, fields):
    size = 2 if profile == "primary" else 8
    if (len(fields) != size or fields[0] not in run.STATUS
            or not all(x.isdecimal() for x in fields[1:])):
        raise ValueError("invalid host result")
    result = dict(profile=profile, status=fields[0], offset=int(fields[1]))
    if size == 8:
        pc, pauses, depth, used, peak, collections = map(int, fields[2:])
        cap = 255 if profile == "long-fuel" else 63 if profile.startswith("fuel-") else 0
        if profile in {"standard-source-resume", "helper-source-resume"}:
            cap = 7
        if (peak > 8 << 20 or pauses > cap or not pauses * 1_000_000 <= used <= (pauses + 1) * 1_000_000
                or not pauses and (pc or depth)):
            raise ValueError("inconsistent diagnostic counters")
        result.update(first_pc=pc, pauses=pauses, depth=depth, used=used,
                      peak=peak, collections=collections)
    return result


def inspect(case, packet, host, deadline, *, reader=None):
    reader = reader or measure
    primary = reader(host, packet, "primary", deadline)
    attempts = [primary]
    for profile in profiles(primary["status"]):
        if profile == "long-fuel" and attempts[-1]["status"] != "limit-fuel":
            break
        if profile == "standard-source-resume" and attempts[-1]["status"] != "limit-fuel":
            continue
        if profile == "source-functions" and attempts[-1]["status"] not in {
                "limit-compile", "limit-helper"}:
            continue
        result = reader(host, packet, profile, deadline)
        # Compare only runs with identical non-fuel budgets. The work and
        # lookup profiles can exhaust their first slice at different PCs.
        control = {"fuel-lookup": "lookup-only", "fuel-work": "work-only",
                   "standard-source-resume": "standard-source"}.get(profile)
        first = next(a for a in attempts if a["profile"] == control) if control else primary
        if first["status"] == "limit-fuel" and (
                not result["pauses"] or result["first_pc"] != first["offset"]):
            raise ValueError("first suspension changed")
        attempts.append(result)
    for result in attempts:
        result["outcome"] = run.classify(case, result["status"])
    return attempts


def clock_sample(reads, span):
    if (type(reads) is not int or type(span) is not int or not 0 <= reads <= 1_000_000
            or not 0 <= span < 2**64 or (reads < 2 and span)):
        raise ValueError("invalid first-slice clock counters")
    return dict(clock_reads=reads, clock_range_ms=span)


def paired_fuel(case, packet, host, deadline):
    """Replay with the same first-slice clock inputs in fresh tasks."""
    remaining = deadline - perf_counter()
    if remaining <= 0:
        raise TimeoutError("paired fuel deadline")
    # At most three executions: primary, fuel-only and long-fuel.
    proc = subprocess.run([host, "--paired-fuel"], input=packet, capture_output=True,
                          check=True, timeout=min(remaining, 45))
    lines = deque(proc.stdout.decode("ascii").splitlines())
    if proc.stderr or not 1 <= len(lines) <= 3:
        raise ValueError("invalid paired fuel response")

    def read(host, packet, profile, deadline):
        if profile not in {"primary", "fuel-only", "long-fuel"}:
            # A historical fuel limit can now hit a different resource.
            return measure(host, packet, profile, deadline)
        if not lines:
            raise ValueError("missing paired fuel result")
        fields = lines.popleft().split()
        if profile != "primary":
            return unpack(profile, fields)
        if len(fields) != 4 or not all(x.isdecimal() for x in fields[2:]):
            raise ValueError("missing first-slice clock counters")
        return unpack(profile, fields[:2]) | clock_sample(*map(int, fields[2:]))

    attempts = inspect(case, packet, host, deadline, reader=read)
    if lines:
        raise ValueError("unexpected paired fuel result")
    return attempts


def disposition(attempts):
    matches = {"execution-match", "parse-match", "resolution-match"}
    if any(a["outcome"] not in matches and a["outcome"] != "limit" for a in attempts):
        return "unexpected"
    if attempts[0]["outcome"] in matches:
        return "primary-match"
    if any(a["outcome"] in matches for a in attempts[1:]):
        return "supplemental-match"
    return "unresolved"


def replay_selected(entries, pending, host, deadline, jobs):
    """Bound outstanding packets and preserve archive order for correctness runs."""
    if not 1 <= jobs <= 8:
        raise ValueError("expected 1 to 8 workers")
    queue = deque()
    with ThreadPoolExecutor(max_workers=jobs) as pool:
        for case, mode, packet in entries:
            key = case["path"], mode
            if key not in pending:
                continue
            historical = pending.pop(key)
            if len(queue) >= 2 * jobs:
                metadata, future = queue.popleft()
                yield (*metadata, future.result())
            metadata = (key, historical, sha256(packet).hexdigest())
            probe = paired_fuel if historical == "limit-fuel" else inspect
            queue.append((metadata, pool.submit(probe, case, packet, host, deadline)))
        for metadata, future in queue:
            yield (*metadata, future.result())


def audit(archive, index, baseline, host, output, statuses, part, *, jobs=1):
    deadline = perf_counter() + 255
    run.check_output(output)
    driver = run.digest(host)
    original = run.digest(baseline / "ledger.jsonl")
    summary = baseline / "summary.json"
    fingerprint = run.digest(summary)
    historical_driver = json.loads(summary.read_bytes())["driver"]
    pending = cohort(index, baseline, statuses, part)
    total = len(pending)
    output.mkdir(parents=True, exist_ok=False)
    ledger = output / "diagnostics.jsonl"
    counts = Counter()
    transitions, supplemental = Counter(), Counter()
    with ledger.open("x", encoding="utf8", newline="\n") as log:
        entries = run.linked_sources(archive, index)
        for key, historical, digest, attempts in replay_selected(entries, pending, host, deadline, jobs):
            transitions[historical + " -> " + attempts[0]["status"]] += 1
            for result in attempts[1:]:
                supplemental[result["profile"] + " -> " + result["outcome"]] += 1
            category = disposition(attempts)
            counts[category] += 1
            row = dict(disposition=category, path=key[0], mode=key[1], historical=historical,
                       packet=digest, attempts=attempts)
            print(json.dumps(row, sort_keys=True), file=log)
    if pending or fingerprint != run.digest(summary) or driver != run.digest(host) or original != run.digest(baseline / "ledger.jsonl"):
        raise ValueError("incomplete replay or changed inputs")
    report = dict(pin=run.PIN, index=run.INDEX_DIGEST, baseline=original, driver=driver,
                  dispositions=counts, historical_driver=historical_driver, summary=fingerprint,
                  runner=run.digest(Path(__file__)), packet_runner=run.digest(Path(run.__file__)),
                  partition=part, jobs=jobs, statuses=sorted(statuses), total=total, primary=transitions,
                  supplemental=supplemental, ledger=run.digest(ledger), conformance="not-evaluated")
    (output / "diagnostics.json").write_text(json.dumps(report, indent=2), encoding="utf8")
    return report


def replay_attempts(case, attempts):
    """Rebuild the exact attempt sequence using the original counter checks."""
    if not isinstance(attempts, list):
        raise ValueError("missing diagnostic attempts")
    entries = iter(attempts)

    def read(host, packet, profile, deadline):
        row = next(entries, None)
        fields = ["status", "offset"]
        if profile != "primary":
            fields.extend(("first_pc", "pauses", "depth", "used", "peak", "collections"))
        if not isinstance(row, dict) or any(k not in row for k in fields):
            raise ValueError("incomplete diagnostic attempt")
        if any(type(row[k]) is not int for k in fields[1:]):
            raise ValueError("invalid counter type")
        result = unpack(profile, [str(row[k]) for k in fields])
        if profile == "primary" and "clock_reads" in row:
            result.update(clock_sample(row["clock_reads"], row.get("clock_range_ms")))
        return result

    expected = inspect(case, None, None, None, reader=read)
    if expected != attempts:
        raise ValueError("diagnostic sequence mismatch")
    return expected


def resource_pressure(rows):
    """Count each mode once. Never pool fuel with changed work or source limits."""
    chains = Counter()
    samples = []
    families = {}
    for row in rows:
        attempts = row["attempts"]
        chains[" -> ".join(dict.fromkeys(
            a["status"] for a in attempts if a["outcome"] == "limit"
        )) or "none"] += 1
        if attempts[0]["status"] != "limit-fuel":
            continue
        for a in attempts[1:]:
            if a["profile"] in ("fuel-only", "long-fuel") and a["outcome"] == "execution-match":
                samples.append(a["used"])
                # Keep language and built-in families separate. Count a resumed
                # run once, including the first slice in its cumulative fuel.
                family = "/".join(row["path"].split("/")[1:3])
                group = families.setdefault(family, dict(count=0, total_steps=0,
                                                         min_steps=a["used"], peak_bytes=0))
                group["count"] += 1
                group["total_steps"] += a["used"]
                group["min_steps"] = min(group["min_steps"], a["used"])
                group["peak_bytes"] = max(group["peak_bytes"], a["peak"])
                break
    samples.sort()
    fuel = {"count": len(samples)}
    if samples:
        fuel["by_family"] = families
        for percent in (50, 95, 99, 100):
            fuel[f"p{percent}"] = samples[(len(samples) * percent - 1) // 100]
        fuel["within_slices"] = {
            str(n): sum(value <= n * 1_000_000 for value in samples)
            for n in (2, 4, 8, 16, 32, 64, 128, 256)
        }
    return dict(observed_limits=chains, fuel_only_matches=fuel)


def totals(rows):
    counts, primary, supplemental = Counter(), Counter(), Counter()
    for row in rows:
        attempts = row["attempts"]
        counts[row["disposition"]] += 1
        primary[row["historical"] + " -> " + attempts[0]["status"]] += 1
        for attempt in attempts[1:]:
            supplemental[attempt["profile"] + " -> " + attempt["outcome"]] += 1
    return dict(total=sum(counts.values()), dispositions=counts, primary=primary,
                supplemental=supplemental)


def regression_evidence(rows, original=None):
    """Account for each new limit once, without crediting a larger work cap."""
    paths = Counter()
    costs = []
    blocked = []
    variations = []
    for row in rows:
        attempts = {a["profile"]: a for a in row["attempts"]}
        primary = attempts["primary"]
        path = None
        if original is not None and row["historical"] in {"limit-fuel", "limit-work"}:
            offset = original[row["path"], row["mode"]]
            if primary["status"] != row["historical"] or primary["offset"] != offset:
                # Independent runs use live time. A changing clock can explain
                # a different pause or completion, never a different resource.
                variation = dict(path=row["path"], mode=row["mode"], status=primary["status"],
                                 original_offset=offset, offset=primary["offset"])
                if (row["historical"] != "limit-fuel" or not primary.get("clock_range_ms")
                        or (primary["status"] != "limit-fuel" and primary["outcome"] not in compare.MATCHES)):
                    blocked.append(variation)
                    continue
                variations.append(variation | clock_sample(primary["clock_reads"], primary["clock_range_ms"]))
        if primary["outcome"] in compare.MATCHES:
            # A wall-clock-dependent case can finish in an isolated process.
            path = "primary-retry"
        elif primary["status"] == "limit-fuel":
            for profile in ("fuel-only", "long-fuel"):
                attempt = attempts.get(profile)
                if attempt and attempt["outcome"] in compare.MATCHES:
                    path = profile
                    break
        elif primary["status"] == "limit-work":
            # Each pair must agree on the first pause, final instruction and
            # cumulative fuel. The larger work budget is only a control.
            for lookup, control in (("lookup-only", "work-only"), ("fuel-lookup", "fuel-work")):
                a, b = attempts[lookup], attempts[control]
                if a["outcome"] in compare.MATCHES and all(
                        a[k] == b[k] for k in ("status", "offset", "first_pc", "pauses", "used")):
                    path = lookup
                    break
        elif row["historical"] not in {"limit-work", "limit-fuel"}:
            # A different exhaustion cannot clear an original work/fuel limit.
            path = "other-limit"
        if path is None or row["disposition"] == "unexpected":
            blocked.append(dict(path=row["path"], mode=row["mode"], status=primary["status"]))
        else:
            paths[path] += 1
            if path in attempts:
                # The lookup profile has different native work accounting.
                # Keep the profile attached and never credit its control twice.
                probe = attempts[path]
                costs.append(dict(path=row["path"], mode=row["mode"], profile=path,
                                  used=probe["used"], pauses=probe["pauses"],
                                  excess_fuel=max(0, probe["used"] - 1_000_000)))
    return dict(paths=paths, blocked=blocked, costs=costs, clock_variations=variations)


def merge(archive, index, baseline, host, output, statuses, folders):
    """Join diagnostic shards in inventory order. Never modify primary results."""
    run.check_output(output)
    if not folders:
        raise ValueError("missing partitions")
    summary = baseline / "summary.json"
    identity = dict(pin=run.PIN, index=run.INDEX_DIGEST, driver=run.digest(host),
                    baseline=run.digest(baseline / "ledger.jsonl"), summary=run.digest(summary),
                    historical_driver=json.loads(summary.read_bytes())["driver"],
                    packet_runner=run.digest(Path(run.__file__)), runner=run.digest(Path(__file__)),
                    statuses=sorted(statuses), conformance="not-evaluated")
    pending = cohort(index, baseline, statuses, (0, 1))
    count = len(folders)
    reports = {}
    rows = {}
    for folder in folders:
        report = json.loads((folder / "diagnostics.json").read_bytes())
        number, total = report["partition"]
        if (type(number) is not int or type(total) is not int or total != count
                or not 0 <= number < count or number in reports):
            raise ValueError("duplicate or incomplete partitions")
        ledger = (folder / "diagnostics.jsonl").read_bytes()
        if (report["ledger"] != sha256(ledger).hexdigest()
                or any(report.get(k) != v for k, v in identity.items())):
            raise ValueError("different diagnostic inputs or ledger")
        group = []
        for row in map(json.loads, ledger.splitlines()):
            key = row["path"], row["mode"]
            if (key in rows or key not in pending or row["historical"] != pending[key]
                    or not any(run.partitions([(row,)], number, total))):
                raise ValueError("unexpected diagnostic record")
            rows[key] = row
            group.append(row)
        if any(report[k] != v for k, v in totals(group).items()):
            raise ValueError("incorrect partition counts")
        reports[number] = report["ledger"]
    if rows.keys() != pending.keys():
        raise ValueError("missing diagnostic records")
    ordered = []
    for case, mode, packet in run.linked_sources(archive, index):
        row = rows.pop((case["path"], mode), None)
        if row is None:
            continue
        attempts = replay_attempts(case, row["attempts"])
        if ("clock_reads" in attempts[0]) != (row["historical"] == "limit-fuel"):
            raise ValueError("clock counters must accompany paired fuel probes")
        if (row["packet"] != sha256(packet).hexdigest()
                or disposition(attempts) != row["disposition"]):
            raise ValueError("changed packet or disposition")
        ordered.append(row)
    if (rows or run.digest(host) != identity["driver"] or run.digest(summary) != identity["summary"]
            or run.digest(baseline / "ledger.jsonl") != identity["baseline"]):
        raise ValueError("incomplete replay or changed inputs")
    output.mkdir(parents=True, exist_ok=False)
    ledger = output / "diagnostics.jsonl"
    with ledger.open("x", encoding="utf8", newline="\n") as log:
        for row in ordered:
            print(json.dumps(row, sort_keys=True), file=log)
    regressions = regression_limits(baseline)
    changed = [row for row in ordered if (row["path"], row["mode"]) in regressions]
    original = None
    if changed and identity["driver"] == identity["historical_driver"]:
        with (baseline / "ledger.jsonl").open(encoding="utf8") as data:
            original = {(r["path"], r["mode"]): r["offset"] for r in map(json.loads, data)
                        if (r["path"], r["mode"]) in regressions}
    report = dict(identity, **totals(ordered), **resource_pressure(ordered),
                  regression_replays={**totals(changed), **regression_evidence(changed, original)},
                  inputs=[reports[i] for i in range(count)],
                  ledger=run.digest(ledger))
    (output / "diagnostics.json").write_text(json.dumps(report, indent=2), encoding="utf8")
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("archive", "index", "baseline", "host", "output"):
        parser.add_argument(name, type=Path)
    parser.add_argument("--status", action="append", choices=sorted(run.LIMITS))
    parser.add_argument("--jobs", type=int, choices=range(1, 9), default=1)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--merge", type=Path, nargs="+")
    mode.add_argument("--partition", nargs=2, type=int, default=(0, 1))
    args = parser.parse_args()
    operation = merge if args.merge else audit
    report = operation(args.archive, args.index, args.baseline, args.host.resolve(), args.output,
                       set(args.status or run.LIMITS), args.merge or args.partition,
                       **({} if args.merge else {"jobs": args.jobs}))
    print(json.dumps(report["primary"]))
    print(json.dumps(report["supplemental"]))
    print(json.dumps(report["dispositions"]))
    if report["dispositions"].get("unexpected") or report.get("regression_replays", {}).get("blocked"):
        raise SystemExit(1)
