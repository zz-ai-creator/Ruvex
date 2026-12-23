"""Run relevant Test262 groups as a local diagnostic, never as full evidence."""
from collections import Counter
import json
from pathlib import Path
import sys
from time import perf_counter

import run
import compare


def check(root, host, prefixes):
    deadline = perf_counter() + 240
    baseline = root / "baseline"
    before = compare.load(baseline)[0] if baseline.is_dir() else {}
    counts = Counter()
    rows = {}
    batch = []

    def flush():
        for (case, mode, _), (status, _) in zip(batch, run.probe(host, batch, deadline), strict=True):
            result = run.classify(case, status)
            rows[case["path"], mode] = result
            counts[result] += 1
        batch.clear()

    paths = tuple("test/" + prefix for prefix in prefixes if not prefix.startswith("@"))
    realms = "@createRealm" in prefixes
    for entry in run.linked_sources(root / "tests.tar.gz", root / "cases.jsonl"):
        path = entry[0]["path"]
        if path.startswith(paths) or (realms and b"$262.createRealm" in entry[2]):
            batch.append(entry)
            if len(batch) == 32:
                flush()
    if batch:
        flush()
    regressions = compare.diff({k: before[k] for k in rows}, rows)["regressions"] if before else []
    print(json.dumps(dict(groups=prefixes, counts=counts, baseline=bool(before),
                          regressions=regressions), indent=2))
    return int(not rows or bool(regressions) or any(counts[k] for k in
               ("timeout", "unrun", "driver-error", "storage-error", "invalid-bytecode", "harness-error")))


if __name__ == "__main__":
    raise SystemExit(check(Path(sys.argv[1]), Path(sys.argv[2]).resolve(), sys.argv[3:]))
