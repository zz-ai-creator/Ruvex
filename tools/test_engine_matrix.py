"""Offline checks for benchmark input integrity and complete paired samples."""
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import engine_matrix
import engine_report


class EngineReportTests(unittest.TestCase):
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

    def test_operation_baseline(self):
        import op_baseline

        cases = op_baseline.workloads()
        self.assertEqual(len(cases), 36)
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            hosts = [root / name for name in op_baseline.ROLES]
            for host in hosts:
                host.write_text(host.name)
            folders = []

            def measure(host, source, answer, **kwargs):
                cost = 110 if host == hosts[0] else 100
                return 1, [cost] * 7, 1, 1

            with patch.object(engine_matrix, "measure", measure):
                for i in (0, 8):
                    folders.append(root / str(i))
                    engine_matrix.run_trials(folders[-1], hosts, cases, list(cases), i, i+8)
            names = list(op_baseline.ROLES)
            result = op_baseline.verify(folders, names)
            self.assertEqual(result["scorecard"]["quickjs-ng"]["total"], 33)
            self.assertEqual(len(result["regressions"]), 36)
            with self.assertRaisesRegex(ValueError, "incomplete"):
                op_baseline.verify(folders[:1], names)
            path = folders[0] / "runs.jsonl"
            lines = path.read_bytes().splitlines(keepends=True)
            lines[0], lines[1] = lines[1], lines[0]
            path.write_bytes(b"".join(lines))
            with self.assertRaisesRegex(ValueError, "rotation"):
                op_baseline.verify(folders, names)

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
            (folder / "hosts.json").write_text('{"engine":"hash"}')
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
            (root / "hosts.json").write_text('{"test":"hash"}')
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
            (root / "hosts.json").write_text('{"old":"a","new":"b"}')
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
