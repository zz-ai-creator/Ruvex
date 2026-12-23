"""The Unicode range diagnostic must keep the same counters across rotations."""
import unittest
from unittest.mock import patch

import range_cost


class RangeCost(unittest.TestCase):
    def test_stages_rotate_and_keep_cumulative_fuel(self):
        calls = []

        def measure(host, packet, profile, deadline):
            self.assertEqual(profile, "fuel-only")
            stage = 2 if b".test(s)" in packet else int(b"fromCodePoint" in packet)
            calls.append(stage)
            return dict(status="normal", used=(8, 12, 19)[stage])

        with patch.object(range_cost.limits, "measure", side_effect=measure):
            rows = list(range_cost.diagnose(None, 65537, 3, 4))
        self.assertEqual(calls, [0, 1, 2, 1, 2, 0, 2, 0, 1])
        self.assertEqual([r["delta"] for r in rows], [8, 4, 7])
        self.assertEqual([r["matches"] for r in rows], [0, 0, 4])
        self.assertEqual(len({r["packet_sha256"] for r in rows}), 3)
        for row in rows:
            self.assertEqual(len(row["process_ns"]), 3)
            self.assertEqual(row["median_process_ns"], sorted(row["process_ns"])[1])

    def test_changed_counter_is_not_a_valid_timing(self):
        replies = [dict(status="normal", used=i) for i in range(6)]
        with patch.object(range_cost.limits, "measure", side_effect=replies):
            with self.assertRaisesRegex(ValueError, "inconsistent"):
                list(range_cost.diagnose(None, 1, 2))

    def test_bounds_and_single_match(self):
        self.assertNotIn(b"let k=", range_cost.source(1, "match"))
        self.assertIn(b"k<8", range_cost.source(1, "match", 8))
        for count in (0, 257):
            with self.assertRaises(ValueError):
                range_cost.source(1, "match", count)
        for count in (0, 65):
            with self.assertRaises(ValueError):
                list(range_cost.diagnose(None, 1, count))
