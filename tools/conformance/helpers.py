"""Probe compilation of unmodified Test262 helpers outside the case ledger."""
import argparse
from collections import Counter
import json
from pathlib import Path
import re
import subprocess
import tarfile
import tempfile
from time import perf_counter

import run


def diagnostic(data, stderr):
    text = stderr.decode("ascii").strip()
    syntax = re.fullmatch(r"Syntax\(Error \{ at: (\d+), kind: ([a-zA-Z]+) \}\)", text)
    compiler = re.fullmatch(r"(Unsupported|Limit)\(Span \{ start: (\d+), end: (\d+) \}\)", text)
    if syntax:
        outcome, offset = syntax[2], int(syntax[1])
    elif compiler and int(compiler[2]) <= int(compiler[3]) <= len(data):
        outcome, offset = compiler[1], int(compiler[2])
    elif text == "input exceeds byte limit":
        return {"result": "cli-size-limit"}
    else:
        raise ValueError("unexpected compiler diagnostic")
    if offset > len(data):
        raise ValueError("offset outside source")
    token = re.match(rb"[A-Za-z_$][A-Za-z_$0-9]*", data[offset:])
    return {"result": outcome, "offset": offset, "line": 1 + data[:offset].count(b"\n"),
            "token": (token[0] if token else data[offset:offset+1]).decode("ascii", "replace")}


def inspect(binary, archive, index):
    start = perf_counter()
    if run.digest(archive) != run.PIN["archive_sha256"] or run.digest(index) != run.INDEX_DIGEST:
        raise ValueError("incorrect archive or case inventory")
    counts = Counter()
    for case in map(json.loads, index.read_bytes().splitlines()):
        for name in set(case["harness"]):
            counts[name] += len(case["modes"])
    prefix = "test262-" + run.PIN["revision"] + "/harness/"
    records = {}
    identity = run.digest(binary)
    with tarfile.open(archive, "r|gz") as stream, tempfile.TemporaryDirectory() as tmp:
        source = Path(tmp) / "helper.js"
        for entry in stream:
            name = entry.name.removeprefix(prefix)
            if not entry.isfile() or not entry.name.startswith(prefix) or name not in counts:
                continue
            if name in records:
                raise ValueError("duplicate helper")
            data = stream.extractfile(entry).read()
            source.write_bytes(data)
            output = Path(tmp) / f"{len(records)}.rvbc"
            if perf_counter()-start > 240:
                raise TimeoutError("helper batch expired")
            proc = subprocess.run([binary, "compile", source, "-o", output],
                                  capture_output=True, timeout=5)
            if proc.stdout or proc.returncode not in (0, 1):
                raise ValueError("unexpected compiler exit")
            if proc.returncode == 1 and not output.exists():
                result = diagnostic(data, proc.stderr)
            elif proc.returncode == 0 and not proc.stderr and output.is_file():
                result = {"result": "compiled"}
            else:
                raise ValueError("inconsistent compiler result")
            records[name] = {"requested_modes": counts[name], "source_sha256": run.digest(source),
                             **result}
            if len(records) == len(counts):
                break
    if records.keys() != counts.keys() or identity != run.digest(binary):
        raise ValueError("incomplete or inconsistent probe")
    return {"pin": run.PIN, "inventory": run.INDEX_DIGEST, "cli": identity,
            "helpers": records, "executed": False}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ["binary", "archive", "inventory"]:
        parser.add_argument(key, type=Path)
    opts = parser.parse_args()
    print(json.dumps(inspect(opts.binary.resolve(), opts.archive, opts.inventory),
                     indent=2, sort_keys=True))
