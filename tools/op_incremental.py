"""Per-reference incremental planning for the immutable operation suite."""
import argparse
import hashlib
import json
from pathlib import Path
import sqlite3
from statistics import median
import time

import engine_matrix
import engine_report
import op_baseline as ops
import op_build
import op_history
import op_identity

ROOT = Path(__file__).resolve().parents[1]
HISTORY = ROOT / "target" / "benchmarks"
DAY = 86400
FORCE = {"full", "audit", "release", "scheduled", "final", "unknown"}


def schema(db):
    db.execute("""CREATE TABLE IF NOT EXISTS observations (
        run TEXT PRIMARY KEY, samples TEXT NOT NULL UNIQUE, measured INTEGER NOT NULL,
        evidence TEXT NOT NULL UNIQUE REFERENCES evidence(digest),
        payload BLOB NOT NULL, checksum TEXT NOT NULL)""")
    for action in ("update", "delete"):
        db.execute(f"CREATE TRIGGER IF NOT EXISTS observations_{action} BEFORE {action} ON observations "
                   "BEGIN SELECT RAISE(ABORT, 'immutable observation'); END")


def policy_digest():
    files = ("op_incremental", "op_baseline", "op_identity", "engine_matrix", "engine_report", "engine_types")
    return hashlib.sha256(b"".join(hashlib.sha256(
        (ROOT / "tools" / (name + ".py")).read_bytes()).digest() for name in files)).hexdigest()


def identities(session):
    engines = session["engines"]
    if (len(engines) not in (4, 5) or session["suite"] not in {entry[0] for entry in ops.SUITES.values()}
            or session["protocol"] != op_identity.PROTOCOL
            or any(not item["build"] for item in engines)):
        raise ValueError("verified adapter builds required")
    policy = policy_digest()
    return {ref["role"]: op_identity.digest(op_history.canonical([
        session["suite"], policy, session["protocol"], session["environment"], engines[0], ref
    ])) for ref in engines[1:]}


def classify(ratios, regression=False):
    if len(ratios) != 16:
        raise ValueError("expected 16 pairs")
    center = median(ratios)
    errors = [abs(n / center - 1) for n in ratios]
    if regression:
        return "regressed"
    if median(errors) > .05 or sum(e > .15 for e in errors) > 1:
        return "unstable"
    if center >= 1 or sum(n < 1 for n in ratios) < 12:
        return "failing"
    return "leading" if center <= .75 else "passed" if center <= .90 else "near"


def record(db, folders, stems, session, measured, *, suite="frozen"):
    # Only called immediately after a complete serial run. Imported files and
    # partial diagnostic reruns are never eligible to extend the streak.
    raw = []
    report = ops.verify(folders, stems, evidence=raw, suite=suite)
    if report.get("session") != session:
        raise ValueError("session mismatch")
    states = {}
    timings = {(r["case"], r["engine"], r["trial"]): r["ns"] for r in raw}
    samples = op_identity.digest(op_history.canonical([
        [timings[name, engine, i] for i in range(16)]
        for name in ops.workloads(suite) for engine in stems]))
    for role, key in identities(session).items():
        ref = report["roles"][role]
        states[role] = dict(identity=key, outcomes={
            name: classify([timings[name, stems[0], i] / timings[name, ref, i] for i in range(16)],
                           name in (report["regressions"] or []))
            for name in ops.workloads(suite)})
    evidence = op_history.archive(db, folders, stems, suite=suite)
    schema(db)
    payload = op_history.canonical(states)
    run = session["run"]
    checksum = op_identity.digest(op_history.canonical([run, samples, measured, evidence, states]))
    with db:
        db.execute("INSERT INTO observations VALUES (?,?,?,?,?,?)",
                   (run, samples, measured, evidence, payload, checksum))


def recent(db):
    schema(db)
    records = []
    for run, samples, measured, evidence, payload, checksum in db.execute(
            "SELECT * FROM observations ORDER BY rowid DESC LIMIT 3"):
        states = json.loads(payload)
        if checksum != op_identity.digest(op_history.canonical([run, samples, measured, evidence, states])):
            raise ValueError("damaged observation")
        records.append((measured, states))
    return records


def plan(records, identity, role, mode, now, rotation, *, suite="frozen"):
    if mode not in FORCE | {"quick", "compare", "smoke"}:
        raise ValueError("unknown mode")
    reasons = {}
    eligible = []
    for name in ops.workloads(suite):
        if mode in FORCE or ops.reserved(suite) or name.startswith("control-"):
            reasons[name] = "required"
            continue
        if len(records) < 3:
            reasons[name] = "insufficient-history"
            continue
        entries = [states.get(role, {}) for _, states in records]
        if any(e.get("identity") != identity for e in entries):
            reasons[name] = "invalidated"
            continue
        outcomes = [e["outcomes"][name] for e in entries]
        if any(s not in ("leading", "passed", "near") for s in outcomes):
            reasons[name] = "unconfirmed"
            continue
        age = now - records[0][0]
        if age < 0 or age >= (7*DAY if outcomes[0] == "leading" else DAY):
            reasons[name] = "expired"
        elif "near" in outcomes:
            reasons[name] = "near-tie"
        else:
            eligible.append(name)
    count = (len(eligible)+19)//20
    start = rotation * count
    for i, name in enumerate(eligible):
        reasons[name] = "sample" if (i-start) % len(eligible) < count else "reuse"
    return reasons


def screen(folders, paths, selected, trials):
    """A diagnostic loss invalidates reuse but a win never awards credit."""
    names = [p.stem for p in paths]
    times = {}
    for folder in folders:
        with (folder / "runs.jsonl").open("rb") as stream:
            for row in map(engine_report.read_row, stream):
                key = row["case"], row["engine"], row["trial"]
                if key in times:
                    raise ValueError("duplicate diagnostic row")
                times[key] = row["ns"]
    if set(times) != {(c, n, i) for c in selected for n in names for i in range(trials)}:
        raise ValueError("incomplete diagnostic")
    return {c: median(times[c, names[0], i]/times[c, names[1], i] for i in range(trials))
            for c in selected}


def pending(db, role, identity):
    db.execute("""CREATE TABLE IF NOT EXISTS losses (
        role TEXT, identity TEXT, name TEXT, after_row INTEGER,
        PRIMARY KEY(role, identity, name))""")
    last = db.execute("SELECT COALESCE(MAX(rowid), 0) FROM observations").fetchone()[0]
    return last, {name for name, in db.execute(
        "SELECT name FROM losses WHERE role=? AND identity=? AND after_row > ?",
        (role, identity, last-3))}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=sorted(FORCE | {"quick", "compare", "smoke"}))
    parser.add_argument("adapters", type=Path, nargs=4)
    parser.add_argument("--reference", choices=ops.ROLES[1:4], default="quickjs-ng")
    parser.add_argument("--execute", action="store_true")
    parser.add_argument("--default-regression", action="store_true")
    parser.add_argument("--suite", choices=ops.SUITES, default="frozen")
    args = parser.parse_args()
    suite = args.suite
    if ops.reserved(suite) and args.mode not in FORCE:
        parser.error("holdout requires a complete validation run")
    paths = [p.resolve(strict=True) for p in args.adapters]
    session = op_identity.start(paths, ops.SUITES[suite][0])
    keys = identities(session)
    engine = session["engines"][0]
    variant = None if args.default_regression else "diagnostic-general"
    if ((variant and not op_build.current_general(engine))
            or engine["build"] != op_build.fingerprint(op_build.prepare.OUT / "ruvex", "ruvex", disable=variant)):
        parser.error("expected current diagnostic-general adapter, or pass --default-regression for default checks")
    HISTORY.mkdir(parents=True, exist_ok=True)
    db = sqlite3.connect(op_history.database(HISTORY, suite))
    try:
        db.execute("CREATE TABLE IF NOT EXISTS sampling (id INTEGER PRIMARY KEY, role TEXT)")
        rotation = db.execute("SELECT COUNT(*) FROM sampling WHERE role=?", (args.reference,)).fetchone()[0]
        decisions = plan(recent(db), keys[args.reference], args.reference,
                         args.mode, int(time.time()), rotation, suite=suite)
        last, losses = pending(db, args.reference, keys[args.reference])
        for case in losses:
            if decisions.get(case) == "reuse":
                decisions[case] = "diagnostic-loss"
        selected = [k for k, v in decisions.items() if v != "reuse"]
        print(json.dumps(dict(selected=len(selected), reused=len(decisions)-len(selected),
                              reasons=None if ops.reserved(suite) else decisions)), flush=True)
        if not args.execute:
            return
        cases = ops.workloads(suite)
        output = HISTORY / session["run"]
        output.mkdir()
        (output / "selection.json").write_bytes(op_history.canonical(decisions))
        full = args.mode in FORCE
        active = paths if full else [paths[0], paths[ops.ROLES.index(args.reference)]]
        trials = 16 if full else {"smoke": 1, "quick": 4, "compare": 8}[args.mode]
        folders = []
        for first in range(0, trials, 2):
            folder = output / f"trials-{first:02}"
            engine_matrix.run_trials(folder, active, cases, selected, first, min(first+2, trials))
            if full:
                op_identity.finish(folder, session, paths)
            folders.append(folder)
        if full:
            record(db, folders, [p.stem for p in paths], session, int(time.time()), suite=suite)
        else:
            if session["environment"] != op_identity.environment() or session["engines"] != op_identity.build_records(paths):
                raise ValueError("diagnostic environment changed")
            ratios = screen(folders, active, selected, trials)
            (output / "measured.json").write_bytes(op_history.canonical(ratios))
            with db:
                db.executemany("INSERT OR REPLACE INTO losses VALUES (?,?,?,?)",
                               [(args.reference, keys[args.reference], case, last)
                                for case, ratio in ratios.items() if ratio >= 1])
                db.execute("INSERT INTO sampling(role) VALUES (?)", (args.reference,))
    finally:
        db.close()


if __name__ == "__main__":
    main()
