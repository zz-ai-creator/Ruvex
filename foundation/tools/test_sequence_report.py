"""Validate the lifetime and coverage boundaries of sequence comparisons."""
from itertools import product
import unittest

from sequence_report import SEQUENCES, COUNTS, WIDTHS, summarize


class SequenceReportTests(unittest.TestCase):
    def setUp(self):
        self.rows = [dict(run=i, arm=a, words=n, live=k, rolling=flag,
                          ns=(i+1)*(2 if a == "reused_std" else 1), sha256=a)
                     for i, a, n, k, flag in product(range(2), SEQUENCES, WIDTHS, COUNTS, range(2))]

    def test_lifetime_controls(self):
        results = list(summarize(self.rows))
        self.assertEqual(len(results), 56 * len(SEQUENCES))
        for _, _, _, arm, _, control, ratio, _ in results:
            if arm == "reusable":
                self.assertEqual((control, ratio), ("reused_std", 0.5))
            if arm == "wrapped":
                self.assertEqual((control, ratio), ("growing", 1))

    def test_reject_missing_duplicate_unpaired_or_unstable(self):
        for rows in (self.rows[:-1], self.rows + self.rows[-1:],
                     self.rows[:len(self.rows)//2]):
            with self.assertRaises(ValueError):
                list(summarize(rows))
        for defect in (dict(words=99), dict(sha256="changed"), dict(ns="nan")):
            with self.assertRaises(ValueError):
                list(summarize([self.rows[0] | defect] + self.rows[1:]))
