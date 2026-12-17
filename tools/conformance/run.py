"""Run the pinned Test262 matrix against a stateless out-of-process adapter.

This is a development ledger. An implementation with incomplete hosts,
harness support or edition classification cannot claim conformance.
"""
import argparse
from collections import Counter, defaultdict
import hashlib
import json
from pathlib import Path
import struct
import subprocess
import tarfile
from time import perf_counter

from inventory import PIN

ROOT = Path(__file__).resolve().parents[2]
INDEX_DIGEST = "12a3c481ae236b0b7e0b0e03dbc1bbb35020a8b9f1e469e68ce4c1af981d3b74"
MODULE, ASYNC, HOST, RAW = 1, 2, 4, 8
STRICT = b'"use strict";\n'
SHARD = 256
LIMITS = {"limit", "limit-syntax", "limit-compile", "limit-helper", "limit-link",
          "limit-storage", "limit-allocation", "limit-identity", "limit-work", "limit-fuel"}
STATUS = LIMITS | {
    "normal", "runtime-Thrown", "runtime-Test262Error", "runtime-TypeError", "runtime-RangeError", "runtime-ReferenceError", "runtime-SyntaxError",
    "parse-SyntaxError", "storage-error", "invalid-bytecode", "harness-error", "unsupported-helper-runtime",
    "unsupported-module", "unsupported-async", "unsupported-host",
    "unsupported-runtime", "unsupported-realm", "unsupported-syntax", "unsupported-harness", "unsupported-compile",
}


def digest(file):
    return hashlib.sha256(file.read_bytes()).hexdigest()


def sources(archive, index):
    if digest(archive) != PIN["archive_sha256"] or digest(index) != INDEX_DIGEST:
        raise ValueError("incorrect archive or case inventory")
    cases = {r["path"]: r for r in map(json.loads, index.read_bytes().splitlines())}
    prefix = "test262-" + PIN["revision"] + "/"
    harness = {}
    with tarfile.open(archive, "r|gz") as stream:
        for entry in stream:
            if not entry.isfile():
                continue
            path = entry.name.removeprefix(prefix)
            if path.startswith("harness/"):
                harness[path[len("harness/"):]] = stream.extractfile(entry).read()
            if path not in cases:
                continue
            case = cases.pop(path)
            data = stream.extractfile(entry).read()
            if hashlib.sha256(data).hexdigest() != case["sha256"]:
                raise ValueError("unexpected source bytes")
            prelude = [harness[file] for file in case["harness"]]
            for mode in case["modes"]:
                yield case, mode, packet(case, mode, data, prelude)
    if cases:
        raise ValueError("missing source files")


def packet(case, mode, data, prelude):
    if mode not in {"raw", "module", "sloppy", "strict"}:
        raise ValueError(mode)
    flags = set(case["flags"])
    if "raw" in flags and prelude:
        raise ValueError("raw test with harness")
    bits = MODULE if mode == "module" else 0
    if "async" in flags:
        bits |= ASYNC
    if "raw" in flags:
        bits |= RAW
    if case["locale"] or {"CanBlockIsTrue", "CanBlockIsFalse"} & flags or case["scope"] == "host":
        bits |= HOST
    if mode == "strict":
        data = STRICT + data
    return (struct.pack("<BI", bits, len(prelude)) +
            b"".join(struct.pack("<I", len(x)) + x for x in [data, *prelude]))


def classify(case, actual):
    if actual.startswith("unsupported-"):
        return "unsupported"
    if actual in LIMITS:
        return "limit"
    if actual in {"harness-error", "storage-error", "invalid-bytecode", "driver-error", "timeout", "unrun"}:
        return actual
    if actual == "normal":
        return "execution-match" if case["phase"] == "positive" else "mismatch"
    if actual.startswith("runtime-"):
        if case["phase"] == "runtime" and case["error"] == actual.removeprefix("runtime-"):
            return "execution-match"
        return "mismatch"
    if actual == "parse-SyntaxError":
        if case["phase"] == "parse" and case["error"] == "SyntaxError":
            return "parse-match"
        return "mismatch"
    raise ValueError(actual)


def probe(host, batch, deadline):
    remaining = deadline - perf_counter()
    if remaining <= 0:
        return [("unrun", 0)] * len(batch)
    try:
        proc = subprocess.run([host], input=b"".join(t[2] for t in batch),
                              capture_output=True, timeout=min(5.0, remaining))
    except subprocess.TimeoutExpired:
        return [("timeout", 0)] * len(batch)
    lines = proc.stdout.splitlines()
    if proc.returncode or len(lines) != len(batch):
        return [("driver-error", 0)] * len(batch)
    try:
        answers = []
        for line in lines:
            status, offset = line.decode("ascii").split()
            if status not in STATUS or not offset.isdecimal():
                raise ValueError("invalid wire data")
            answers.append((status, int(offset)))
        return answers
    except ValueError:
        return [("driver-error", 0)] * len(batch)


def evaluate(archive, index, host, output):
    deadline = perf_counter() + 265
    if output.resolve().is_relative_to(ROOT):
        raise ValueError("write raw evidence outside the repository")
    output.mkdir(parents=True, exist_ok=False)
    identity = {"pin": PIN, "index": INDEX_DIGEST, "driver": digest(host), "runner": digest(Path(__file__))}
    counts, details, modes = Counter(), Counter(), Counter()
    by_scope = defaultdict(Counter)
    batch = []
    ledger = output / "ledger.jsonl"

    def flush():
        for (case, mode, _), (status, offset) in zip(batch, probe(host, batch, deadline), strict=True):
            outcome = classify(case, status)
            counts[outcome] += 1
            modes[mode] += 1
            details[status] += 1
            by_scope[case["scope"]][outcome] += 1
            record = dict(path=case["path"], mode=mode, scope=case["scope"],
                          phase=case["phase"], error=case["error"], status=status,
                          offset=offset, outcome=outcome)
            print(json.dumps(record, sort_keys=True), file=log)
        log.flush()
        batch.clear()

    with ledger.open("x", encoding="utf8", newline="\n") as log:
        for entry in sources(archive, index):
            batch.append(entry)
            if len(batch) == SHARD:
                flush()
        if batch:
            flush()
    if digest(host) != identity["driver"]:
        raise ValueError("host changed during run")
    summary = {**identity, "ledger": digest(ledger), "total": sum(counts.values()),
               "results": counts, "details": details, "modes": modes, "scopes": by_scope,
               "conformance": "not-evaluated"}
    (output / "summary.json").write_text(json.dumps(summary, indent=2), encoding="utf8")
    print(json.dumps(summary, indent=2))
    return 1 if any(counts[k] for k in ["mismatch", "harness-error", "storage-error", "invalid-bytecode", "driver-error", "timeout", "unrun"]) else 2


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ["archive", "index", "host", "output"]:
        parser.add_argument(key, type=Path)
    args = parser.parse_args()
    raise SystemExit(evaluate(args.archive, args.index, args.host.resolve(), args.output))
