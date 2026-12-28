import json
import unittest

import task_phases as phases


class TaskPhases(unittest.TestCase):
    def test_access_uses_identical_inputs_across_process_modes(self):
        import isolated_calls
        self.assertEqual(phases.SUITES["access"], isolated_calls.SUITES["access"][1])

    def test_spread_controls_change_only_call_operands(self):
        import isolated_calls
        cases = phases.SUITES["parameter-spread"]
        self.assertIs(cases, isolated_calls.SUITES["parameter-spread"][1])
        self.assertEqual(len(cases), 30)
        for label in phases.SUITES["parameters"]:
            fixed, expected = cases["fixed-" + label]
            spread, result = cases["spread-" + label]
            n = int(label.split("-")[-1])
            self.assertIn("a[0]=i;s+=f(...a)", spread)
            self.assertEqual(spread.replace("s+=f(...a)", "s+=f(i" + ",1" * (n - 1) + ")"), fixed)
            self.assertEqual(result, expected)

    def test_parameter_reads_have_matched_controls(self):
        import isolated_calls
        cases = phases.SUITES["parameters"]
        self.assertIs(cases, isolated_calls.SUITES["parameters"][1])
        self.assertEqual(len(cases), 15)
        for n in (2, 4, 8):
            for kind in ("formal", "array", "rest", "arguments", "strict"):
                source, expected = cases[f"{kind}-{n}"]
                self.assertIn("s+=f(i" + ",1" * (n - 1) + ")", source)
                self.assertEqual(expected, sum(range(1, 501)))

    def test_symbol_position_controls(self):
        import isolated_calls
        cases = phases.SUITES["symbol-position"]
        self.assertIs(cases, isolated_calls.SUITES["symbol-position"][1])
        self.assertEqual(len(cases), 12)
        for n in (16, 64, 256):
            for label, index in zip(("first", "middle", "last", "missing"),
                                    (0, n // 2, n - 1, n), strict=True):
                source, expected = cases[f"{label}-{n}"]
                self.assertIn(f"let k=a[{index}];", source)
                self.assertEqual(expected, 0 if index == n else 512)

    def test_symbol_deletion_controls(self):
        import isolated_calls
        cases = phases.SUITES["symbol-delete"]
        self.assertIs(cases, isolated_calls.SUITES["symbol-delete"][1])
        self.assertEqual(len(cases), 20)
        for width in (15, 16, 17, 64):
            source, expected = cases[f"control-{width}"]
            self.assertNotIn("delete ", source)
            self.assertEqual(expected, 32 * width)
            for label in ("first", "middle", "last", "missing"):
                source, expected = cases[f"{label}-{width}"]
                self.assertIn("delete o[k]", source)
                self.assertEqual(expected, 64)

    def test_totals_preserve_pairs_and_exclude_warmup(self):
        rows = [[900, 800, 700, 600, 1, 2, 8, 9]] * 3
        rows += [[i, 10 - i, 0, 5, 3, 4, 10, 12] for i in range(1, 10)]
        values = phases.costs(phases.decode(json.dumps(rows)))
        self.assertEqual(values["fresh"], 10)
        self.assertEqual(values["reuse"], 5)
        self.assertEqual(values["peak_first"], 10)
        self.assertEqual(values["fuel_second"], 4)

    def test_short_negative_and_inconsistent_samples(self):
        row = [10, 20, 30, 40, 5, 6, 70, 80]
        for bad in ([row] * 11, [row[:-1]] * 12, [[False] + row[1:]] * 12,
                    [[-1] + row[1:]] * 12, [row[:-1] + [69]] * 12):
            with self.assertRaises(ValueError):
                phases.decode(json.dumps(bad))

    def test_marginal_cost_excludes_fixed_setup(self):
        def sample(scale):
            return {k: [[20, 400 + scale * n, 0, 120 + 2 * scale * n, 1, 1, 0, 0]] * 12
                    for k, (_, n) in phases.SUITES["access"].items()}
        result = phases.access_costs([[sample(3), sample(4)]] * 16)
        self.assertEqual(result["first"][0]["16-256"]["own"]["ns_per_iteration"]["median"], 3)
        self.assertEqual(result["second"][1]["16-256"]["deep"]["ns_per_iteration"]["median"], 8)

    def test_sub_tick_stages_are_not_ratios(self):
        def trial(x):
            return {"a": [[0, 20, 0, x, 1, 1, 0, 0]] * 12}
        report = phases.report([[trial(20), trial(10)] for _ in range(16)], ["a"])["a"]
        self.assertNotIn("ratio", report["restart"])
        self.assertEqual(report["reuse"]["ratio"], 0.5)
        self.assertEqual(report["first"]["ratio"], 1)
