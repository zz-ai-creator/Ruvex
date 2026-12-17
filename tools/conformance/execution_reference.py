"""Replay executed synchronous Scripts from the pinned inventory in fresh V8 realms."""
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

# Only replay the pinned corpus. A vm context is not a security boundary.
DRIVER = """
const vm = require('node:vm');
const types = require('node:util').types;
const rows = JSON.parse(require('node:fs').readFileSync(0, 'utf8'));
// With the optional hooks, expose collection only through a realm-local
// function. Keep the driver collector and its global unreachable from tests.
const collect = process.argv[1] === 'memory' ? globalThis.gc : undefined;
if (process.argv[1] === 'memory' && typeof collect !== 'function') throw new Error('collector unavailable');
if (collect) require('node:v8').setFlagsFromString('--no-expose-gc');
const install = new vm.Script(`(collect => {
  if ('gc' in globalThis) throw new Error("unexpected global collector");
  const proto = ArrayBuffer.prototype;
  const detached = Object.getOwnPropertyDescriptor(proto, 'detached').get;
  const transfer = proto.transfer;
  if (typeof transfer !== 'function') throw new Error("transfer unavailable");
  const apply = Reflect.apply;
  const Type = TypeError;
  const host = {
    gc() { collect(); },
    detachArrayBuffer(buffer, key = undefined) {
      if (key !== undefined) throw new Type();
      if (!apply(detached, buffer, [])) apply(transfer, buffer, [0]);
    }
  };
  Object.defineProperty(globalThis, '$262', {
    value: host, writable: true, configurable: true
  });
})`);
const results = rows.map(([source, ...helpers]) => {
  const c = vm.createContext(Object.create(null), {microtaskMode:'afterEvaluate'});
  if (collect) install.runInContext(c)(collect);
  let main;
  try { main = new vm.Script(source); }
  catch (e) { return 'parse-' + e.name; }
  try {
    for (const src of helpers) new vm.Script(src).runInContext(c, {timeout:250});
  } catch (e) { return 'harness-error'; }
  try { main.runInContext(c, {timeout:250}); return 'normal'; }
  catch (e) {
    if (!types.isNativeError(e)) {
      const ctor = Object.getOwnPropertyDescriptor(c, 'Test262Error')?.value;
      if (e !== null && typeof e === 'object' && !types.isProxy(e)
          && typeof ctor === 'function' && !types.isProxy(ctor)
          && Object.getPrototypeOf(e) === Object.getOwnPropertyDescriptor(ctor, 'prototype')?.value)
        return 'runtime-Test262Error';
      return 'runtime-Thrown';
    }
    if (e.code === 'ERR_SCRIPT_EXECUTION_TIMEOUT') return 'timeout';
    return 'runtime-' + e.name;
  }
});
process.stdout.write(JSON.stringify(results));
"""


def parts(packet):
    if len(packet) < 5 or packet[0] & ~run.RAW:
        raise ValueError("expected a synchronous Script")
    count = unpack_from("<I", packet, 1)[0]
    if count > 128 or packet[0] & run.RAW and count:
        raise ValueError("invalid helper count")
    cursor = 5
    scripts = []
    for _ in range(1 + count):
        if cursor + 4 > len(packet):
            raise ValueError("truncated length")
        size = unpack_from("<I", packet, cursor)[0]
        cursor += 4
        if cursor + size > len(packet):
            raise ValueError("truncated body")
        scripts.append(packet[cursor:cursor + size].decode("utf8"))
        cursor += size
    if cursor != len(packet):
        raise ValueError("unexpected bytes")
    return scripts


def replay(archive, inventory, candidate, node, output, *, memory=False):
    deadline = perf_counter() + 255
    if output.resolve().is_relative_to(run.ROOT):
        raise ValueError("store local evidence outside the repository")
    outcomes, actual = compare.load(candidate)
    pending = {k for k, v in outcomes.items() if v in {"execution-match", "mismatch"}
               and not actual[k].startswith("parse-")}
    if not pending:
        raise ValueError("empty execution set")
    output.mkdir(parents=True, exist_ok=False)
    counts = Counter()
    batch = []
    ledger = output / "execution.jsonl"

    def flush(log):
        if not batch:
            return
        remaining = deadline - perf_counter()
        if remaining <= 0:
            raise TimeoutError("reference review timed out")
        options = ["--expose-gc"] if memory else []
        mode = "memory" if memory else "plain"
        proc = subprocess.run([node, "--max-old-space-size=256", *options, "-e", DRIVER, mode],
                              input=json.dumps([parts(p) for _, p in batch]).encode(),
                              check=True, capture_output=True, timeout=min(remaining, 20))
        rows = json.loads(proc.stdout)
        if (proc.stderr or not isinstance(rows, list) or len(rows) != len(batch)
                or not all(isinstance(r, str) for r in rows)):
            raise ValueError("invalid reference reply")
        for (key, packet), value in zip(batch, rows, strict=True):
            relation = "same" if value == actual[key] else "different"
            counts[outcomes[key] + ":" + relation] += 1
            print(json.dumps(dict(path=key[0], mode=key[1], candidate=actual[key],
                                  outcome=outcomes[key], reference=value,
                                  delivered=sha256(packet).hexdigest())), file=log)
        batch.clear()

    with ledger.open("x", encoding="utf8", newline="\n") as log:
        for case, mode, packet in run.sources(archive, inventory):
            key = case["path"], mode
            if key in pending:
                pending.remove(key)
                if run.classify(case, actual[key]) != outcomes[key]:
                    raise ValueError("incorrect candidate classification")
                batch.append((key, packet))
                if len(batch) == 96:
                    flush(log)
        flush(log)
    if pending:
        raise ValueError("incomplete replay")
    summary = dict(index=run.INDEX_DIGEST, candidate=run.digest(candidate / "ledger.jsonl"),
                   node=run.digest(node), driver=run.digest(Path(__file__)),
                   memory=memory, counts=counts, ledger=run.digest(ledger))
    (output / "summary.json").write_text(json.dumps(summary, indent=2), encoding="utf8")
    print(json.dumps(summary))
    return not any(k.endswith(":different") for k in counts)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("archive", "inventory", "candidate", "output"):
        parser.add_argument(name, type=Path)
    parser.add_argument("--node", default="node")
    parser.add_argument("--memory", action="store_true", help="enable task collection and buffer detachment")
    args = parser.parse_args()
    engine = shutil.which(args.node)
    if not engine:
        parser.error("missing Node executable")
    ok = replay(args.archive, args.inventory, args.candidate, Path(engine), args.output, memory=args.memory)
    raise SystemExit(0 if ok else 1)
