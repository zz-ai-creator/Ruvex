import json
from pathlib import Path
import tempfile
import unittest
import trend


class Trends(unittest.TestCase):
    def test_inconsistent_scope_counts_fail_before_reporting(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            ledger = root / "ledger.jsonl"
            ledger.write_text(json.dumps(dict(path="a", mode="strict", scope="intl",
                                              outcome="limit", status="limit-work")) + "\n")
            summary = dict(index=trend.compare.INDEX_DIGEST, pin=trend.compare.PIN,
                           ledger=trend.compare.digest(ledger), total=1, results={"limit": 1},
                           details={"limit-work": 1}, scopes={"edition-review": {"limit": 1}})
            (root / "summary.json").write_text(json.dumps(summary))
            with self.assertRaisesRegex(ValueError, "invalid scope counts"):
                trend.compare.load(root, scopes={})

    def test_parallel_window(self):
        jobs = [dict(name=f"conformance ({n})", labels=["ubuntu-latest"],
                     started_at=f"2026-01-01T00:00:0{n}Z",
                     completed_at=f"2026-01-01T00:00:4{n}Z",
                     conclusion="success") for n in range(8)]
        stats = trend.metrics(jobs)
        self.assertEqual(stats["worker_seconds"], 320)
        self.assertEqual(stats["wall_seconds"], 47)
        self.assertEqual(stats["observed_runner_minutes"], {"ubuntu-latest": 8})
        with self.assertRaises(ValueError):
            trend.metrics(jobs[:-1])

    def test_gains_do_not_cancel_faults(self):
        a, b = ("a", "strict"), ("b", "strict")
        delta = trend.compare.diff({a:"execution-match", b:"unsupported"},
                                   {a:"mismatch", b:"execution-match"})
        self.assertEqual(delta["lost_matches"], 1)
        self.assertEqual(len(delta["gains"]), 1)

    def test_lost_matches_precede_new_faults_in_preview(self):
        faults = [dict(before="unsupported", after="limit", path=str(i)) for i in range(25)]
        lost = [dict(before=kind, after="unsupported") for kind in sorted(trend.compare.MATCHES)]
        rows = faults + lost
        self.assertEqual(trend.regression_preview(rows), lost + faults[:20 - len(lost)])
        self.assertEqual(rows, faults + lost)

    def test_regression_groups_preserve_modes_and_host_status(self):
        keys = [("a", "strict"), ("a", "sloppy"), ("b", "strict"), ("c", "strict")]
        old = dict.fromkeys(keys, "unsupported")
        old[keys[-1]] = "execution-match"
        delta = trend.compare.diff(old, dict.fromkeys(keys, "limit"))
        scopes = dict.fromkeys(keys, "edition-review")
        scopes[keys[-1]] = "intl"
        details = dict.fromkeys(keys, "limit-fuel")
        details[keys[2]] = "limit-work"
        groups = trend.regression_groups(delta["regressions"], scopes, details)
        self.assertEqual([(g["scope"], g["status"], g["modes"]) for g in groups],
                         [("edition-review", "limit-fuel", 2),
                          ("edition-review", "limit-work", 1), ("intl", "limit-fuel", 1)])
        self.assertEqual([g["files"] for g in groups], [1, 1, 1])
        self.assertEqual(groups[-1]["before"], "execution-match")
        self.assertEqual(delta["lost_matches"], 1)

    def test_development_exception_is_temporary_and_exact(self):
        path = "test/built-ins/Function/prototype/toString/built-in-function-object.js"
        row = dict(path=path, mode="strict", before="unsupported", after="limit")
        details = {(path, "strict"): "limit-work", (path, "raw"): "limit-work"}
        baseline = "50941831779"
        self.assertEqual(trend.gate([row], details, baseline, True), [])
        self.assertEqual(trend.gate([row], details, baseline, False), [row])
        self.assertEqual(trend.gate([row], details, "later", True), [row])
        faults = [dict(row, before="execution-match"), dict(row, mode="raw"),
                  dict(row, after="timeout"), dict(row, after="mismatch")]
        self.assertEqual(trend.gate([row] + faults, details, baseline, True), faults)
        details[path, "strict"] = "limit-fuel"
        self.assertEqual(trend.gate([row], details, baseline, True), [row])
