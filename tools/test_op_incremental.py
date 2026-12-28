"""Regression tests for per-reference reuse and mandatory retests."""
import json
from pathlib import Path
import sqlite3
import tempfile
import unittest

import op_baseline as ops
import op_incremental as inc


class IncrementalTests(unittest.TestCase):
    def setUp(self):
        self.outcomes = {name: "passed" for name in ops.workloads()}
        self.rows = [(500-i, {"boa": {"identity": "match", "outcomes": self.outcomes}})
                     for i in range(3)]

    def plan(self, mode="quick", key="match", role="boa", now=502, rotation=0):
        return inc.plan(self.rows, key, role, mode, now, rotation)

    def test_diagnostic_pair_must_use_actual_reference(self):
        import op_identity as identity

        with tempfile.TemporaryDirectory() as tmp:
            paths = [Path(tmp) / name for name in ("a", "b")]
            for path, role in zip(paths, ("ruvex", "v8")):
                path.write_bytes(role.encode())
                record = dict(role=role, version="test", build="a"*64,
                              binary=identity.digest(path.read_bytes()))
                path.with_suffix(".build.json").write_text(json.dumps(record))
            with self.assertRaisesRegex(ValueError, "role or binary"):
                identity.build_records(paths)
            records = identity.build_records(paths, ("ruvex", "v8"))
            self.assertEqual(records[1]["role"], "v8")

    def test_three_passes_and_rotation(self):
        plan = self.plan()
        self.assertEqual(list(plan.values()).count("required"), 3)
        self.assertEqual(list(plan.values()).count("reuse"), 31)
        sampled = {name for i in range(17) for name, reason in self.plan(rotation=i).items()
                   if reason == "sample"}
        self.assertEqual(len(sampled), 33)
        self.rows.pop()
        self.assertNotIn("reuse", self.plan().values())

    def test_expiry_and_identity(self):
        for mode in inc.FORCE:
            self.assertEqual(set(self.plan(mode).values()), {"required"})
        for plan in [self.plan(key="new"), self.plan(role="v8"), self.plan(now=1),
                     self.plan(now=500+inc.DAY)]:
            self.assertNotIn("reuse", plan.values())
        self.outcomes.update(dict.fromkeys(self.outcomes, "leading"))
        self.assertIn("reuse", self.plan(now=500+inc.DAY).values())
        self.assertNotIn("reuse", self.plan(now=500+7*inc.DAY).values())

    def test_stability_and_loss(self):
        for state in ("unstable", "failing", "near", "regressed"):
            self.outcomes["array-stack"] = state
            self.assertNotEqual(self.plan()["array-stack"], "reuse")
        self.assertEqual(inc.classify([.74]*16), "leading")
        self.assertEqual(inc.classify([.8]*16), "passed")
        self.assertEqual(inc.classify([.95]*16), "near")
        self.assertEqual(inc.classify([.8]*14+[1.2]*2), "unstable")
        self.assertEqual(inc.classify([.7]*16, True), "regressed")
        self.assertEqual(inc.classify([1.]*16), "failing")
        with self.assertRaises(ValueError):
            inc.classify([.6]*15)

    def test_screen_loss_requires_three_new_formal_observations(self):
        db = sqlite3.connect(":memory:")
        try:
            inc.schema(db)
            self.assertEqual(inc.pending(db, "boa", "key"), (0, set()))
            db.execute("INSERT INTO losses VALUES ('boa','key','number-add',0)")
            for i in range(3):
                self.assertEqual(inc.pending(db, "boa", "key")[1], {"number-add"})
                db.execute("INSERT INTO observations VALUES (?,?,?,?,?,?)", (i,i,i,i,b"{}",str(i)))
            self.assertEqual(inc.pending(db, "boa", "key")[1], set())
            with self.assertRaises(sqlite3.IntegrityError):
                db.execute("INSERT INTO observations VALUES ('new',1,1,4,'','')")
            with self.assertRaisesRegex(ValueError, "damaged"):
                inc.recent(db)
        finally:
            db.close()


class SuiteTests(unittest.TestCase):
    def test_independent_databases_and_retest_inventory(self):
        import op_history
        files = {op_history.database(Path("target"), name) for name in ops.SUITES}
        self.assertEqual(len(files), len(ops.SUITES))
        for name in ops.SUITES:
            if name == "boa":
                from unittest.mock import patch
                with patch.dict("os.environ", {"RUVEX_BOA_SCRIPTS": ""}):
                    with self.assertRaisesRegex(ValueError, "RUVEX_BOA_SCRIPTS"):
                        ops.workloads(name)
                continue
            cases = ops.workloads(name)
            for mode in inc.FORCE:
                self.assertEqual(inc.plan([], "x", "boa", mode, 1, 0, suite=name),
                                 dict.fromkeys(cases, "required"))
            self.assertEqual(set(inc.plan([], "x", "boa", "quick", 1, 0, suite=name)), set(cases))
        with self.assertRaises(ValueError):
            op_history.database(Path("target"), "../other")
