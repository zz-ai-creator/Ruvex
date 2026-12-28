"""Compare two independently compiled hosts on the same pinned source cases."""
import argparse
from collections import Counter
from itertools import islice
import json
from pathlib import Path
from time import perf_counter

import run
from edition import REVIEW_RULES


def compare(hosts, archive, index, prefixes):
    deadline = perf_counter()+260
    hashes = [run.digest(p) for p in hosts]
    if len(set(hashes)) != 2:
        raise ValueError("expected distinct builds")
    entries = (e for e in run.linked_sources(archive, index)
               if e[0]["path"].startswith(tuple(prefixes)))
    totals = [Counter(), Counter()]
    changes = []
    shared_mismatches = []
    by_scope = {}
    shared_limits = []
    seen = set()
    while batch := list(islice(entries, 32)):
        outputs = [run.probe(host, batch, deadline) for host in hosts]
        for (case, mode, _), (a, _), (b, _) in zip(batch, *outputs, strict=True):
            key = (case["path"], mode)
            if key in seen:
                raise ValueError("duplicate case")
            seen.add(key)
            scope = case.get("scope", "unclassified")
            scoped = by_scope.setdefault(scope, [Counter(), Counter()])
            for counter, subset, status in zip(totals, scoped, (a, b), strict=True):
                if status in {"timeout", "unrun", "driver-error", "invalid-bytecode", "storage-error"}:
                    raise ValueError("incomplete execution: "+status)
                category = run.classify(case, status)
                counter[category] += 1
                subset[category] += 1
            if a != b:
                changes.append([*key, a, b])
            elif a in run.LIMITS:
                shared_limits.append([*key, a])
            elif run.classify(case, a) == "mismatch":
                shared_mismatches.append([*key, a])
    if not seen or any(not any(p.startswith(prefix) for p,_ in seen) for prefix in prefixes):
        raise ValueError("empty test scope")
    if hashes != [run.digest(p) for p in hosts]:
        raise ValueError("binary changed")
    return dict(hosts=hashes, inventory=run.INDEX_DIGEST, scopes=prefixes,
                cases=len(seen), totals=totals, by_scope=by_scope, changes=changes,
                shared_mismatches=shared_mismatches, shared_limits=shared_limits,
                # Annotate known review cases without suppressing failures or differences.
                edition_review=[[path, mode, status, REVIEW_RULES[path]]
                                for path, mode, status in shared_mismatches if path in REVIEW_RULES])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("hosts", nargs=2, type=Path)
    parser.add_argument("archive", type=Path)
    parser.add_argument("index", type=Path)
    parser.add_argument("prefixes", nargs="+")
    args = parser.parse_args()
    report = compare(args.hosts, args.archive, args.index, args.prefixes)
    print(json.dumps(report, indent=2))
    raise SystemExit(int(bool(report["changes"])))
