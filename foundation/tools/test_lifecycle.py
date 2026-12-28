"""Integrity checks for the independent dynamic-container probe."""

import unittest

import lifecycle as lc


class Lifecycle(unittest.TestCase):
    def setUp(self):
        self.text = ("0 4096 4096 0 0 50 70 0 0 0 0 0 0\n"
                     "1 0 4096 0 0 0 20 0 0 0 0 0 0\n"
                     "2 0 0 0 4096 0 0 0 10 0 0 0 31")
        self.timed = lc.parse(self.text)
        self.audit = lc.parse(self.text.replace("70 0 0 0 0 0", "900 0 0 4096 0 0"))

    def test_audit_times_are_never_scored(self):
        m = lc.summarize(self.timed, self.audit)
        self.assertEqual(m["total_ns"], 150)
        self.assertEqual(m["growth_max_ns"], 70)
        self.assertEqual(m["peak_ns"], 120)
        self.assertEqual(lc.p99(list(range(100))), 98)

    def test_percentiles_pool_batches_across_runs(self):
        slow = lc.parse(self.text.replace("50 70", "50 270"))
        pair = self.timed, self.audit
        runs = [[pair, pair], [(slow, self.audit), pair]]
        a, b = lc.aggregate(runs)
        self.assertEqual(a["total_ns"], 250)
        self.assertEqual(a["growth_p99_ns"], 270)
        self.assertEqual(b["growth_p99_ns"], 70)
        with self.assertRaises(ValueError):
            lc.aggregate([runs[0], [pair]])

    def test_requires_separate_audit(self):
        for rows in [self.timed, self.audit]:
            with self.assertRaises(ValueError):
                lc.summarize(rows, rows)

    def test_check_every_frame(self):
        for broken in [self.text.replace("20 0 0 0 0 0 0", "20 0 0 0 0 0 1"),
                       self.text.replace("1 0 4096", "1 0 4095")]:
            altered = lc.parse(broken)
            with self.assertRaises(ValueError):
                lc.summarize(altered, self.audit)
            with self.assertRaises(ValueError):
                lc.compare([(self.timed, self.audit), (altered, self.audit)])

    def test_reject_corrupt_traces(self):
        for broken in ["", self.text.splitlines()[0], self.text[:-3],
                       self.text.replace("1 0 4096", "0 0 4096"),
                       self.text.replace("50 70 0", "50 70 1"),
                       self.text.replace("70 0 0 0", "70 0 0 4097")]:
            with self.assertRaises(ValueError):
                lc.parse(broken)
