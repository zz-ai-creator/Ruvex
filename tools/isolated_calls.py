"""Measure each fixed Script in its own process to remove predecessor effects."""
import argparse
import hashlib
import json
from pathlib import Path
import time

import activation_workloads
import dispatch_probe as probe
import flow_workloads
import realm_workloads


SUITES = {
    "activation": ("isolated-calls", activation_workloads.CASES),
    "dispatch": ("isolated-dispatch", probe.CASES),
    "flow": ("isolated-flow", flow_workloads.CASES),
    "realm": ("isolated-realm", realm_workloads.CASES),
}


def campaign(runners, node, reverse, suite="activation"):
    start = time.monotonic()
    label, cases = SUITES[suite]
    names = list(cases)
    hashes = [probe.digest(p) for p in runners]
    oracle = probe.oracle(node, cases)
    profiles = [probe.run(p, names, True, cases=cases) for p in runners]
    trials = []
    for order, sequence in probe.rotation(names, 2, 16, reverse):
        pair = [{}, {}]
        for name in order:
            # Only the application timers inside the probe count. OS process
            # creation and input transport are outside both time intervals.
            for j in sequence:
                remaining = 240 - (time.monotonic() - start)
                if remaining <= 0:
                    raise TimeoutError("incomplete isolated call study")
                row = probe.run(runners[j], [name], False, remaining, cases)[name]
                if row["used"] != sum(profiles[j][name].values()):
                    raise ValueError(f"changed instruction budget for {name}")
                pair[j][name] = row
        trials.append(pair)
    if hashes != [probe.digest(p) for p in runners]:
        raise ValueError("runner changed")
    return dict(suite=label, rounds=16, reverse=reverse, sha256=hashes,
                seconds=time.monotonic() - start, oracle=oracle, profiles=profiles,
                corpus=hashlib.sha256(json.dumps(cases, separators=(",", ":")).encode()).hexdigest(),
                driver=probe.digest(__file__), protocol=probe.digest(probe.__file__),
                comparison=probe.digest(probe.paired.__file__), trials=trials,
                summary=probe.summarize(trials, names))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("runners", type=Path, nargs=2)
    parser.add_argument("--node", default="node")
    parser.add_argument("--suite", choices=SUITES, default="activation")
    parser.add_argument("--reverse", action="store_true")
    args = parser.parse_args()
    if args.output.exists():
        parser.error("use a fresh output")
    result = campaign([p.resolve() for p in args.runners], args.node, args.reverse, args.suite)
    with args.output.open("x", encoding="utf8") as out:
        json.dump(result, out, indent=2)
    print(result["suite"], result["corpus"], round(result["seconds"], 2))
