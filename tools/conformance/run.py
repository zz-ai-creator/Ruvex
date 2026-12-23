"""Run the pinned Test262 matrix against a stateless out-of-process adapter.

This is a development ledger. An implementation with incomplete hosts,
harness support or edition classification cannot claim conformance.
"""
import argparse
from collections import Counter, defaultdict
import hashlib
import json
from pathlib import Path
import re
import struct
import subprocess
import tarfile
from time import perf_counter

from inventory import PIN

ROOT = Path(__file__).resolve().parents[2]

def check_output(path):
    """Permit CI scratch directories or a dedicated, ignored local subtree."""
    resolved = path.resolve()
    if resolved.is_relative_to(ROOT) and not resolved.is_relative_to(ROOT / "target" / "work"):
        raise ValueError("use target/work or an external output directory")


INDEX_DIGEST = "12a3c481ae236b0b7e0b0e03dbc1bbb35020a8b9f1e469e68ce4c1af981d3b74"
MODULE, ASYNC, HOST, RAW = 1, 2, 4, 8
GRAPH = 16
AGENT, NO_BLOCK = 32, 64
STRICT = b'"use strict";\n'
SHARD = 256
LIMITS = {"limit", "limit-syntax", "limit-compile", "limit-helper", "limit-link",
          "limit-storage", "limit-allocation", "limit-identity", "limit-work", "limit-fuel"}
STATUS = LIMITS | {
    "normal", "runtime-AsyncIncomplete", "runtime-Thrown", "runtime-Test262Error",
    "runtime-EvalError", "runtime-URIError", "runtime-AggregateError", "runtime-SuppressedError", "runtime-Error",
    "runtime-TypeError", "runtime-RangeError", "runtime-ReferenceError", "runtime-SyntaxError",
    "resolution-SyntaxError", "parse-SyntaxError", "storage-error", "invalid-bytecode", "harness-error", "unsupported-helper-runtime",
    "unsupported-module", "unsupported-async", "unsupported-host",
    "unsupported-runtime", "unsupported-realm", "unsupported-syntax", "unsupported-harness", "unsupported-compile",
}


def digest(file):
    return hashlib.sha256(file.read_bytes()).hexdigest()


def module_packet(payload, path, siblings):
    """Attach only same-directory module identities and unmodified file bytes."""
    entry = path.rsplit("/", 1)[-1]
    fields = [("./" + entry).encode()]
    for name, data in sorted(siblings.items()):
        if name != entry:
            fields.extend([("./" + name).encode(), data])
    return (bytes([payload[0] | GRAPH]) + payload[1:] +
            struct.pack("<I", len(fields) // 2) +
            b"".join(struct.pack("<I", len(item)) + item for item in fields))


# A fixture can refer back to an ordinary test module in a cycle.
# Keep literal same-directory edges only. Never open a path from guest text.
SIBLING = re.compile(rb"""(?:\bfrom|\bimport)\s*["']\./([^'"\\/\r\n]+\.js)["']""")


def module_siblings(payload, fixtures, siblings):
    if not siblings:
        return fixtures
    # Exclude the binary header and harness scripts from dependency discovery.
    length = struct.unpack_from("<I", payload, 5)[0]
    available = {**fixtures, **siblings}
    pending = [payload[9:9 + length]]
    reached = set()
    while pending:
        for raw in SIBLING.findall(pending.pop()):
            name = raw.decode("utf-8", errors="replace")
            if name in available and name not in reached:
                reached.add(name)
                pending.append(available[name])
    return {**fixtures, **{name: siblings[name] for name in reached if name in siblings}}


def linked_sources(archive, index, *, locales=()):
    if digest(archive) != PIN["archive_sha256"]:
        raise ValueError("incorrect archive")
    fixtures = defaultdict(dict)
    if digest(index) != INDEX_DIGEST:
        raise ValueError("incorrect case inventory")
    # Retain ordinary module sources only, never the complete script corpus.
    with index.open(encoding="utf-8") as entries:
        modules = {case["path"] for case in map(json.loads, entries) if "module" in case["modes"]}
    siblings = defaultdict(dict)
    prefix = "test262-" + PIN["revision"] + "/test/"
    with tarfile.open(archive, "r|gz") as stream:
        for member in stream:
            if not member.isfile() or not member.name.startswith(prefix):
                continue
            folder, _, name = member.name[len(prefix):].rpartition("/")
            folder = "test/" + folder
            if name.endswith(("_FIXTURE", "_FIXTURE.js", "_FIXTURE.json", "_FIXTURE.bin", "_FIXTURE.png", "_FIXTURE.txt")):
                fixtures[folder][name] = stream.extractfile(member).read()
            elif folder + "/" + name in modules:
                siblings[folder][name] = stream.extractfile(member).read()
    for case, mode, payload in sources(archive, index, locales=locales):
        if mode == "module" or b"import" in payload:
            path = case["path"]
            folder = path.rsplit("/", 1)[0]
            files = module_siblings(payload, fixtures[folder], siblings[folder]) if mode == "module" else fixtures[folder]
            payload = module_packet(payload, path, files)
        yield case, mode, payload


def sources(archive, index, *, locales=()):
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
                yield case, mode, packet(case, mode, data, prelude, locales=locales)
    if cases:
        raise ValueError("missing source files")


def packet(case, mode, data, prelude, *, locales=()):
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
    if {"CanBlockIsTrue", "CanBlockIsFalse"} & flags or any(b"$262.agent" in script for script in (data, *prelude)):
        bits |= AGENT
        if "CanBlockIsFalse" in flags:
            bits |= NO_BLOCK
    if case["scope"] == "host" or any(tag not in locales for tag in case["locale"]):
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
    if actual == "resolution-SyntaxError":
        if case["phase"] == "resolution" and case["error"] == "SyntaxError":
            return "resolution-match"
        return "mismatch"
    if actual == "parse-SyntaxError":
        if case["phase"] == "parse" and case["error"] == "SyntaxError":
            return "parse-match"
        return "mismatch"
    raise ValueError(actual)


def probe(host, batch, deadline, splits=None):
    remaining = deadline - perf_counter()
    if remaining <= 0:
        return [("unrun", 0)] * len(batch)
    try:
        proc = subprocess.run([host], input=b"".join(t[2] for t in batch),
                              capture_output=True, timeout=min(5.0, remaining))
    except subprocess.TimeoutExpired:
        # A slow shard gives no evidence about any single script. Split it
        # under the original deadline, without changing guest fuel or order.
        if len(batch) == 1 or perf_counter() >= deadline:
            return [("timeout", 0)] * len(batch)
        if splits is not None:
            splits.append(dict(first=batch[0][0]["path"], mode=batch[0][1], size=len(batch)))
        mid = len(batch) // 2
        return (probe(host, batch[:mid], deadline, splits)
                + probe(host, batch[mid:], deadline, splits))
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


def partitions(entries, number, total):
    if not 0 <= number < total:
        raise ValueError("invalid partition")
    for entry in entries:
        # Keep all modes of one script together, independent of archive order.
        if total == 1 or int(hashlib.sha256(entry[0]["path"].encode()).hexdigest(), 16) % total == number:
            yield entry


def evaluate(archive, index, host, output, *, number=0, total=1):
    deadline = perf_counter() + 265
    check_output(output)
    output.mkdir(parents=True, exist_ok=False)
    identity = {"pin": PIN, "index": INDEX_DIGEST, "driver": digest(host), "runner": digest(Path(__file__))}
    if total != 1:
        identity["partition"] = [number, total]
    counts, details, modes = Counter(), Counter(), Counter()
    by_scope = defaultdict(Counter)
    batch = []
    splits = []
    ledger = output / "ledger.jsonl"

    def flush():
        for (case, mode, _), (status, offset) in zip(batch, probe(host, batch, deadline, splits), strict=True):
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
        for entry in partitions(linked_sources(archive, index), number, total):
            # Blocking agents must not consume the subprocess deadline of
            # other scripts. Keep the same per-case fuel and shard deadline.
            agent = bool(entry[2][0] & AGENT)
            if agent and batch:
                flush()
            batch.append(entry)
            # Long Unicode scans and URI loops can exceed the process timeout
            # before a full batch returns. Preserve order and all guest limits.
            path = entry[0]["path"]
            slow = path.startswith(("test/built-ins/RegExp/property-escapes/",
                                    "test/built-ins/decodeURI", "test/built-ins/encodeURI"))
            if agent or len(batch) >= (min(32, SHARD) if slow else SHARD):
                flush()
        if batch:
            flush()
    if digest(host) != identity["driver"]:
        raise ValueError("host changed during run")
    summary = {**identity, "ledger": digest(ledger), "total": sum(counts.values()),
               "results": counts, "details": details, "modes": modes, "scopes": by_scope,
               "split_shards": splits, "conformance": "not-evaluated"}
    (output / "summary.json").write_text(json.dumps(summary, indent=2), encoding="utf8")
    print(json.dumps(summary, indent=2))
    return 1 if any(counts[k] for k in ["mismatch", "harness-error", "storage-error", "invalid-bytecode", "driver-error", "timeout", "unrun"]) else 2


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ["archive", "index", "host", "output"]:
        parser.add_argument(key, type=Path)
    parser.add_argument("--partition", type=int, nargs=2, metavar=("INDEX", "COUNT"), default=[0,1])
    args = parser.parse_args()
    raise SystemExit(evaluate(args.archive, args.index, args.host.resolve(), args.output, number=args.partition[0], total=args.partition[1]))
