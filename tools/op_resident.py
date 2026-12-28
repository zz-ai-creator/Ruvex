"""Bounded, serial, process-reusing diagnostic runner. No formal score credits."""
import argparse
from contextlib import ExitStack
import json
import math
from pathlib import Path
import statistics
import struct
import subprocess
from threading import Timer
import time

import op_baseline
import op_identity


class Resident:
    def __init__(self, path, deadline, recycle=64):
        self.path = path
        self.deadline = deadline
        self.recycle = recycle
        self.child = None
        self.count = self.starts = self.start_ns = 0

    def close(self):
        child, self.child = self.child, None
        if child is None:
            return
        try:
            if child.poll() is None:
                child.communicate(struct.pack("<I", 0), timeout=3)
            if child.returncode:
                raise RuntimeError("resident exited unsuccessfully")
        finally:
            if child.poll() is None:
                child.kill()
                child.wait()
            for stream in (child.stdin, child.stdout):
                stream.close()

    def request(self, source, answer):
        payload = source.encode()
        if not 0 < len(payload) <= 1 << 20 or not math.isfinite(answer):
            raise ValueError("invalid resident request")
        if self.count >= self.recycle:
            self.close()
        remaining = self.deadline - time.monotonic()
        if remaining <= 0:
            raise TimeoutError("diagnostic deadline")
        start = time.perf_counter_ns()
        fresh = self.child is None
        if fresh:
            self.child = subprocess.Popen([self.path, "--resident"], stdin=subprocess.PIPE,
                                          stdout=subprocess.PIPE)
        child = self.child
        guard = Timer(min(remaining, 90), child.kill)
        guard.start()
        try:
            if fresh:
                if child.stdout.readline(128).strip() != b"ready-1":
                    raise RuntimeError("resident handshake failed")
                self.count = 0
                self.starts += 1
                self.start_ns += time.perf_counter_ns() - start
            begin = time.perf_counter_ns()
            child.stdin.write(struct.pack("<Id", len(payload), answer) + payload)
            child.stdin.flush()
            values = list(map(float, child.stdout.readline(1024).split()))
            if (len(values) != 8 or not all(0 < v < math.inf for v in values)
                    or child.stdout.readline(32).strip() != b"done"):
                raise RuntimeError("invalid resident response")
            self.count += 1
            return values[0], values[1:], time.perf_counter_ns() - begin
        finally:
            guard.cancel()
            guard.join()


def run(output, paths, names, trials=4, recycle=64, *, suite="frozen"):
    if op_baseline.reserved(suite):
        raise ValueError("holdout requires independent processes")
    cases = op_baseline.workloads(suite)
    if (not names or not set(names) <= cases.keys() or len(set(names)) != len(names)
            or len(paths) != 4 or len({p.stem for p in paths}) != 4
            or not 1 <= trials <= 8 or not 1 <= recycle <= 256):
        raise ValueError("invalid diagnostic selection")
    session = op_identity.start(paths, op_baseline.SUITES[suite][0])
    session["protocol"] = "op-resident-1"
    if any(not record["build"] for record in session["engines"]):
        raise ValueError("build receipts required")
    output.mkdir(parents=True, exist_ok=False)
    deadline = time.monotonic() + 270
    roles = op_identity.ROLES[:4]
    with ExitStack() as stack, (output / "diagnostics.jsonl").open("x") as log:
        runners = [Resident(path, deadline, recycle) for path in paths]
        for runner in runners:
            stack.callback(runner.close)
        for trial in range(trials):
            start = trial % len(names)
            for name in names[start:] + names[:start]:
                for offset in range(len(paths)):
                    index = (trial + offset) % len(paths)
                    compile_ns, batches, wall_ns = runners[index].request(*cases[name])
                    print(json.dumps(dict(trial=trial, case=name, role=roles[index],
                                          compile_ns=compile_ns, batches=batches,
                                          ns=statistics.median(batches), request_ns=wall_ns)),
                          file=log, flush=True)
    if session["engines"] != op_identity.build_records(paths) or session["environment"] != op_identity.environment():
        raise ValueError("build or environment changed")
    result = dict(mode="resident-screen", trials=trials, recycle=recycle, cases=names,
                  session=session, starts=[r.starts for r in runners],
                  startup_ns=[r.start_ns for r in runners])
    with (output / "resident.json").open("x") as out:
        json.dump(result, out)
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("adapters", nargs=4, type=Path)
    parser.add_argument("--suite", choices=op_baseline.SUITES, default="frozen")
    parser.add_argument("--cases", nargs="+")
    parser.add_argument("--trials", type=int, default=4)
    parser.add_argument("--recycle", type=int, default=64)
    args = parser.parse_args()
    selected = args.cases or list(op_baseline.workloads(args.suite))
    print(run(args.output, args.adapters, selected, args.trials, args.recycle, suite=args.suite)["starts"])
