"""Offline checks for benchmark input integrity and complete paired samples."""
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import engine_matrix
import engine_report


class EngineReportTests(unittest.TestCase):
    def test_mirror_pairs_balance_every_pair_across_shard_boundaries(self):
        from itertools import combinations
        for count in range(2, 9):
            engines = list(range(count))
            orders = [engine_matrix.trial_order(engines, i, True) for i in range(16)]
            for a, b in combinations(engines, 2):
                self.assertEqual(sum(o.index(a) < o.index(b) for o in orders), 8)
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            hosts = [root / name for name in ("candidate", "previous", "other")]
            for path in hosts:
                path.write_bytes(path.name.encode())
            cases = {"one": ("1", 1), "two": ("2", 2)}
            folders = []
            with patch.object(engine_matrix, "measure", return_value=(1, [100] * 7, 1, 1)):
                for first, stop in [(0, 7), (7, 16)]:
                    folders.append(root / str(first))
                    engine_matrix.run_trials(folders[-1], hosts, cases, list(cases), first, stop,
                                             mirror_pairs=True)
            def report():
                return engine_report.summarize(None, folders, candidate="candidate",
                                                operation_suite=[("one", "1", 1), ("two", "2", 2)])
            self.assertEqual(set(report()), set(cases))
            data = folders[1] / "runs.jsonl"
            lines = data.read_bytes().splitlines(keepends=True)
            lines[0], lines[1] = lines[1], lines[0]
            data.write_bytes(b"".join(lines))
            with self.assertRaisesRegex(ValueError, "mirrored trial order"):
                report()
            (folders[1] / "order.json").unlink()
            with self.assertRaisesRegex(ValueError, "mixed measurement schedules"):
                report()

    def test_operation_controls(self):
        import engine_records

        cases = {name: value for name, _, value in engine_records.records(Path(), False, False)
                 if name.startswith("op-")}
        self.assertEqual(len(cases), 22)
        for n in (32, 128):
            def expected(name):
                return cases[f"op-{name}-{n}"]

            self.assertEqual(expected("loop"), n)
            self.assertEqual(expected("multiply"), sum(i*i for i in range(n)))
            self.assertEqual(expected("branch"), sum(i for i in range(n) if i & 1))
            self.assertEqual(expected("add"), expected("write"))
            self.assertEqual(expected("local"), expected("read"))
            self.assertEqual(expected("call"), expected("inline"))

    def test_paired_operation_costs(self):
        import engine_records

        rows = {}
        for case, _, _ in engine_records.operations():
            _, op, size = case.split("-")
            cost = 10 if op == "read" else 2
            rows[case, "vm"] = {i: {"ns": 500 + i + int(size)*cost} for i in range(16)}
        rows["op-read-128", "vm"][0]["ns"] *= 100
        result = engine_report.operation_costs(rows, ["vm"])
        self.assertEqual(result["read"]["vm"], 10)
        self.assertEqual(result["read-minus-local"]["vm"], 8)

    def test_type_operations(self):
        from engine_types import typed_operations

        rows = list(typed_operations())
        answers = {name: result for name, _, result in rows}
        self.assertEqual(len(answers), len(rows))
        self.assertEqual({name.split("-")[0] for name in answers}, {
            "control", "number", "bigint", "string", "boolean", "null",
            "undefined", "symbol", "array", "object", "function",
        })
        for key in ("array-write", "array-create", "object-write", "object-create"):
            self.assertEqual(answers[key], answers["number-add"])
        self.assertEqual(answers["function-call"], answers["function-inline"])
        self.assertEqual(answers["array-read"], answers["control-index"])

    def test_independent_operation_suites(self):
        import op_baseline

        frozen = op_baseline.workloads()
        conversion = op_baseline.workloads("conversion")
        self.assertEqual(len(conversion), 10)
        self.assertTrue(all(name.startswith("convert-") for name in conversion))
        division = op_baseline.workloads("division")
        self.assertEqual(len(division), 10)
        self.assertEqual(sum(k.startswith("bigint-rem-") for k in division), 5)
        primitives = op_baseline.workloads("primitives")
        builtins = op_baseline.workloads("builtins")
        self.assertEqual((len(frozen), len(primitives), len(builtins)), (36, 48, 32))
        self.assertEqual(len(set(frozen) | set(primitives) | set(builtins)), 116)
        self.assertEqual(len({op_baseline.SUITES[k][0] for k in op_baseline.SUITES}),
                         len(op_baseline.SUITES))
        for key in ("number", "bigint", "null", "undefined", "symbol", "boolean",
                    "string", "array", "object", "function"):
            self.assertTrue(any(name.startswith(key + "-") for name in primitives))
        for suite in (frozen, primitives, builtins, division, conversion):
            for source, answer in suite.values():
                self.assertIn("i<32", source)
                self.assertIsInstance(answer, int)
        with self.assertRaisesRegex(ValueError, "independently"):
            engine_report.summarize(None, [], typed=True, operation_suite=[])

    def test_short_suite_wraps_more_than_one_rotation(self):
        import op_baseline as ops
        import op_identity
        import op_incremental
        import sqlite3

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            hosts = [root / role for role in ops.ROLES]
            for path in hosts:
                path.write_bytes(path.name.encode())
                record = dict(role=path.name, binary=op_identity.digest(path.read_bytes()),
                              build="a" * 64, version="test")
                path.with_name(path.name + ".build.json").write_text(json.dumps(record))
            cases = ops.workloads("division")
            folder = root / "trial"
            with patch.object(op_identity, "environment", return_value="e" * 64), patch.object(
                    engine_matrix, "measure", return_value=(1, [100] * 7, 1, 1)):
                session = op_identity.start(hosts, ops.SUITES["division"][0])
                engine_matrix.run_trials(folder, hosts, cases, list(cases), 0, 16)
                op_identity.finish(folder, session, hosts)
            names = [h.stem for h in hosts]
            report = ops.verify([folder], names, suite="division")
            self.assertEqual(report["scorecard"]["boa"]["total"], 10)
            import copy
            import op_trend
            previous = copy.deepcopy(report)
            with self.assertRaises(ValueError):
                op_trend.trend(previous, report)
            previous["session"]["run"] = "f" * 32
            self.assertEqual(op_trend.trend(previous, report)["median_ratio"], 1)
            previous["session"]["engines"][1]["build"] = "b" * 64
            with self.assertRaises(ValueError):
                op_trend.trend(previous, report)
            db = sqlite3.connect(":memory:")
            try:
                op_incremental.record(db, [folder], names, session, 42, suite="division")
                rows = op_incremental.recent(db)
                self.assertEqual(set(rows[0][1]["boa"]["outcomes"]), set(cases))
            finally:
                db.close()
            with self.assertRaises(ValueError):
                ops.verify([folder], names, suite="primitives")

    def test_operation_baseline(self):
        import op_baseline

        cases = op_baseline.workloads()
        self.assertEqual(len(cases), 36)
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            hosts = [root / ("private-" + name) for name in op_baseline.ROLES]
            for host in hosts:
                host.write_text(host.name)
            folders = []

            def measure(host, source, answer, **kwargs):
                cost = 110 if host == hosts[0].resolve() else 100
                return 1, [cost] * 7, 1, 1

            with patch.object(engine_matrix, "measure", measure):
                for i in (0, 8):
                    folders.append(root / str(i))
                    engine_matrix.run_trials(folders[-1], hosts, cases, list(cases), i, i+8)
            names = [host.stem for host in hosts]
            public = op_baseline.public_scores(folders, names)
            self.assertNotIn("private-", json.dumps(public))
            self.assertEqual(set(public), {"suite", "trials", "scores"})
            self.assertEqual(set(public["scores"]), set(op_baseline.ROLES[1:]))
            import op_history
            import sqlite3
            db = sqlite3.connect(":memory:")
            try:
                key = op_history.archive(db, folders, names)
                self.assertEqual(key, op_history.archive(db, folders[::-1], names))
                self.assertEqual(db.execute("SELECT COUNT(*) FROM evidence").fetchone()[0], 1)
                for statement in ("DELETE FROM evidence", "UPDATE evidence SET payload=NULL"):
                    with self.assertRaisesRegex(sqlite3.IntegrityError, "immutable"):
                        db.execute(statement)
            finally:
                db.close()
            result = op_baseline.verify(folders, names)
            self.assertEqual(result["scorecard"][names[1]]["total"], 33)
            self.assertEqual(len(result["regressions"]), 36)
            with self.assertRaisesRegex(ValueError, "incomplete"):
                op_baseline.verify(folders[:1], names)
            import op_identity
            with patch.object(op_identity, "environment", return_value="a" * 64):
                session = op_identity.start(hosts, op_baseline.SUITE)
                for folder in folders:
                    op_identity.finish(folder, session, hosts)
            self.assertEqual(op_baseline.verify(folders, names)["session"], session)
            receipt = folders[0] / "receipt.json"
            saved = receipt.read_bytes()
            for field, value in (("environment", "b"*64), ("run", "c"*32)):
                changed = json.loads(saved)
                changed["session"][field] = value
                receipt.write_text(json.dumps(changed))
                with self.assertRaisesRegex(ValueError, "mixed measurement"):
                    op_baseline.verify(folders, names)
            changed = json.loads(saved)
            changed["session"]["engines"][0]["role"] = "v8"
            receipt.write_text(json.dumps(changed))
            with self.assertRaisesRegex(ValueError, "role or binary"):
                op_baseline.verify(folders, names)
            receipt.write_bytes(saved)
            path = folders[0] / "runs.jsonl"
            initial = path.read_bytes()
            path.write_bytes(initial.replace(b"{", b"{ ", 1))
            with self.assertRaisesRegex(ValueError, "ledger digest"):
                op_baseline.verify(folders, names)
            path.write_bytes(initial)
            for folder in folders:
                (folder / "receipt.json").unlink()
            path = folders[0] / "runs.jsonl"
            lines = path.read_bytes().splitlines(keepends=True)
            lines[0], lines[1] = lines[1], lines[0]
            path.write_bytes(b"".join(lines))
            with self.assertRaisesRegex(ValueError, "rotation"):
                op_baseline.verify(folders, names)

    def test_strict_measurements(self):
        row = dict(trial=0, case="sample", engine="engine", batches=[1]*7,
                   ns=1, compile_ns=1, wall_ns=1, rss=1)
        line = json.dumps(row)
        self.assertEqual(engine_report.read_row(line), row)
        for patch in (dict(trial=False), dict(trial=0.0), dict(ns=True),
                      dict(rss=float("inf")), dict(extra="unknown")):
            with self.assertRaises(ValueError):
                engine_report.read_row(json.dumps(row | patch))
        with self.assertRaisesRegex(ValueError, "duplicate JSON"):
            engine_report.read_row('{"ns":1,' + line[1:])

    def test_physical_core_filter_and_assignment(self):
        import struct
        import op_topology as topology

        raw = b"".join(struct.pack("<IIBB20xHQH6x", 0, 48, 1, rank, 1, mask, 0)
                       for rank, mask in [(2, 3), (2, 12), (1, 16)])
        cores = topology.parse_cores(raw)
        self.assertEqual(topology.select_cores(cores, [1, 2, 3, 4]), [1, 2])
        self.assertEqual(topology.select_cores(cores, [0, 5]), [])
        with self.assertRaises(ValueError):
            topology.select_cores(cores + cores, [0])
        self.assertEqual(topology.partition(["b", "a", "c"], 2, {"a": 2}), [["a"], ["b", "c"]])
        with self.assertRaises(ValueError):
            topology.partition(["a", "a"], 2)
        with self.assertRaises(ValueError):
            topology.partition(["a"], 1, {"a": float("nan")})

    def test_calibration_requires_complete_stable_pairs(self):
        import op_calibrate as cal

        base = [1.] * 16
        stable = cal.evaluate(base, [1.02] * 16)
        self.assertTrue(stable["stable"])
        for data in ([1.04]*16, [0.91, 1.09]*8, [1.]*14 + [1.3]*2):
            self.assertFalse(cal.evaluate(base, data)["stable"])
        for data in (base[:-1], [float("nan")]*16, [0.]*16):
            with self.assertRaises(ValueError):
                cal.evaluate(base, data)
        metrics = {k + "/" + r: stable for k in cal.PROBES for r in cal.op_identity.ROLES[1:4]}
        reports = {2: dict(metrics=metrics.copy(), speedup=1.8),
                   4: dict(metrics=metrics.copy(), speedup=1.7)}
        self.assertEqual(cal.choose(reports), 2)
        reports[2]["metrics"].popitem()
        self.assertEqual(cal.choose(reports), 4)
        reports[4]["metrics"]["number-add/v8"] = cal.evaluate(base, [2.]*16)
        self.assertEqual(cal.choose(reports), 1)

    def test_cohort_selection_never_recombines_untested_cases(self):
        import op_calibrate as cal

        probes = cal.PROBES
        durations = {(c,): 1. for c in probes}
        durations.update({probes[:2]: 1.5, probes[2:]: 1.6, probes: 2.})
        stable = {c + "/" + r: {"stable": True}
                  for c in probes for r in cal.op_identity.ROLES[1:4]}
        reports = {w: {"metrics": stable.copy()} for w in (2, 4)}
        self.assertEqual(cal.group_plan(reports, durations), (2., [probes]))
        reports[4]["metrics"].pop("number-add/v8")
        reports[2]["metrics"]["object-read/boa"] = {"stable": False}
        self.assertEqual(cal.group_plan(reports, durations),
                         (3.5, [probes[:2], (probes[2],), (probes[3],)]))
        durations[probes[:2]] = 2.1
        self.assertEqual(cal.group_plan(reports, durations)[0], 4.)
        del durations[(probes[0],)]
        with self.assertRaisesRegex(ValueError, "serial timing"):
            cal.group_plan(reports, durations)

    def test_coverage(self):
        with patch.dict(engine_matrix.FIXTURES, {}, clear=True):
            scripts = list(engine_matrix.workloads(Path()))
        self.assertEqual(len(scripts), 36)
        self.assertEqual(len({k for k, _, _ in scripts}), 36)
        self.assertTrue(all(s and isinstance(n, int) for _, s, n in scripts))
        self.assertEqual(len(engine_matrix.FIXTURES), 3)

    def test_data_workloads_are_separate_and_complete(self):
        records = list(engine_matrix.data_workloads())
        names = {name for name, _, _ in records}
        self.assertEqual(len(records), 12)
        self.assertEqual(names, {"json-parse", "json-stringify", "json-text", "write-new"} | {
            f"{action}-{shape}" for action in ("read", "write")
            for shape in ("fixed", "dynamic", "mono", "poly")
        })
        with patch.dict(engine_matrix.FIXTURES, {}, clear=True):
            self.assertTrue(names.isdisjoint(k for k, _, _ in engine_matrix.workloads(Path())))
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            (folder / "hosts.json").write_text(json.dumps({'engine': 'a' * 64}))
            (folder / "runs.jsonl").write_text("")
            with self.assertRaisesRegex(ValueError, "missing adapter or workload"):
                engine_report.summarize(Path(), [folder], data=True)

    def test_serialization_reuses_the_checked_record_case(self):
        scripts = list(engine_matrix.select_workloads(Path(), False, True))
        self.assertEqual([k for k, _, _ in scripts], ["json-stringify", "json-numbers", "json-mixed"])
        self.assertIn(scripts[0], list(engine_matrix.data_workloads()))
        for _, source, answer in scripts:
            self.assertIn("s===", source)
            self.assertGreater(answer, 0)

    def test_extended_serialization_keeps_original_sources_and_answers(self):
        original = list(engine_matrix.serialization_workloads())
        extended = list(engine_matrix.select_workloads(Path(), False, "extended"))
        self.assertEqual([row for row in extended if row in original], original)
        self.assertEqual([row[0] for row in extended if row not in original],
                         ["json-lines", "json-escapes", "json-fields", "json-overflow", "json-nested"])
        for _, source, size in extended:
            self.assertIn("s===", source)
            self.assertGreater(size, 0)

    def test_external_script_digest(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "strings").mkdir()
            (root / "strings/concat.js").write_bytes(b"10_000")
            with self.assertRaisesRegex(ValueError, "Boa"):
                list(engine_matrix.workloads(root))

    @patch.object(engine_matrix, "workloads", return_value=[("scalar", "1", 1)])
    def test_complete_trials_and_changed_script(self, _):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "hosts.json").write_text(json.dumps({'test': 'a' * 64}))
            (root / "scalar.js").write_text("1")
            rows = [json.dumps(dict(trial=i, case="scalar", engine="test", batches=[i+1]*7,
                                    ns=i+1, compile_ns=12, rss=345, wall_ns=567)) for i in range(16)]
            ledger = root / "runs.jsonl"
            ledger.write_text("\n".join(rows))
            self.assertEqual(engine_report.summarize(root, [root])["scalar"]["test"]["ns"], 8.5)
            with self.assertRaisesRegex(ValueError, "duplicate"):
                engine_report.summarize(root, [root, root])
            ledger.write_text("\n".join(rows[:-1]))
            with self.assertRaisesRegex(ValueError, "incomplete"):
                engine_report.summarize(root, [root])
            (root / "scalar.js").write_text("2")
            with self.assertRaisesRegex(ValueError, "script changed"):
                engine_report.summarize(root, [root])

    @patch.object(engine_matrix, "workloads", return_value=[("scalar", "1", 1)])
    def test_paired_summary_uses_trial_identity(self, _):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "hosts.json").write_text(json.dumps({'old': 'a' * 64, 'new': 'b' * 64}))
            (root / "scalar.js").write_text("1")
            rows = []
            for name, factor in (("old", 2), ("new", 1)):
                for i in (range(16) if name == "old" else reversed(range(16))):
                    n = (i + 1) * factor
                    rows.append(json.dumps(dict(trial=i, case="scalar", engine=name, batches=[n]*7,
                                                ns=n, compile_ns=5, rss=1000, wall_ns=12)))
            (root / "runs.jsonl").write_text("\n".join(rows))
            report = engine_report.summarize(root, [root], ("old", "new"))
            self.assertEqual(report["scalar"]["paired"], dict(ratio=0.5, faster=16, slower=0))

    def test_unicode_inputs_have_equal_width_and_a_negative_control(self):
        import engine_records

        cases = {name: (source, result) for name, source, result in
                 engine_records.records(Path(), False, False) if name.startswith("unicode-")}
        self.assertEqual(cases.pop("unicode-fill")[1], 128 + 65536 + 65663)
        self.assertEqual(cases.pop("unicode-build")[1], 256 + 65536 + 65663)
        self.assertEqual(len(cases), 7)
        for name, (source, result) in cases.items():
            good = json.loads(source.split(",s=", 1)[1].split(";return", 1)[0])
            bad = json.loads(source.split("!r.test(", 1)[1].split(")?", 1)[0])
            self.assertEqual(len(good.encode("utf-16-le")) // 2, result, name)
            self.assertEqual(result, 512)
            self.assertEqual(bad[:-1], good)

    def test_batch_deadline_preserves_partial_evidence(self):
        import engine_records

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            host = root / "engine"
            host.write_bytes(b"example")
            folder = root / "partial"
            argv = ["runner", ".", str(folder), str(host), "--cases", "sort-number-32"]
            with patch("sys.argv", argv), patch.object(
                    engine_matrix, "measure", return_value=(1, [2] * 7, 3, 4)) as measure, patch.object(
                    engine_matrix.time, "monotonic", side_effect=[100, 101, 380]):
                with self.assertRaisesRegex(TimeoutError, "trial-range"):
                    engine_matrix.main(engine_records.records)
            self.assertEqual(measure.call_count, 1)
            self.assertEqual(measure.call_args.kwargs["deadline"], 380)
            self.assertEqual(len((folder / "runs.jsonl").read_text().splitlines()), 1)
            with self.assertRaisesRegex(ValueError, "incomplete"):
                engine_report.summarize(root, [folder], records=True, cases=["sort-number-32"])

    def test_split_record_runs_keep_rotation_and_require_full_coverage(self):
        import engine_records

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            hosts = [root / name for name in ("a", "b", "c")]
            for host in hosts:
                host.write_bytes(host.name.encode())
            names = ["record-fixed", "record-shuffled"]
            folders = []
            for start, end in [(0, 5), (5, 16)]:
                folder = root / str(start)
                folders.append(folder)
                argv = ["runner", ".", str(folder), *map(str, hosts), "--cases", *names,
                        "--trial-range", str(start), str(end)]
                with patch("sys.argv", argv), patch.object(
                        engine_matrix, "measure", return_value=(1, [2] * 7, 3, 4)):
                    engine_matrix.main(engine_records.records)
                rows = [json.loads(row) for row in (folder / "runs.jsonl").read_text().splitlines()]
                self.assertEqual(len(rows), (end - start) * 6)
                for i, row in enumerate(rows[::6], start):
                    self.assertEqual((row["trial"], row["engine"], row["case"]),
                                     (i, hosts[i % 3].name, names[i % 2]))
            result = engine_report.summarize(root, folders, records=True, cases=names)
            self.assertEqual(set(result), set(names))
            with self.assertRaisesRegex(ValueError, "incomplete"):
                engine_report.summarize(root, folders[:1], records=True, cases=names)
            with self.assertRaisesRegex(ValueError, "unexpected record"):
                engine_report.summarize(root, folders, records=True, cases=names[:1])
            with self.assertRaisesRegex(ValueError, "unknown or duplicate"):
                engine_report.summarize(root, folders, records=True, cases=names * 2)

    def test_stable_wins_require_both_thresholds(self):
        rows = {k: {"comparisons": {"reference": dict(ratio=r, faster=n)}}
                for k, r, n in [("win", 0.9, 12), ("mixed", 0.8, 11), ("loss", 1.1, 5)]}
        score = dict(engine_report.scorecard(rows))["reference"]
        self.assertEqual(score["stable_wins"], 1)
        self.assertEqual(score["remaining"], ["loss", "mixed"])
