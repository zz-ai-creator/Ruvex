import unittest

import dispatch


class DispatchTests(unittest.TestCase):
    def test_counts_require_stable_inventory(self):
        names = ("True", "Return")
        self.assertEqual(dispatch.decode("True=1 Return=0 end", names), {"True": 1, "Return": 0})
        for line in ("True=1 Return=0", "True=1 end", "True=1 True=2 end",
                     "Return=0 True=1 end", "True=-1 Return=0 end"):
            with self.assertRaises(ValueError):
                dispatch.decode(line, names)

    def test_unexecuted_task_has_no_counters(self):
        self.assertEqual(dispatch.decode("end", ("True",)), {})
        for line in ("normal -1", "normal", "unknown 0"):
            with self.assertRaises(ValueError):
                dispatch.status(line)

    def test_supplements_are_separate(self):
        items = list(dispatch.supplements())
        self.assertEqual(len(items), len({case["path"] for case, _, _ in items}))
        for case, _, packet in items:
            self.assertEqual(case["scope"], "supplement")
            self.assertTrue(packet)
