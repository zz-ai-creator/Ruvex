"""Compare heap lifetimes independently of script execution timings."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess

import dispatch_probe
import op_baseline


FIELDS = set("fuel allocations peak_bytes collections reclaimed live_entries live_bytes "
             "retained_entries retained_bytes traced".split())


def cases():
    work = op_baseline.workloads("callbacks")
    for n in (0, 4, 16, 64, 256, 1024):
        prefix = f"new Array({n}).fill(1)."
        for name, script, expected in (
            ("empty", "length", n),
            ("native", "forEach(Boolean);42", 42),
            ("js", "forEach(x=>x);42", 42),
            ("native-filter", "filter(Boolean).length", n),
        ):
            work[f"{name}-{n}"] = (prefix + script, expected)
    return work


def parse(line):
    parts = line.split()
    fields = {key: int(value) for key, value in (pair.split("=") for pair in parts)}
    if (len(parts) != len(fields) or fields.keys() not in (FIELDS, FIELDS | {"snapshot_growths"})
            or min(fields.values()) < 0
            or fields["fuel"] == 0
            or fields["allocations"] != fields["reclaimed"] + fields["live_entries"]
            or fields["retained_entries"] > fields["live_entries"]
            or not fields["retained_bytes"] <= fields["live_bytes"] <= fields["peak_bytes"]):
        raise ValueError("invalid heap accounting")
    return fields


def measure(runner, work):
    data = "".join(f"{answer}\t{script}\n" for script, answer in work.values())
    identity = dispatch_probe.digest(runner)
    lines = subprocess.run([runner, "--heap"], input=data, stdout=subprocess.PIPE,
                           timeout=45, text=True, check=True).stdout.splitlines()
    if dispatch_probe.digest(runner) != identity:
        raise ValueError("runner changed")
    return dict(binary=identity, results={k: parse(v) for k, v in zip(work, lines, strict=True)})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("reference", type=Path)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("--node", default="node")
    args = parser.parse_args()
    if args.output.exists():
        parser.error("use a fresh output")
    work = cases()
    oracle = dispatch_probe.oracle(args.node, work)
    corpus = hashlib.sha256(json.dumps(work, sort_keys=True).encode()).hexdigest()
    a, b = (measure(path.resolve(strict=True), work) for path in (args.reference, args.candidate))
    if any(a["results"][k].keys() != b["results"][k].keys() for k in work):
        parser.error("use the same profiling features on both runners")
    changes = {k: {f: b["results"][k][f] - v for f, v in row.items()
                   if v != b["results"][k][f]} for k, row in a["results"].items()}
    with args.output.open("x", encoding="utf8") as out:
        json.dump(dict(corpus=corpus, oracle=oracle, reference=a, candidate=b,
                       changes=changes), out, indent=2)
    for key, delta in changes.items():
        if delta:
            print(key, delta)


if __name__ == "__main__":
    main()
