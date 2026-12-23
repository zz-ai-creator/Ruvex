"""Run tagged Temporal review modes without changing the full Test262 ledger."""
import argparse
from collections import Counter
from itertools import batched
import json
from pathlib import Path
import sys
from time import perf_counter

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "tools/conformance"))
import run


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("host", type=Path)
    parser.add_argument("corpus", type=Path)
    args = parser.parse_args()
    index = args.corpus / "cases.jsonl"
    if run.digest(index) != run.INDEX_DIGEST:
        parser.error("case index changed")
    entries = run.linked_sources(args.corpus / "tests.tar.gz", index)
    selected = (entry for entry in entries if entry[0]["scope"] == "edition-review"
                and "Temporal" in entry[0]["features"])
    counts = Counter()
    for group in batched(selected, 64):
        results = run.probe(args.host.resolve(), group, perf_counter() + 90)
        for (case, mode, _), (status, _) in zip(group, results, strict=True):
            outcome = run.classify(case, status)
            counts[outcome] += 1
            print(json.dumps(dict(path=case["path"], mode=mode, outcome=outcome, status=status)))
    print(json.dumps(counts), file=sys.stderr)
    return int(not counts or any(not key.endswith("-match") for key in counts))


if __name__ == "__main__":
    raise SystemExit(main())
