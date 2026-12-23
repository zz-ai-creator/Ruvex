import unittest
import trend


class Trends(unittest.TestCase):
    def test_parallel_window(self):
        jobs = [dict(name=f"conformance ({n})", labels=["ubuntu-latest"],
                     started_at=f"2026-01-01T00:00:0{n}Z",
                     completed_at=f"2026-01-01T00:00:4{n}Z",
                     conclusion="success") for n in range(8)]
        stats = trend.metrics(jobs)
        self.assertEqual(stats["worker_seconds"], 320)
        self.assertEqual(stats["wall_seconds"], 47)
        self.assertEqual(stats["observed_runner_minutes"], {"ubuntu-latest": 8})
        with self.assertRaises(ValueError):
            trend.metrics(jobs[:-1])

    def test_gains_do_not_cancel_faults(self):
        a, b = ("a", "strict"), ("b", "strict")
        delta = trend.compare.diff({a:"execution-match", b:"unsupported"},
                                   {a:"mismatch", b:"execution-match"})
        self.assertEqual(delta["lost_matches"], 1)
        self.assertEqual(len(delta["gains"]), 1)

    def test_lost_matches_precede_new_faults_in_preview(self):
        faults = [dict(before="unsupported", after="limit", path=str(i)) for i in range(25)]
        lost = [dict(before=kind, after="unsupported") for kind in sorted(trend.compare.MATCHES)]
        rows = faults + lost
        self.assertEqual(trend.regression_preview(rows), lost + faults[:20 - len(lost)])
        self.assertEqual(rows, faults + lost)
