"""Run or verify the fixed JavaScript operation scorecard."""
import argparse
import hashlib
import json
import os
from pathlib import Path

import engine_matrix
import engine_report
import engine_primitives
import engine_builtins
import engine_composite
import engine_validation
import op_identity
from engine_types import TRIPS, typed_operations

SUITE = "66c0a2147350fb0b40c329439fa7fcfdcdbd2bb3e6a13659fc4e9d4ad8be387f"
ROLES = op_identity.ROLES


def boa_scripts():
    root = os.environ.get("RUVEX_BOA_SCRIPTS")
    if not root:
        raise ValueError(f"set RUVEX_BOA_SCRIPTS to Boa {engine_matrix.BOA} benches/scripts")
    return engine_matrix.boa_workloads(Path(root))


def reserved(suite):
    return suite == "holdout" or suite.startswith("holdout-")


def property_writes():
    pool = {}
    for suite in ("primitives", "frozen", "combined"):
        pool.update(workloads(suite))
    for name in ("array-write", "array-grow", "object-write", "object-setter", "object-create",
                 "object-read", "particles", "events", "pipeline", "classes"):
        yield name, *pool[name]
    yield "dynamic-write", """(function(){let a={},k=['abc','def'];for(let i=0;i<32;i++)a[k[i&1]]=i;return a.abc+a.def})()""", 61
    yield "long-key", """(function(){let a={};for(let i=0;i<32;i++)a.thisIsAnUnusuallyLongPropertyNameForTesting=i;return a.thisIsAnUnusuallyLongPropertyNameForTesting})()""", 31


def property_lookup():
    pool = {}
    for suite in ("primitives", "frozen", "combined"):
        pool.update(workloads(suite))
    for name in ("object-read", "object-inherit", "object-polymorphic", "object-miss",
                 "object-getter", "array-read", "array-outside", "particles", "events", "classes"):
        yield name, *pool[name]
    yield "global-read", "(function(){globalThis.a=3;let n=0;for(let i=0;i<32;i++)n+=globalThis.a;return n})()", 96
    yield "deep-read", "(function(){let a={x:2},s=0;for(let i=0;i<5;i++)a=Object.create(a);for(let i=0;i<32;i++)s+=a.x;return s})()", 64


def call_arguments():
    """Cross argument delivery, binding and observation at fixed arities."""
    for n in (1, 8, 32, 128):
        params = ",".join(f"p{i}" for i in range(n + 1))
        for bind in (False, True):
            target = "f.bind(null,19)" if bind else "f"
            for spread in (False, True):
                args = ("" if bind else "19,") + ("...v" if spread else ",".join(["23"] * n))
                for observe in (False, True):
                    name = "-".join((f"args-{n}", "bound" if bind else "direct",
                                     "spread" if spread else "fixed",
                                     "observed" if observe else "formal"))
                    result = f"arguments[0]+arguments[{n}]" if observe else f"p0+p{n}"
                    # Keep array setup and formal count identical within each size.
                    source = (f"(function(){{function f({params}){{return {result}}}"
                              f"let v=Array({n}).fill(23),g={target};return g({args})}})()")
                    yield name, source, 42


def decimal_format():
    """Measure complete Number-to-string calls across decimal layouts."""
    for name, expression, answer in (
        ("fraction", "i+0.125", 182),
        ("tiny", "(i+1)*1e-17", 404),
        ("large", "(i+1)*1e24", 280),
        ("negative", "-i-0.25", 182),
        ("index", "i", 54),
    ):
        source = ("(function(){let sum=0;for(let i=0;i<32;i++){let x=" + expression
                  + ";sum+=String(x).length}return sum})()")
        yield "format-" + name, source, answer


def access_scaling():
    """Hold object creation and function definitions fixed across loop bodies."""
    setup = ("(function(){function f(){return 1}let root={deep:1};"
             "let parent=Object.create(root);parent.inherited=1;"
             "let obj=Object.create(parent);obj.own=1;obj.method=f;"
             "Object.defineProperty(obj,'getter',{get:f});"
             "let local=1,key='own',sum=0;")
    for n in (16, 64, 256):
        for name, expr in (("local", "local"), ("own", "obj.own"),
                           ("computed", "obj[key]"), ("parent", "obj.inherited"),
                           ("deep", "obj.deep"), ("absent", "obj.missing===undefined?1:0"),
                           ("call", "f()"), ("method", "obj.method()"), ("getter", "obj.getter")):
            yield f"{name}-{n}", (setup + f"for(let i=0;i<{n};i++)sum+=({expr});"
                                  + "return sum})()"), n


def callback_scaling():
    """Vary the number of resumptions independently of the callback family."""
    for n in (4, 16, 64):
        yield f"bool-{n}", f"new Array({n}).fill(1).filter(Boolean).length", n
        yield f"integer-{n}", f"new Array({n}).fill(1).filter(Number.isInteger).length", n
        yield f"guest-{n}", f"new Array({n}).fill(1).reduce((x,y)=>x+y,0)", n
        yield f"tail-{n}", f"(function(){{'use strict';function g(n){{return n?g(n-1):42}}return g({n})}})()", 42


SUITES = {
    "access": ("cecc2be4b16f71354abfa38fd8e83b439fac24af7246defa84d9d6cd2d7a94f3", access_scaling),
    "callbacks": ("d1c8fba0c08ed0f246d78aa326f568701a9cfbd104413990a7d4c2a2108c25bf", callback_scaling),
    "decimal": ("e4f357dbba306db22921a631370ca9fa87336674b5fa425aff95af6e5a2826b0", decimal_format),
    "arguments": ("32c6bae460cc77ce9bd0d176f50812c29aac2cfcea603d6f1bca61fbb3373733", call_arguments),
    "lookup": ("fd19841bcd3c185b2bfbc75eea6f221758692b8a13108d191f6027bf22fb082b", property_lookup),
    "writes": ("e4d5ba88e104cf0adf0e7eecf5ae9adda1fd04d275ca8dc04c1071c244237086", property_writes),
    "holdout-l2": ("8dc7bd67ba41b966b7220e86e70975e2408598e6eb4a8c64085c84da2670c09f", engine_validation.factory(2)),
    "holdout-l3": ("e7b4162f053e1f7d36cbf2d3b69cbe2595250800be5d75230d51e98677e79c13", engine_validation.factory(3)),
    "holdout-l5": ("12aefd98f43b3ad28a7d2aaf0a26a8d0404700dd660e5758005c62f4d3f4b9b7", engine_validation.factory(5)),
    "boa": ("818b8f6969107d0c58ea1dfa24b883d578bf8a7d1ef336c320f18cbacdb36161", boa_scripts),
    "frozen": (SUITE, typed_operations),
    "fallback": ("2d153fe55d7afc2a0c147b3b824fb21d68227e77eda62be053a9259904af4101", engine_composite.fallback),
    "scaling": ("81b1cb3cc2c8664b24a0fc44fd1ae589a62e7f20f02b51e1d9f975d58a71fd4a", engine_composite.scaling),
    "holdout": ("7b9e844b39ddb0cb4b36d976bafde292486ebdcba3b647a7641f7c9a82c940e0", engine_composite.holdout),
    "combined": ("a55985517d57b32b93aa63d0e6ee4762a88393681a3d79b449d4058ea7a1fd53", engine_composite.combined),
    "conversion": ("f7642e0fb14729a0903b01a912aa31a4e54000efbefde6e403cf11897464db33", engine_primitives.conversion_diagnostics),
    "division": ("bb0ccc2db77379e3d1917c28df5dcb5189c0df6d77c6915b019d3df28879d551", engine_primitives.division_diagnostics),
    "builtins": ("64abc221ea6fa17d1d4570a25ba55a98d16b7cf4b58217e1e9ff52d1927f9d13", engine_builtins.operations),
    "primitives": ("f794d3cb1f482976c9ef84293d509f833fa2f8c62f68f91457357b713484d915", engine_primitives.operations),
}


def workloads(suite="frozen"):
    expected, generate = SUITES[suite]
    rows = list(generate())
    if not rows or len(set(row[0] for row in rows)) != len(rows):
        raise ValueError("empty or duplicated workload")
    digest = hashlib.sha256(json.dumps(rows, separators=(",", ":")).encode()).hexdigest()
    if digest != expected:
        raise ValueError("operation suite changed; establish a new baseline")
    return {name: (source, answer) for name, source, answer in rows}


def access_costs(adapters, captured, *, gaps=False):
    """Project validated operation rows onto matched access contrasts."""
    from dispatch_probe import access_costs as slopes
    samples = {engine: [{} for _ in range(16)] for engine in adapters}
    for _, rows, _ in captured:
        for row in rows:
            trial = samples[row["engine"]][row["trial"]]
            if row["case"] in trial:
                raise ValueError("duplicate access sample")
            trial[row["case"]] = row["ns"]
    expected = set(workloads("access"))
    if any(set(trial) != expected for series in samples.values() for trial in series):
        raise ValueError("incomplete access sample")
    if gaps:
        # Subtract within each rotated trial, before computing medians.
        # A control difference can be negative or zero, so keep signed ns.
        candidate = samples[adapters[0]]
        return {engine: slopes([
            {key: left[key] - right[key] for key in expected}
            for left, right in zip(candidate, samples[engine], strict=True)
        ]) for engine in adapters[1:]}
    return {engine: slopes(series) for engine, series in samples.items()}


def verify(folders, adapters, *, evidence=None, suite="frozen"):
    cases = workloads(suite)
    names = list(cases)
    identity = SUITES[suite][0]
    if len(adapters) not in (4, 5) or len(set(adapters)) != len(adapters):
        raise ValueError("expected distinct adapters for each role")
    captured = []
    data = engine_report.summarize(Path(), folders, candidate=adapters[0], capture=captured,
                                   operation_suite=((k, *v) for k, v in cases.items()))
    session = op_identity.validate(folders, captured, identity)
    if suite != "frozen" and (not session or any(not e["build"] for e in session["engines"])):
        raise ValueError("supplemental operations require build receipts")
    for hosts, rows, _ in captured:
        if list(hosts) != adapters:
            raise ValueError("adapter order changed")
        if evidence is not None:
            evidence.extend(rows)
        actual = [(r["trial"], r["case"], r["engine"]) for r in rows]
        expected = []
        for i in sorted({r["trial"] for r in rows}):
            j = i % len(adapters)
            start = i % len(names)
            expected.extend((i, n, a) for n in names[start:] + names[:start]
                            for a in adapters[j:] + adapters[:j])
        if not actual or actual != expected:
            raise ValueError("incomplete or out-of-order rotation")
    scored = {k: v for k, v in data.items() if not k.startswith("control-")}
    summary = dict(engine_report.scorecard(scored))
    regressions = None
    if len(adapters) == 5:
        regressions = []
        for name, row in data.items():
            pair = row["comparisons"][adapters[-1]]
            if pair["ratio"] > 1.05 and pair["slower"] >= 12:
                regressions.append(name)
    report = dict(suite=identity, roles=dict(zip(ROLES, adapters)), hashes=hosts,
                iterations=None if reserved(suite) or suite in {"access", "callbacks", "arguments", "combined", "lookup", "writes", "fallback", "holdout", "scaling", "boa"} else TRIPS, trials=16, unit="ns/script", scorecard=summary,
                regressions=regressions, cases=data)
    if suite == "access":
        report["access_costs"] = access_costs(adapters, captured)
        report["access_gaps"] = access_costs(adapters, captured, gaps=True)
    if session:
        report["session"] = session
    return report


def public_scores(folders, adapters, *, suite="frozen"):
    """Project verified public workloads onto fixed identifiers and numbers only."""
    report = verify(folders, adapters, suite=suite)
    scores = {}
    for role, adapter in report["roles"].items():
        if role == "ruvex":
            continue
        card = report["scorecard"][adapter]
        scores[role] = {key: card[key] for key in ("total", "stable_wins", "median_ratio")}
    return {"suite": report["suite"], "trials": 16, "scores": scores}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("adapters", nargs="+", help="Ruvex QuickJS-NG Boa V8 [before]")
    parser.add_argument("--verify", nargs="+", type=Path, help="verify existing trial directories using adapter stems")
    parser.add_argument("--public-scores", action="store_true",
                        help="write only a fixed-schema aggregate from verified trial directories")
    parser.add_argument("--suite", choices=SUITES, default="frozen")
    args = parser.parse_args()
    if args.public_scores:
        if not args.verify:
            parser.error("public scores require --verify")
        scores = public_scores(args.verify, args.adapters, suite=args.suite)
        args.output.mkdir(parents=True, exist_ok=False)
        with (args.output / "scores.json").open("x", encoding="ascii") as out:
            json.dump(scores, out, allow_nan=False, indent=2)
        return
    if len(args.adapters) not in (4, 5):
        parser.error("expected four engines and optionally a previous build")
    if args.verify:
        report = verify(args.verify, args.adapters, suite=args.suite)
    else:
        paths = [Path(p).resolve(strict=True) for p in args.adapters]
        stems = [p.stem for p in paths]
        if len(set(stems)) != len(paths):
            parser.error("use distinct adapter stems")
        cases = workloads(args.suite)
        args.output.mkdir(parents=True, exist_ok=False)
        session = op_identity.start(paths, SUITES[args.suite][0])
        folders = []
        for i in range(0, 16, 2):
            folder = args.output / f"trials-{i:02}"
            engine_matrix.run_trials(folder, paths, cases, list(cases), i, i + 2)
            op_identity.finish(folder, session, paths)
            folders.append(folder)
        report = verify(folders, stems, suite=args.suite)
    args.output.mkdir(parents=True, exist_ok=True)
    with (args.output / "summary.json").open("x", encoding="utf8") as out:
        if reserved(args.suite):
            report = {k: report[k] for k in ("suite", "scorecard", "trials")}
        json.dump(report, out, indent=2)
    print(json.dumps(report["scorecard"], indent=2))


if __name__ == "__main__":
    main()
