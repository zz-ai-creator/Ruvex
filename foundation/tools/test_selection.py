import unittest

from selection import FAMILIES, aggregate, check_rows, command, compare, integer_cases, parse, plans


class SelectionTests(unittest.TestCase):
    def test_pairs_and_thresholds(self):
        rows = []
        for arm, times in (("balanced", [10, 100, 200]), ("compact", [12, 115, 105])):
            for trial, ns in enumerate(times):
                rows.append(dict(arm=arm, holdout=False, label="3", case="lifetime",
                                 seed=trial, trial=trial, operation="read", ns=ns, cycles=None))
        total, phase, case = compare("array", rows, rows)
        self.assertEqual(total["tolerance"], 1.05)
        self.assertEqual(phase["tolerance"], 1.1)
        self.assertEqual(case["paired_ratio"], 1.15)
        self.assertEqual(case["review"], "regression")
        rows[0]["ns"] = 0
        self.assertEqual(next(compare("array", rows, rows))["review"], "resolution")
        with self.assertRaises(ValueError):
            list(compare("array", rows, rows[:-1]))

    def test_sum_before_median(self):
        records = [dict(trial=i, arm="a", ns=n, peak=100+n) for i, pair in
                   enumerate([(1, 90), (89, 2), (2, 3)]) for n in pair]
        row, = aggregate(records, ["arm"], ["ns", "peak"])
        self.assertEqual(row["ns"], 91)
        self.assertEqual(row["peak"], 189)

    def test_oracle_and_invalid_results(self):
        for hold in (False, True):
            cases = list(integer_cases(99, hold))
            lines = [f"{expected:x} 123 0" for _, _, expected in cases]
            results = list(parse("bigint", "test", lines, cases))
            check_rows("bigint", "test", results)
            with self.assertRaises(ValueError):
                check_rows("bigint", "test", [results[0]] * len(results))
            with self.assertRaises(ValueError):
                list(parse("bigint", "test", lines[1:], cases))
            lines[0] = "0 123 0"
            with self.assertRaises(ValueError):
                list(parse("bigint", "test", lines, cases))

    def test_control_and_candidates_have_distinct_commands(self):
        for family in FAMILIES:
            controls = set()
            for hold in (False, True):
                for case, arms in plans(family, hold):
                    controls.add(arms[0])
                    calls = [command(family, case, arm, "191") for arm in arms]
                    self.assertEqual(len({(name, tuple(args)) for name, args in calls}), len(arms))
            self.assertEqual(len(controls), 1)
