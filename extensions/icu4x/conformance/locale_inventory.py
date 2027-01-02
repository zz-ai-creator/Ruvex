"""Check locale negotiation and bounded Intl execution without altering the paired core ledger."""
import argparse
from collections import Counter
from itertools import batched
import json
from pathlib import Path
from time import perf_counter

import bounded_intl
from probe import common_locales, limits, run, source_results


def evaluate(host, entry, first, bounded, deadline, *, all_intl=False):
    case, mode, packet = entry
    record = dict(path=case["path"], mode=mode, first=first,
                  outcome=run.classify(case, first["status"]))
    if not all_intl:
        if (bounded["status"], bounded["offset"]) != (first["status"], first["offset"]):
            raise ValueError(f"source-only divergence at {case['path']} {mode}")
        record["source_only"] = bounded
    if first["status"] == "limit-fuel":
        profile = "helper-source-resume" if all_intl else "standard-source-resume"
        replay = limits.measure(host, packet, profile, deadline)
        if not replay["pauses"] or replay["first_pc"] != first["offset"]:
            raise ValueError(f"initial suspension changed: {case['path']} {mode}")
        record["resume"] = replay
        record["resumed_outcome"] = run.classify(case, replay["status"])
    return record


def check_locale_selection(parts, expected, host_digest):
    """Require exact agreement with the paired host's deferred modes."""
    deferred = set()
    for part in parts:
        summary = json.loads((part / "summary.json").read_bytes())
        if summary["bundled"] != host_digest or summary["index"] != run.INDEX_DIGEST:
            raise ValueError("locale host or inventory changed")
        with (part / "ledger.jsonl").open(encoding="utf8") as rows:
            for row in map(json.loads, rows):
                if row["bundled"] == "unsupported-host" and row["locale"]:
                    key = row["path"], row["mode"]
                    if key in deferred:
                        raise ValueError("duplicate deferred locale mode")
                    deferred.add(key)
    if deferred != expected:
        raise ValueError("paired and negotiated locale modes differ")


def primary_intl(host, entries, expected, deadline):
    """Run the bundled host with no profile switches or fuel continuations."""
    rows = {}
    for batch in batched(entries, 32):
        for (case, mode, packet), (status, offset) in zip(
                batch, run.probe(host, batch, deadline), strict=True):
            key = case["path"], mode
            if key in rows or key not in expected:
                raise ValueError(f"unexpected primary mode {key}")
            row = dict(status=status, offset=offset, outcome=run.classify(case, status))
            if status == "limit-helper":
                # Offset identifies the helper, not a byte in the guest.
                start, end = bounded_intl.helper_span(case, packet, offset)
                row.update(helper=case["harness"][offset], helper_bytes=end - start)
            rows[key] = row
    if rows.keys() != expected:
        raise ValueError("missing primary Intl modes")
    return rows


def check_primary(row, diagnostic):
    # Only an oversized helper may change the first outcome or offset.
    if row["status"] != "limit-helper":
        if (row["status"], row["offset"]) != (diagnostic["status"], diagnostic["offset"]):
            raise ValueError("primary Intl and helper-source execution diverged")


def check_icu_only(host, entry, row, full, deadline):
    """Verify the independent host without crediting the full host's results."""
    case, mode, packet = entry
    status = row["status"]
    if status == "unsupported-runtime" and "Temporal" in case["features"]:
        return
    if (status, row["outcome"]) not in {("normal", "execution-match"), ("limit-fuel", "limit")}:
        raise ValueError(f"unexpected ICU4X-only status {status} at {case['path']} {mode}")
    # The same packet must reach the same point before any continuation.
    # A full host success must not conceal a new dependency on Temporal.
    if "Temporal" not in case["features"] and any(
            row[k] != full["primary"][k] for k in ("status", "offset")):
        raise ValueError(f"Intl primary divergence at {case['path']} {mode}")
    if status == "normal":
        return
    replay = bounded_intl.continue_task(host, packet, row["offset"], deadline)
    if run.classify(case, replay["status"]) != "execution-match":
        raise ValueError(f"unresolved ICU4X-only pause at {case['path']} {mode}")
    if full["primary"]["status"] == "limit-fuel":
        control = full["bounded"]["resume"]
        if any(replay[k] != control[k] for k in ("first_pc", "offset", "pauses", "used")):
            raise ValueError(f"provider fuel divergence at {case['path']} {mode}")
    row["resume"] = replay


def audit(host, corpus, output, parts=(), *, all_intl=False, icu_only=None):
    def selected_case(case):
        return case["scope"] == "intl" if all_intl else bool(case["locale"])

    identity = run.digest(host)
    if icu_only is not None:
        isolated = run.digest(icu_only)
        if not all_intl or isolated == identity:
            raise ValueError("ICU4X-only comparison requires two distinct Intl hosts")
    profile = "helper-source" if all_intl else "standard-source"
    index = corpus / "cases.jsonl"
    if run.digest(index) != run.INDEX_DIGEST:
        raise ValueError("unexpected inventory")
    expected = set()
    tags = set()
    with index.open(encoding="utf8") as source:
        for case in map(json.loads, source):
            if selected_case(case):
                tags.update(case["locale"])
                expected.update((case["path"], mode) for mode in case["modes"])
    if parts:
        check_locale_selection(parts, expected, identity)
    deadline = perf_counter() + 240
    available = common_locales(tags, icu_only or host, host, deadline)
    if not expected or tags != available:
        raise ValueError(f"incomplete locale negotiation: {sorted(tags - available)}")

    def selected():
        entries = run.linked_sources(corpus / "tests.tar.gz", index, locales=available)
        return (entry for entry in entries if selected_case(entry[0]))

    extra = {}
    recovered = []
    if all_intl:
        primary = primary_intl(host, selected(), expected, deadline)
        extra["primary"] = Counter(row["status"] for row in primary.values())
        if icu_only is not None:
            standalone = primary_intl(icu_only, selected(), expected, perf_counter() + 240)
            extra["icu_only_host"] = isolated
            extra["icu_only"] = Counter(r["status"] for r in standalone.values())
        # The separate diagnostic pass retains its own runner deadline.
        deadline = perf_counter() + 240
    first = Counter()
    resumed = Counter()
    with output.open("w", encoding="utf8") as ledger:
        for batch in batched(selected(), 32):
            bounded = [None] * len(batch) if all_intl else source_results(host, batch, deadline, "source-only")
            results = source_results(host, batch, deadline, profile)
            for entry, result, control in zip(batch, results, bounded, strict=True):
                record = evaluate(host, entry, result, control, deadline, all_intl=all_intl)
                key = record["path"], record["mode"]
                expected.remove(key)
                if all_intl:
                    record["primary"] = primary[key]
                    check_primary(primary[key], result)
                    if primary[key]["status"] in {"limit-helper", "limit-fuel"}:
                        record["bounded"] = bounded_intl.recover(host, entry, record, deadline)
                        recovered.append(record["bounded"])
                    if icu_only is not None:
                        check_icu_only(icu_only, entry, standalone[key], record, deadline)
                        record["icu_only"] = standalone[key]
                first[record["outcome"]] += 1
                if "resume" in record:
                    resumed[record["resumed_outcome"]] += 1
                print(json.dumps(record), file=ledger)
    if all_intl:
        extra["bounded"] = bounded_intl.summary(recovered)
    if icu_only is not None and isolated != run.digest(icu_only):
        raise ValueError("ICU4X-only host changed")
    if expected or identity != run.digest(host):
        raise ValueError("missing locale modes or host changed")
    return dict(index=run.INDEX_DIGEST, host=identity, ledger=run.digest(output),
                locales=sorted(tags), modes=first.total(), resumed=resumed,
                **extra, **{profile.replace("-", "_"): first})


# Keep the pinned corpus first-pass budget visible even when a replay succeeds.
MAX_RESUMED = 6
# The complete inventory also includes modes without a requested locale.
MAX_INTL_RESUMED = 8


def accepted(summary, *, all_intl=False):
    first = summary["helper_source" if all_intl else "standard_source"]
    resumed = summary["resumed"]
    if all_intl:
        primary = summary["primary"]
        if "icu_only" in summary:
            isolated = summary["icu_only"]
            if (not summary.get("icu_only_host") or summary["icu_only_host"] == summary.get("host")
                    or set(isolated) - {"normal", "unsupported-runtime", "limit-fuel"}
                    or sum(isolated.values()) != summary["modes"]
                    or isolated.get("limit-fuel", 0) > MAX_INTL_RESUMED):
                return False
        bounded = summary["bounded"]
        if (bounded.get("segmented", 0) != primary.get("limit-helper", 0)
                or bounded.get("execution-match", 0) != primary.get("limit-helper", 0) + primary.get("limit-fuel", 0)
                or not primary.get("limit-fuel", 0) <= bounded.get("continued", 0) <= MAX_INTL_RESUMED
                or bounded.get("max_resumes", 0) > 7):
            return False
        if (set(primary) - {"normal", "limit-helper", "limit-fuel"}
                or sum(primary.values()) != summary["modes"]
                or primary.get("limit-fuel", 0) > first.get("limit", 0)):
            return False
    cap = MAX_INTL_RESUMED if all_intl else MAX_RESUMED
    return (first.get("limit", 0) <= cap
            and 0 < summary["modes"] == sum(first.values()) == first.get("execution-match", 0) + first.get("limit", 0)
            and first.get("limit", 0) == sum(resumed.values()) == resumed.get("execution-match", 0))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("host", "corpus", "ledger"):
        parser.add_argument(key, type=Path)
    scope = parser.add_mutually_exclusive_group()
    scope.add_argument("--all-intl", action="store_true",
                       help="run the entire Intl inventory with separate harness source limits")
    scope.add_argument("--provider-parts", nargs="+", type=Path, default=[])
    parser.add_argument("--icu-only-host", type=Path,
                        help="also run all Intl modes without the Temporal provider")
    args = parser.parse_args()
    result = audit(args.host.resolve(), args.corpus, args.ledger, args.provider_parts,
                   all_intl=args.all_intl, icu_only=args.icu_only_host)
    print(json.dumps(result, sort_keys=True))
    if not accepted(result, all_intl=args.all_intl):
        raise SystemExit("locale verification failed")
