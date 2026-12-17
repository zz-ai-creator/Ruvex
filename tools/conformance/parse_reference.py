"""Replay each matched Script parse-negative input in a separate reference process."""
import argparse
from collections import Counter
from hashlib import sha256
import json
from pathlib import Path
import shutil
from struct import unpack_from
import subprocess
from time import perf_counter

import compare
import run

# Parse only. Test source is data delivered over stdin and never executed.
DRIVER = """
const vm = require('node:vm');
const source = JSON.parse(require('node:fs').readFileSync(0, 'utf8'));
const results = source.map(s => {
    try { new vm.Script(s); return 'accepted'; }
    catch (e) { return e.name; }
});
process.stdout.write(JSON.stringify(results));
"""


def extract(case, mode, packet):
    if mode == "module" or (packet[0] & run.MODULE):
        raise ValueError("a Script compiler cannot check a module")
    if (case["phase"], case["error"]) != ("parse", "SyntaxError"):
        raise ValueError("expected parse-negative case")
    n = unpack_from("<I", packet, 5)[0]
    if 9+n > len(packet):
        raise ValueError("truncated source")
    return packet[9:9+n].decode("utf8")


def replay(archive, inventory, candidate, node, output):
    deadline = perf_counter()+255
    if output.resolve().is_relative_to(run.ROOT):
        raise ValueError("store local evidence outside the repository")
    outcomes, _ = compare.load(candidate)
    pending = {key for key, value in outcomes.items() if value == "parse-match"}
    if not pending:
        raise ValueError("empty match set")
    output.mkdir(parents=True, exist_ok=False)
    counts = Counter()
    batch = []
    ledger = output / "parse.jsonl"

    def flush(log):
        if not batch:
            return
        remaining = deadline - perf_counter()
        if remaining <= 0:
            raise TimeoutError("parse review timed out")
        result = subprocess.run([node, "-e", DRIVER], check=True, capture_output=True,
                                input=json.dumps([src for _, _, src in batch]).encode(),
                                timeout=min(remaining, 10))
        rows = json.loads(result.stdout)
        if (result.stderr or not isinstance(rows, list) or len(rows) != len(batch)
                or not all(isinstance(item, str) for item in rows)):
            raise ValueError("invalid reference reply")
        for (path, mode, source), value in zip(batch, rows):
            counts[value] += 1
            print(json.dumps(dict(path=path, mode=mode, result=value,
                                  delivered=sha256(source.encode("utf8")).hexdigest())), file=log)
        batch.clear()

    with ledger.open("x", encoding="utf8") as log:
        for case, mode, packet in run.sources(archive, inventory):
            key = case["path"], mode
            if key not in pending:
                continue
            pending.remove(key)
            batch.append((*key, extract(case, mode, packet)))
            if len(batch) == 64:
                flush(log)
        flush(log)
    if pending:
        raise ValueError("archive did not reproduce the full match set")
    summary = dict(index=run.INDEX_DIGEST, candidate=run.digest(candidate / "ledger.jsonl"),
                   node=run.digest(node), driver=run.digest(Path(__file__)),
                   counts=counts, ledger=run.digest(ledger))
    (output / "summary.json").write_text(json.dumps(summary, indent=2), encoding="utf8")
    print(json.dumps(summary))
    return set(counts) == {"SyntaxError"}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("archive", "inventory", "candidate", "output"):
        parser.add_argument(name, type=Path)
    parser.add_argument("--node", default="node")
    args = parser.parse_args()
    engine = shutil.which(args.node)
    if not engine:
        parser.error("missing Node executable")
    ok = replay(args.archive, args.inventory, args.candidate, Path(engine), args.output)
    raise SystemExit(0 if ok else 1)
