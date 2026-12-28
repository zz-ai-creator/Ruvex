import unittest

import op_general


class TransferTests(unittest.TestCase):
    def setUp(self):
        self.reports = {s: dict(session=dict(protocol=1, environment=2, engines=[3]),
                                roles={"before": "old", "quickjs-ng": "ng"}, trials=16,
                                cases={"secret": dict(comparisons=dict(
                                    old=dict(ratio=.95, faster=12, slower=4), ng=dict(ratio=2)))})
                        for s in op_general.SUITES}

    def test_no_leak_or_average_override(self):
        result = op_general.assess(self.reports)
        self.assertTrue(result["transfer_signal"])
        self.assertNotIn("secret", str(result))
        self.reports["fallback"]["cases"]["secret"]["comparisons"]["old"].update(
            ratio=1.06, slower=12, faster=4)
        self.assertFalse(op_general.assess(self.reports)["no_stable_regression"])

    def test_no_transfer_claim_for_tie(self):
        self.reports["holdout"]["cases"]["secret"]["comparisons"]["old"]["ratio"] = 1
        self.assertFalse(op_general.assess(self.reports)["transfer_signal"])

    def test_different_build(self):
        self.reports["combined"]["session"]["engines"] = [4]
        with self.assertRaises(ValueError):
            op_general.assess(self.reports)

    def test_linked_builds(self):
        import copy
        import op_ablation

        def run(current, previous):
            reports = copy.deepcopy(self.reports)
            for r in reports.values():
                r["session"]["engines"] = [dict(binary=x) for x in (current, 4, 5, 6, previous)]
            return reports

        self.assertTrue(op_ablation.evaluate(run(2,1), run(3,2), run(3,1))["performance_evidence"])
        for control in (1, 3, 7):
            with self.assertRaises(ValueError):
                op_ablation.evaluate(run(2,1), run(3,control), run(3,1))

    def test_all_reserves_exclude_diagnostics(self):
        import op_baseline
        import op_resident
        import op_incremental
        import op_trend
        import rvbench
        seen = set()
        for name, (identity, _) in op_baseline.SUITES.items():
            if not op_baseline.reserved(name):
                continue
            cases = op_baseline.workloads(name)
            for script, expected in cases.values():
                self.assertNotIn(script, seen)
                seen.add(script)
                self.assertIsInstance(expected, int)
            with self.assertRaises(ValueError):
                rvbench.priorities(dict(suite=identity), "boa")
            with self.assertRaises(ValueError):
                op_trend.trend(dict(suite=identity), dict(suite=identity))
            with self.assertRaises(ValueError):
                op_resident.run(None, [], [], suite=name)
            self.assertEqual(op_incremental.plan([], "ok", "boa", "quick", 501, 0, suite=name),
                             dict.fromkeys(cases, "required"))
        self.assertEqual(len(seen), 78)

    def test_coverage_is_not_acceptance(self):
        import op_coverage
        rows = op_coverage.coverage()
        self.assertEqual({r["layer"] for r in rows.values()}, set(range(8)))
        for row in rows.values():
            if 0 <= row["layer"] <= 5:
                self.assertEqual(row["status"], "count-only")
                self.assertGreaterEqual(row["percent"], row["target_percent"])
            else:
                self.assertEqual(row["status"], "unverified")

    def test_unfused_cannot_be_frozen_or_used_for_other_engines(self):
        import op_build
        with self.assertRaises(ValueError):
            op_build.build("boa", unfused=True)
        with self.assertRaises(ValueError):
            op_build.build("ruvex", "a"*40, unfused=True)
