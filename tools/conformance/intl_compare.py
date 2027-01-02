"""Join the two primary Intl runs without changing either acceptance ledger."""
import argparse
from collections import Counter
import json
from pathlib import Path

import compare
import run
import trend


def regression_keys(outcomes, delta):
    keys = set()
    faults = Counter()
    lost = 0
    for row in delta["regressions"]:
        key = row["path"], row["mode"]
        before, after = row["before"], row["after"]
        if key in keys or key not in outcomes or outcomes[key] != after or before == after:
            raise ValueError(f"inconsistent regression record {key}")
        if before in compare.MATCHES:
            lost += 1
        elif after in compare.FAULTS and before not in compare.FAULTS:
            faults[after] += 1
        else:
            raise ValueError(f"invalid regression transition {key}")
        keys.add(key)
    if (delta["total"] != len(outcomes) or lost != delta["lost_matches"]
            or faults != delta["new_faults"]):
        raise ValueError("incomplete regression counts")
    return keys


def helper_transitions(core, details, frozen):
    # Follow the original oversized helper cohort even when a successful
    # compilation now exposes a runtime exception rather than a source limit.
    return Counter(details[k] for k in core if frozen.get(k) == ["limit", "limit-helper"])


def compare_primary(core, regressions, rows, details, *, paired=False):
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
        other = "unmeasured"
        if paired:
            isolated = row.get("icu_only", {})
            other = isolated.get("status")
            allowed = {"normal": "execution-match", "limit-fuel": "limit",
                       "unsupported-runtime": "unsupported"}
            if other not in allowed or isolated.get("outcome") != allowed[other]:
                raise ValueError(f"invalid ICU4X-only primary result {key}")
        if core[key] in compare.MATCHES and (status != "normal" or paired and other != "normal"):
            losses.append(key)
        detail = details[key] if key in regressions else "none"
        groups[core[key], detail, other, status] += 1
    if remaining or not core:
        raise ValueError("incomplete Intl matrix")
    return groups, losses


def verify_split(delta, scopes):
    core, intl = trend.split_regressions(delta["regressions"], scopes)
    if (delta.get("intl_gate_count") != len(intl) or delta["blocking_count"] != len(core)
            or delta["deferred_count"] != 0):
        raise ValueError("inconsistent core and Intl gate assignment")
    return {(r["path"], r["mode"]) for r in intl}


def primary_failures(rows):
    # The full host owns every Intl mode. ICU4X alone also has to finish
    # where it supports the operation. Never substitute a bounded result.
    for row in rows:
        if (row["primary"]["status"] != "normal"
                or row["icu_only"]["status"] == "limit-fuel"):
            yield row["path"], row["mode"]


def report(core_dir, provider_dir, *, require_icu_only=False, accept_intl=False):
    scopes = {}
    outcomes, details = compare.load(core_dir, scopes=scopes)
    core = {key: result for key, result in outcomes.items() if scopes[key] == "intl"}
    if any(details[key] == "limit-helper" for key in core):
        raise ValueError("unexpected core Intl helper limit")
    delta = json.loads((core_dir / "trend.json").read_bytes())["delta"]
    regressions = regression_keys(outcomes, delta)
    summary = json.loads((provider_dir / "intl-summary.json").read_bytes())
    ledger = provider_dir / "intl-modes.jsonl"
    if (summary["index"] != run.INDEX_DIGEST or summary["modes"] != len(core)
            or run.digest(ledger) != summary["ledger"]):
        raise ValueError("Intl inventory or ledger changed")
    paired = "icu_only" in summary
    if (require_icu_only or accept_intl) and not paired:
        raise ValueError("missing ICU4X-only inventory")
    if paired and (not summary.get("icu_only_host") or summary["icu_only_host"] == summary["host"]):
        raise ValueError("expected distinct provider hosts")
    with ledger.open(encoding="utf8") as data:
        rows = list(map(json.loads, data))
    groups, losses = compare_primary(core, regressions, rows, details, paired=paired)
    totals = Counter()
    isolated = Counter()
    for (_, _, other, status), count in groups.items():
        isolated[other] += count
        totals[status] += count
    if totals != summary["primary"] or (paired and isolated != summary["icu_only"]):
        raise ValueError("inconsistent Intl primary counts")
    print("### Intl under the same resource limits")
    print("Core matches remain protected. Replays are excluded.\n")
    print("| Core outcome | Core regression status | ICU4X only | ICU4X + Temporal | Modes |")
    print("|---|---|---|---|---:|")
    for (before, detail, other, status), count in sorted(groups.items()):
        print(f"| {before} | {detail} | {other} | {status} | {count} |")
    helpers = helper_transitions(core, details, trend.frozen_modes())
    if helpers:
        print(f"\nFormer Intl helper limits ({helpers.total()} modes), current core statuses")
        for status, count in sorted(helpers.items()):
            print(f"- {status} {count}")
    for path, mode in losses:
        print(f"\nLost core match in provider primary comparison `{path}` {mode}")
    if accept_intl:
        assigned = verify_split(delta, scopes)
        failures = set(primary_failures(rows))
        print(f"\nIntl primary blockers {len(failures)} of {len(core)}. "
              f"Of {len(assigned)} newly executable core mismatches, "
              f"{len(assigned - failures)} matched under the extension gate.")
        for path, mode in sorted(failures):
            print(f"- Intl primary limit `{path}` {mode}")
        return int(bool(losses or failures))
    return int(bool(losses))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("core", type=Path)
    parser.add_argument("provider", type=Path)
    parser.add_argument("--require-icu-only", action="store_true")
    parser.add_argument("--accept-intl", action="store_true",
                        help="require both hosts and first-slice Intl acceptance")
    args = parser.parse_args()
    raise SystemExit(report(args.core, args.provider, require_icu_only=args.require_icu_only,
                            accept_intl=args.accept_intl))
