"""Local immutable operation evidence. Legacy imports are never pass credits."""
import argparse
import hashlib
import json
from pathlib import Path
import sqlite3

import op_baseline as ops


def canonical(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":"), allow_nan=False).encode()


def database(root, suite):
    if suite not in ops.SUITES:
        raise ValueError("unknown measurement suite")
    return root / ("history.sqlite3" if suite == "frozen" else f"history-{suite}.sqlite3")


def archive(db, folders, adapters, *, suite="frozen"):
    # Reproduce scores from complete raw trials, never from a submitted summary.
    rows = []
    report = ops.verify(folders, adapters, evidence=rows, suite=suite)
    rows.sort(key=lambda row: (row["trial"], row["case"], row["engine"]))
    protocol = report.get("session", {}).get("protocol", "op-legacy-1")
    payload = canonical(dict(protocol=protocol, eligibility="historical",
                             report=report, rows=rows))
    key = hashlib.sha256(payload).hexdigest()
    with db:
        db.execute("CREATE TABLE IF NOT EXISTS evidence (digest TEXT PRIMARY KEY, payload BLOB NOT NULL)")
        for action in ("update", "delete"):
            db.execute(f"CREATE TRIGGER IF NOT EXISTS deny_{action} BEFORE {action} ON evidence "
                       "BEGIN SELECT RAISE(ABORT, 'immutable evidence'); END")
        db.execute("INSERT INTO evidence VALUES (?, ?) ON CONFLICT DO NOTHING", (key, payload))
        if db.execute("SELECT payload FROM evidence WHERE digest=?", (key,)).fetchone()[0] != payload:
            raise ValueError("corrupt historical evidence")
    return key


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("adapters", nargs="+", help="adapter stems in fixed role order")
    parser.add_argument("--folders", type=Path, nargs="+", required=True)
    parser.add_argument("--suite", choices=ops.SUITES, default="frozen")
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[1] / "target" / "benchmarks"
    root.mkdir(parents=True, exist_ok=True)
    db = sqlite3.connect(database(root, args.suite))
    try:
        print(archive(db, args.folders, args.adapters, suite=args.suite))
    finally:
        db.close()


if __name__ == "__main__":
    main()
