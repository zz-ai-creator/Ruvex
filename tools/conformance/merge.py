"""Validate and combine disjoint Test262 partitions into a complete ledger."""
import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path
import run


def merge(index, folders, output):
    if run.digest(index) != run.INDEX_DIGEST:
        raise ValueError("inventory mismatch")
    expected = {(case["path"], mode): case for case in map(json.loads, index.read_bytes().splitlines())
                for mode in case["modes"]}
    seen, rows, splits, inputs = set(), {}, [], []
    driver = None
    for folder in folders:
        meta = json.loads((folder / "summary.json").read_bytes())
        number, total = meta["partition"]
        if total != len(folders) or number in seen or not 0 <= number < total:
            raise ValueError("partition mismatch")
        seen.add(number)
        ledger = folder / "ledger.jsonl"
        driver = driver or meta["driver"]
        identity = dict(pin=run.PIN, index=run.INDEX_DIGEST, driver=driver, runner=run.digest(Path(run.__file__)))
        if any(meta[k] != v for k, v in identity.items()) or run.digest(ledger) != meta["ledger"]:
            raise ValueError("inconsistent partition")
        inputs.append({k: meta[k] for k in ("partition","ledger","retried","previous") if k in meta})
        splits.extend(meta["split_shards"])
        for row in map(json.loads, ledger.read_bytes().splitlines()):
            key = row["path"], row["mode"]
            case = expected[key]
            if (row["status"] not in run.STATUS or key in rows or not list(run.partitions([(case,)], number, total))
                    or any(row[k] != case[k] for k in ("phase", "scope", "error"))
                    or row["outcome"] != run.classify(case, row["status"])):
                raise ValueError("invalid record")
            rows[key] = row
    if not seen or rows.keys() != expected.keys():
        raise ValueError("incomplete inventory")
    if any(row["status"] in ("unrun", "timeout") for row in rows.values()):
        raise ValueError("retry unfinished partitions before merging")
    run.check_output(output)
    output.mkdir(parents=True, exist_ok=False)
    ledger = output / "ledger.jsonl"
    scopes = defaultdict(Counter)
    with ledger.open("x", encoding="utf8", newline="\n") as log:
        for key in sorted(rows):
            row = rows[key]
            print(json.dumps(row, sort_keys=True), file=log)
            scopes[row["scope"]][row["outcome"]] += 1
    summary = dict(identity, inputs=inputs, ledger=run.digest(ledger), total=len(rows), scopes=scopes,
                   split_shards=splits, conformance="not-evaluated")
    for name, field in [("results", "outcome"), ("details", "status"), ("modes", "mode")]:
        summary[name] = Counter(row[field] for row in rows.values())
    (output / "summary.json").write_text(json.dumps(summary, indent=2), encoding="utf8")
    return summary


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("index", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("folders", nargs="+", type=Path)
    args = parser.parse_args()
    results = merge(args.index, args.folders, args.output)["results"]
    print(results)
    raise SystemExit(1 if any(results[k] for k in ("mismatch", "harness-error", "storage-error",
        "invalid-bytecode", "driver-error", "timeout", "unrun")) else 2)
