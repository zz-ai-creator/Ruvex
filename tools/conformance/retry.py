"""Retry only unfinished modes under the identical host, runner and input pin."""
import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path
from time import perf_counter
import run


def retry(archive, index, host, previous, output):
    deadline = perf_counter() + 265
    meta = json.loads((previous / "summary.json").read_bytes())
    ledger = previous / "ledger.jsonl"
    identity = dict(pin=run.PIN, index=run.INDEX_DIGEST, driver=run.digest(host),
                    runner=run.digest(Path(run.__file__)), ledger=run.digest(ledger))
    if any(meta[k] != v for k, v in identity.items()):
        raise ValueError("changed inputs")
    number, total = meta["partition"]
    pending = []
    rows = {}
    for row in map(json.loads, ledger.read_bytes().splitlines()):
        key = row["path"], row["mode"]
        if key in rows:
            raise ValueError("duplicate record")
        rows[key] = row
    if len(rows) != meta["total"]:
        raise ValueError("incomplete ledger")
    for case, mode, payload in run.partitions(run.linked_sources(archive, index), number, total):
        if rows[case["path"], mode]["status"] in ("timeout", "unrun"):
            pending.append((case, mode, payload))
    if not pending:
        raise ValueError("nothing to retry")
    for start in range(0, len(pending), 32):
        batch = pending[start:start+32]
        results = run.probe(host, batch, deadline, meta["split_shards"])
        for (case, mode, _), (status, offset) in zip(batch, results, strict=True):
            rows[case["path"], mode].update(status=status, offset=offset, outcome=run.classify(case, status))
    if run.digest(host) != meta["driver"]:
        raise ValueError("host changed")
    run.check_output(output)
    output.mkdir(parents=True, exist_ok=False)
    ledger = output / "ledger.jsonl"
    scopes = defaultdict(Counter)
    with ledger.open("x", encoding="utf8", newline="\n") as log:
        for row in rows.values():
            print(json.dumps(row, sort_keys=True), file=log)
            scopes[row["scope"]][row["outcome"]] += 1
    meta.update(scopes=scopes, previous=meta["ledger"], retried=len(pending), ledger=run.digest(ledger),
                results=Counter(row["outcome"] for row in rows.values()),
                details=Counter(row["status"] for row in rows.values()))
    (output / "summary.json").write_text(json.dumps(meta, indent=2), encoding="utf8")
    print(meta["retried"], meta["results"])
    return int(any(meta["results"][k] for k in ("timeout","unrun","driver-error","storage-error","invalid-bytecode","harness-error")))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ["archive","index","host","previous","output"]:
        parser.add_argument(key, type=Path)
    args = parser.parse_args()
    raise SystemExit(retry(args.archive, args.index, args.host.resolve(), args.previous, args.output))
