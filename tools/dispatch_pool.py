"""Pool complete dispatch batches while preserving both reference identities."""
import argparse
import json
from pathlib import Path
from statistics import median

import dispatch_probe as probe


WORK = ("words", "slots", "used", "peak", "alloc")


def positions(trials, names, width):
    """Group first calls by order within a process. Never drop a pair."""
    if width < 1 or not names:
        raise ValueError("expected a positive position width and a nonempty suite")
    buckets = {key: {} for key in names}
    for left, right in trials:
        if list(left) != list(right) or left.keys() != buckets.keys():
            raise ValueError("inconsistent execution order")
        for index, key in enumerate(left):
            start = index // width * width
            end = min(start + width, len(names))
            group = buckets[key].setdefault(f"{start + 1}-{end}", [])
            a, b = left[key]["first_ns"], right[key]["first_ns"]
            if not (type(a) is int and type(b) is int and a > 0 and b > 0):
                raise ValueError("invalid first-call duration")
            group.append((a, b))

    def describe(rows):
        return dict(pairs=len(rows), reference_ns=median(a for a, _ in rows),
                    candidate_ns=median(b for _, b in rows),
                    ratio=median(b / a for a, b in rows),
                    slower=sum(a < b for a, b in rows))

    return {key: {label: describe(values) for label, values in groups.items()}
            for key, groups in buckets.items()}


def pool(paths, *, require_identical_work=False, compare_peak=False, position_width=None):
    """Compare peak storage only when the instruction and allocation work agree."""
    if require_identical_work and compare_peak:
        raise ValueError("choose one storage policy")
    check_work = require_identical_work or compare_peak
    records = []
    work = {}
    peaks = {}
    trials = []
    identity = None
    seen = set()
    for path in paths:
        receipt = probe.digest(path)
        if receipt in seen:
            raise ValueError("duplicate campaign")
        seen.add(receipt)
        data = json.loads(path.read_bytes())
        signature = {k: data[k] for k in ("sha256", "corpus", "comparison", "oracle", "profiles", "suite")}
        if signature["suite"].startswith("isolated-"):
            signature.update(protocol=data["protocol"], driver=data["driver"])
        if position_width is not None and signature["suite"].startswith("isolated-"):
            raise ValueError("isolated calls have no shared process order")
        if check_work or position_width is not None:
            signature["driver"] = data["driver"]
        if (len(signature["sha256"]) != 2 or len(signature["profiles"]) != 2
                or (identity is not None and identity != signature)):
            raise ValueError("incomparable campaigns")
        identity = signature
        count = data.get("rounds", 16)
        if count not in (16, 32) or len(data["trials"]) != count:
            raise ValueError("missing trial")
        names = list(data["profiles"][0])
        if not names:
            raise ValueError("empty case matrix")
        if check_work:
            profile, other = signature["profiles"]
            if profile != other:
                raise ValueError("different instruction profiles")
            if not profile or any(not ops or any(type(n) is not int or n < 1 for n in ops.values())
                                  for ops in profile.values()):
                raise ValueError("invalid instruction profile")
        for i, pair in enumerate(data["trials"]):
            if len(pair) != 2:
                raise ValueError("missing paired observation")
            if position_width is not None:
                at = i % len(names)
                if any(list(row) != names[at:] + names[:at] for row in pair):
                    raise ValueError("unexpected rotation")
            for side, (observed, expected) in enumerate(zip(pair, data["profiles"], strict=True)):
                if observed.keys() != expected.keys() or observed.keys() != set(names):
                    raise ValueError("case matrix changed")
                for key, sample in observed.items():
                    if (sample["used"] != sum(expected[key].values())
                            or len(sample["hot"]) != 9 or min(sample["hot"]) <= 0):
                        raise ValueError("damaged sample")
                    if check_work:
                        if any(type(sample.get(k)) is not int or sample[k] < 0 for k in WORK):
                            raise ValueError(f"invalid work counter for {key}")
                        values = {k: sample[k] for k in WORK}
                        if compare_peak:
                            peak = values.pop("peak")
                            roles = peaks.setdefault(key, {})
                            label = ("reference", "candidate")[side]
                            if roles.setdefault(label, peak) != peak:
                                raise ValueError(f"unstable peak for {key} on {label}")
                        if work.setdefault(key, values) != values:
                            raise ValueError(f"work changed for {key}")
        trials.extend(data["trials"])
        records.append(dict(batch=receipt, driver=data["driver"], rounds=count,
                            reverse=data.get("reverse", False)))
    if len(records) < 2:
        raise ValueError("need repeated campaigns")
    result = dict(**identity, batches=records, summary=probe.summarize(trials, names))
    if require_identical_work:
        result["identical_work"] = work
    if compare_peak:
        result["matched_counters"] = work
        result["peak_bytes"] = {
            name: dict(row, delta=row["candidate"] - row["reference"])
            for name, row in peaks.items()
        }
    if position_width is not None:
        result["first_ns_positions"] = positions(trials, names, position_width)
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("inputs", nargs="+", type=Path)
    storage = parser.add_mutually_exclusive_group()
    storage.add_argument("--require-identical-work", action="store_true",
                         help="require matching instruction counts and logical storage counters")
    storage.add_argument("--compare-peak", action="store_true",
                         help="compare per-runner peak bytes with all other work counters fixed")
    parser.add_argument("--position-width", type=int,
                        help="describe first calls by consecutive positions within a grouped run")
    opts = parser.parse_args()
    summary = pool(opts.inputs, require_identical_work=opts.require_identical_work,
                   compare_peak=opts.compare_peak, position_width=opts.position_width)
    with opts.output.open("x", encoding="utf8") as writer:
        json.dump(summary, writer, indent=2)
