"""Verify opposite-order dispatch runs and report replicated effects."""
import argparse
import json
from pathlib import Path
from statistics import median

import engine_report
import op_baseline
import op_identity


def check_order(capture, names, reverse, hashes):
    engines = ("default", "unfused") if reverse else ("unfused", "default")
    if len(capture) != 8:
        raise ValueError("expected eight complete batches")
    for index, (hosts, rows, _) in enumerate(capture):
        if hosts != hashes or tuple(hosts) != engines:
            raise ValueError("changed binary or starting order")
        expected = []
        for t in (2*index, 2*index+1):
            start = t % len(names)
            for name in names[start:]+names[:start]:
                for engine in (engines[::-1] if t%2 else engines):
                    expected.append((t, name, engine))
        if expected != [(r["trial"], r["case"], r["engine"]) for r in rows]:
            raise ValueError("invalid dispatch rotation")


def read(root, suite, reverse):
    info = json.loads((root/"summary.json").read_bytes(), object_pairs_hook=engine_report.unique_object)
    if (info["suite"] != op_baseline.SUITES[suite][0] or info["trials"] != 16
            or info.get("reverse", False) is not reverse
            or not op_identity.HEX.fullmatch(info["environment"])):
        raise ValueError("wrong dispatch session")
    sizes, hashes = {}, {}
    for name, record in zip(("unfused", "default"), info["builds"], strict=True):
        binary, = [p for p in (root/name, root/(name+".exe")) if p.is_file()]
        hashes[name] = op_identity.digest(binary.read_bytes())
        op_identity.validate_record(record, "ruvex", hashes[name])
        if not record["build"] or record["version"].endswith("+unfused") != (name == "unfused"):
            raise ValueError("unexpected dispatch build")
        sizes[name] = binary.stat().st_size
    cases = op_baseline.workloads(suite)
    capture = []
    rows = engine_report.summarize(Path(), sorted(root.glob("trials-*")),
        paired=("unfused", "default"), capture=capture,
        operation_suite=((k,*v) for k,v in cases.items()))
    check_order(capture, list(cases), reverse, hashes)
    return (info["builds"], info["environment"]), sizes, rows


def review(first, second, suite):
    key, sizes, a = read(first, suite, False)
    other, _, b = read(second, suite, True)
    if key != other:
        raise ValueError("different builds or environments")
    effects = {}
    for name in a:
        pairs = [r[name]["paired"] for r in (a,b)]
        state = "inconclusive"
        if all(p["ratio"] > 1.05 and p["slower"] >= 12 for p in pairs):
            state = "regression"
        elif all(p["ratio"] < 1 and p["faster"] >= 12 for p in pairs):
            state = "win"
        effects[name] = dict(state=state, ratios=[p["ratio"] for p in pairs])
    result = dict(binary_bytes=sizes, trials_per_order=16, total=len(a),
                  rss_ratio=median(row["default"]["rss"]/row["unfused"]["rss"]
                                   for rows in (a,b) for row in rows.values()),
                  wins=sum(x["state"] == "win" for x in effects.values()),
                  regressions=sum(x["state"] == "regression" for x in effects.values()))
    if not op_baseline.reserved(suite):
        result["cases"] = effects
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("first", type=Path)
    parser.add_argument("second", type=Path)
    parser.add_argument("--suite", choices=op_baseline.SUITES, required=True)
    args = parser.parse_args()
    result = review(args.first, args.second, args.suite)
    print(json.dumps(result, indent=2, allow_nan=False))
    raise SystemExit(int(result["regressions"] != 0))
