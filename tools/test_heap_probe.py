import unittest
from unittest.mock import patch

import heap_probe


ROW = ("fuel=5 allocations=10 peak_bytes=400 collections=1 reclaimed=4 "
       "live_entries=6 live_bytes=300 retained_entries=2 retained_bytes=100 traced=2")


class HeapProbeTests(unittest.TestCase):
    def test_scaling(self):
        work = heap_probe.cases()
        self.assertEqual(len(work), 36)
        self.assertEqual(work["native-filter-1024"][1], 1024)
        self.assertEqual(work["empty-0"][1], 0)

    def test_accounting(self):
        self.assertEqual(heap_probe.parse(ROW)["live_entries"], 6)
        self.assertEqual(heap_probe.parse(ROW + " snapshot_growths=3")["snapshot_growths"], 3)
        for invalid in [ROW + " fuel=5", ROW.replace("traced=2", "unknown=2"),
                        ROW.replace("allocations=10", "allocations=9"),
                        ROW.replace("peak_bytes=400", "peak_bytes=200"),
                        ROW.replace("retained_entries=2", "retained_entries=7"),
                        ROW.replace("traced=2", "traced=-1")]:
            with self.assertRaises(ValueError):
                heap_probe.parse(invalid)

    @patch("heap_probe.dispatch_probe.digest", return_value="stable")
    @patch("heap_probe.subprocess.run")
    def test_runner_integrity(self, run, digest):
        run.return_value.stdout = ROW
        with self.assertRaises(ValueError):
            heap_probe.measure("runner", heap_probe.cases())
        digest.side_effect = ["before", "after"]
        with self.assertRaisesRegex(ValueError, "runner changed"):
            heap_probe.measure("runner", {"single": ("42", 42)})
