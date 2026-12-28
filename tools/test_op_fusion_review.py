import unittest
from unittest.mock import patch

import op_fusion_review as review


class RotationTests(unittest.TestCase):
    def test_reject_reordered_trials_and_changed_hosts(self):
        hashes = {"unfused":"u","default":"d"}
        capture = [(hashes, [dict(trial=t, case="a", engine=e)
                    for t in (i,i+1) for e in (reversed(hashes) if t%2 else hashes)], "")
                   for i in range(0,16,2)]
        review.check_order(capture, ["a"], False, hashes)
        for changed, reverse in ((hashes, True), ({}, False)):
            with self.assertRaises(ValueError):
                review.check_order(capture, ["a"], reverse, changed)
        capture[4][1].reverse()
        with self.assertRaises(ValueError):
            review.check_order(capture, ["a"], False, hashes)

    def test_require_both_orders_and_redact(self):
        def data(n):
            return ("id", {}, {"private":dict(default=dict(rss=1), unfused=dict(rss=2),
                    paired=dict(ratio=1.06, slower=n, faster=16-n))})
        for n in (11,12):
            with patch.object(review,"read",side_effect=[data(16), data(n)]):
                result = review.review(None,None,"holdout-l2")
            self.assertNotIn("private", str(result))
            self.assertEqual(result["regressions"], int(n==12))
