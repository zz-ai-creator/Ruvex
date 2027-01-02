"""Offline harness checks. No engine binaries or BrowserBench downloads required."""

import contextlib
import io
import json
import unittest
from unittest.mock import patch

import compare_costs
import report
import run


class KeyControls(unittest.TestCase):
    def test_pairs_only_change_selected_table(self):
        rows = list(run.cases("keys", False))
        self.assertEqual(len(rows), 6)
        for op, expected in [("insert", 2400), ("overwrite", 2400), ("read", 16128)]:
            pair = {name: (body, value) for name, body, value in rows}
            body, value = pair[op + "-numbers"]
            self.assertEqual(value, expected)
            self.assertEqual(
                pair[op + "-strings"],
                (body.replace("let k=numbers;", "let k=strings;"), expected),
            )


class SummaryTests(unittest.TestCase):
    def setUp(self):
        self.rows = [
            {
                "mode": "array",
                "trial": trial,
                "engine": name,
                "case": "grow",
                "engines": ["general", "candidate"],
                "sha256": name,
                "cpu": 2,
                "batch": 32,
                "rounds": 2,
                "median_ns": 1000 + 200 * trial,
            }
            for trial in range(2)
            for name in ("general", "candidate")
        ]

    def render(self):
        data = "\n".join(map(json.dumps, self.rows))
        out = io.StringIO()
        with (
            patch.object(report.Path, "read_text", return_value=data),
            patch.object(report, "cases", return_value=[("grow", "", 1)]),
            contextlib.redirect_stdout(out),
        ):
            report.summarize("sample")
        return out.getvalue()

    def test_failed_round_survives(self):
        self.rows[1]["error"] = "Paused"
        self.assertIn("grow\t1.100\tPaused (1/2)", self.render())

    def test_first_call_only(self):
        for row in self.rows:
            row.update(mode="once", first_ns=3000, batch=0)
            del row["median_ns"]
        self.assertIn("grow\t3.000\t3.000", self.render())

    def test_paired_regression(self):
        template = self.rows[0]
        self.rows = [
            dict(
                template,
                engines=["parent", "candidate"],
                engine=engine,
                rounds=16,
                trial=trial,
                median_ns=1100 if engine == "candidate" and trial < 12 else 1000,
            )
            for trial in range(16)
            for engine in ("parent", "candidate")
        ]
        self.assertIn("1.1000\t12\tregression", self.render())

        for row in self.rows:
            row["engines"] = ["decimal", "combined"]
            row["engine"] = "decimal" if row["engine"] == "parent" else "combined"
        self.assertIn("1.1000\t12\tregression", self.render())

    def test_incomplete(self):
        self.rows.pop()
        with self.assertRaises(ValueError):
            self.render()

    def test_duplicate(self):
        self.rows.append(self.rows[0])
        with self.assertRaises(ValueError):
            self.render()

    def test_mixed_build(self):
        self.rows[-1]["sha256"] = "another"
        with self.assertRaises(ValueError):
            self.render()


class MixedTests(unittest.TestCase):
    def test_controls_need_no_browserbench_cache(self):
        with patch.object(run, "sources", side_effect=AssertionError):
            rows = list(run.cases("mixed", False))
        self.assertEqual(
            {key for key, _, _ in rows},
            {
                "pushbatch",
                "pushcall",
                "interleave",
                "indexed",
                "records",
                "indexed_records",
            },
        )
        self.assertEqual(len(rows), 6)
        self.assertTrue(all(expected == sum(range(120)) for _, _, expected in rows))


class CostTests(unittest.TestCase):
    def test_counters_are_compared_separately_from_costs(self):
        before = {
            "case": "example",
            "mode": "array",
            "outcome": "Done(Number(1.0))",
            "fuel": 7,
            "allocations": 3,
            "peak_bytes": 200,
            "requested_bytes": 200,
            "collections": 0,
            "op.Set": 1,
        }
        after = {**before, "allocations": 2, "op.Set": 2, "fuel": 8}
        out = io.StringIO()
        with (
            patch.object(
                compare_costs,
                "load",
                side_effect=[{"example": before}, {"example": after}],
            ),
            patch.object(
                compare_costs, "cases", side_effect=[[("example", "", 1)], [], []]
            ),
            contextlib.redirect_stdout(out),
        ):
            compare_costs.compare("a", "b")
        self.assertIn("fuel,dispatch\t3\t2", out.getvalue())


if __name__ == "__main__":
    unittest.main()
