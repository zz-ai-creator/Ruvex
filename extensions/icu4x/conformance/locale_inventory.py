"""Check explicit locale requirements without altering the paired core ledger."""
import argparse
from collections import Counter
from itertools import batched
import json
from pathlib import Path
from time import perf_counter

from probe import common_locales, limits, run, source_results


def evaluate(host, entry, first, bounded, deadline):
    case, mode, packet = entry
    if (bounded["status"], bounded["offset"]) != (first["status"], first["offset"]):
        raise ValueError(f"source-only divergence at {case['path']} {mode}")
    record = dict(path=case["path"], mode=mode, first=first, source_only=bounded,
                  outcome=run.classify(case, first["status"]))
    if first["status"] == "limit-fuel":
        replay = limits.measure(host, packet, "standard-source-resume", deadline)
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


def audit(host, corpus, output, parts=()):
    index = corpus / "cases.jsonl"
    if run.digest(index) != run.INDEX_DIGEST:
        raise ValueError("unexpected inventory")
    expected = set()
    tags = set()
    with index.open(encoding="utf8") as source:
        for case in map(json.loads, source):
            if case["locale"]:
                tags.update(case["locale"])
                expected.update((case["path"], mode) for mode in case["modes"])
    if parts:
        check_locale_selection(parts, expected, run.digest(host))
    deadline = perf_counter() + 240
    available = common_locales(tags, host, host, deadline)
    if not expected or tags != available:
        raise ValueError(f"incomplete locale negotiation: {sorted(tags - available)}")
    entries = run.linked_sources(corpus / "tests.tar.gz", index, locales=available)
    selected = (entry for entry in entries if entry[0]["locale"])
    first = Counter()
    resumed = Counter()
    with output.open("w", encoding="utf8") as ledger:
        for batch in batched(selected, 32):
            bounded = source_results(host, batch, deadline, "source-only")
            results = source_results(host, batch, deadline, "standard-source")
            for entry, result, control in zip(batch, results, bounded, strict=True):
                record = evaluate(host, entry, result, control, deadline)
                expected.remove((record["path"], record["mode"]))
                first[record["outcome"]] += 1
                if "resume" in record:
                    resumed[record["resumed_outcome"]] += 1
                print(json.dumps(record), file=ledger)
    if expected:
        raise ValueError("missing locale modes")
    return dict(index=run.INDEX_DIGEST, host=run.digest(host), ledger=run.digest(output),
                locales=sorted(tags), modes=first.total(), standard_source=first, resumed=resumed)


# Keep the pinned corpus first-pass budget visible even when a replay succeeds.
MAX_RESUMED = 6


def accepted(summary):
    first, resumed = summary["standard_source"], summary["resumed"]
    return (first.get("limit", 0) <= MAX_RESUMED
            and 0 < summary["modes"] == sum(first.values()) == first.get("execution-match", 0) + first.get("limit", 0)
            and first.get("limit", 0) == sum(resumed.values()) == resumed.get("execution-match", 0))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    for key in ("host", "corpus", "ledger"):
        parser.add_argument(key, type=Path)
    parser.add_argument("--provider-parts", nargs="+", type=Path, default=[])
    args = parser.parse_args()
    result = audit(args.host.resolve(), args.corpus, args.ledger, args.provider_parts)
    print(json.dumps(result, sort_keys=True))
    if not accepted(result):
        raise SystemExit("explicit locale verification failed")
