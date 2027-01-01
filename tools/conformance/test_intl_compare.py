import unittest

from intl_compare import compare_primary


class IntlComparison(unittest.TestCase):
    def test_diagnostics_cannot_replace_primary_matches(self):
        core = {("a", "strict"): "execution-match", ("a", "sloppy"): "mismatch"}
        rows = [dict(path="a", mode="strict", primary=dict(status="limit-fuel", outcome="limit"),
                     resumed_outcome="execution-match"),
                dict(path="a", mode="sloppy", primary=dict(status="normal", outcome="execution-match"))]
        groups, lost = compare_primary(core, {("a", "sloppy")}, rows)
        self.assertEqual(lost, [("a", "strict")])
        self.assertEqual(groups["mismatch", True, "normal"], 1)
        split = dict(rows[0], primary=dict(status="limit-helper", outcome="limit"),
                     bounded=dict(outcome="execution-match"))
        for bad in ([split, rows[1]], rows[:1], rows * 2, [dict(rows[0], path="b"), rows[1]],
                    [dict(rows[0], primary=dict(status="limit-fuel", outcome="execution-match")), rows[1]]):
            with self.assertRaises(ValueError):
                compare_primary(core, set(), bad)
