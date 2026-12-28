import unittest

import op_baseline
import op_incremental
import op_resident
import op_scale


class CompositeTests(unittest.TestCase):
    def test_separate_inputs(self):
        seen = set()
        for name, size in (("access", 27), ("callbacks", 12), ("decimal", 5), ("arguments", 32), ("fallback", 12), ("combined", 8), ("scaling", 18), ("holdout", 6)):
            suite = op_baseline.workloads(name)
            self.assertEqual(len(suite), size)
            for source, expected in suite.values():
                self.assertNotIn(source, seen)
                self.assertIsInstance(expected, int)
                seen.add(source)

    def test_access_intervals_are_paired_by_engine_and_trial(self):
        rows = [dict(engine=e, case=k, trial=i, ns=100 + i + cost * int(k.split("-")[-1]))
                for k in op_baseline.workloads("access") for i in range(16)
                for e, cost in (("left", 9), ("right", 5))]
        engines = ["left", "right"]
        captured = [(None, rows, None)]
        report = op_baseline.access_costs(engines, captured)
        self.assertEqual(report["right"]["16-256"]["own"]["ns_per_iteration"]["median"], 5)
        self.assertEqual(report["left"]["16-64"]["local"]["ns_per_iteration"]["median"], 9)
        rows.append(rows[0])
        with self.assertRaisesRegex(ValueError, "duplicate"):
            op_baseline.access_costs(engines, captured)
        rows.pop()
        rows.pop()
        with self.assertRaisesRegex(ValueError, "incomplete"):
            op_baseline.access_costs(engines, captured)

    def test_access_gaps_pair_before_medians_and_preserve_sign(self):
        # Both medians are 10 but most paired differences are negative.
        rows = []
        for i in range(16):
            for engine, slope in (("a", (0, 10, 20)[i % 3]),
                                  ("b", (10, 20, 0)[i % 3])):
                for case in op_baseline.workloads("access"):
                    name, size = case.split("-")
                    cost = 5 + (slope if name == "own" else 0)
                    rows.append(dict(engine=engine, case=case, trial=i,
                                     ns=200 + i + cost * int(size)))
        gaps = op_baseline.access_costs(["a", "b"], [(None, rows, None)], gaps=True)
        self.assertEqual(list(gaps), ["b"])
        for interval in gaps["b"].values():
            self.assertEqual(interval["own"]["delta_ns"]["median"], -10)
            self.assertEqual(interval["local"]["ns_per_iteration"]["median"], 0)
            self.assertEqual(interval["parent"]["delta_ns"]["median"], 10)

    def test_holdout_cannot_be_sampled(self):
        with self.assertRaisesRegex(ValueError, "independent"):
            op_resident.run(None, [], [], suite="holdout")
        cases = op_baseline.workloads("holdout")
        rows = [(500-i, {"boa": dict(identity="ok", outcomes=dict.fromkeys(cases, "leading"))})
                for i in range(3)]
        self.assertEqual(op_incremental.plan(rows, "ok", "boa", "quick", 501, 0, suite="holdout"),
                         dict.fromkeys(cases, "required"))

    def test_growth_uses_actual_stage_length(self):
        cases = op_baseline.workloads("scaling")
        report = dict(suite=op_baseline.SUITES["scaling"][0], roles={"ruvex": "host"},
                      cases={k: {"host": dict(ns=10*int(k.split("-")[-1]), rss=100)} for k in cases})
        result = op_scale.summarize(report)["engines"]["ruvex"]
        self.assertEqual(result["map"]["ns_per_input"], [20,20,20])
        self.assertEqual(result["pipeline"]["ns_per_input"], [10,10,10])
        self.assertEqual(result["reduce"]["median_log_slope"], 1)
        del report["cases"]["factory-4"]
        with self.assertRaises(ValueError):
            op_scale.summarize(report)
