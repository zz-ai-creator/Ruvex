import io
import json
from contextlib import redirect_stdout
import unittest
from unittest.mock import patch

import op_baseline
import rvbench


class EntryTests(unittest.TestCase):
    def test_delegates_without_rewriting_arguments_or_exit_status(self):
        for name in (*rvbench.MODES, *rvbench.TOOLS):
            with patch.object(rvbench.subprocess, "run") as launch:
                launch.return_value.returncode = 3
                self.assertEqual(rvbench.main([name, "--suite", "combined"]), 3)
                args = launch.call_args.args[0]
                self.assertEqual(args[-2:], ["--suite", "combined"])
                self.assertEqual(args[1], "-B")
                if name in rvbench.MODES:
                    self.assertEqual(args[-3], name)

    def test_priorities_reject_stale_inventory_before_ranking(self):
        engine = {"role": "ruvex", "version": "ruvex-engine-0.1.0+diagnostic-general.stale"}
        report = {"session": {"engines": [engine]}}
        with patch.object(rvbench.op_trend, "verified", return_value=report), \
             patch.object(rvbench, "priorities", return_value=[]) as rank, \
             patch("sys.stderr", io.StringIO()), redirect_stdout(io.StringIO()):
            with self.assertRaises(SystemExit) as stopped:
                rvbench.main(["priorities", "."])
            self.assertEqual(stopped.exception.code, 2)
            rank.assert_not_called()
            engine["version"] = "ruvex-engine-0.1.0" + rvbench.op_build.inventory_tag()
            self.assertEqual(rvbench.main(["priorities", "."]), 0)
            rank.assert_called_once_with(report, "quickjs-ng")

    def test_list_exposes_only_pinned_names_and_digests(self):
        out = io.StringIO()
        with redirect_stdout(out):
            self.assertEqual(rvbench.main(["list"]), 0)
        self.assertEqual(json.loads(out.getvalue()), {k: v[0] for k,v in op_baseline.SUITES.items()})

    def test_ordering_and_holdout_exclusion(self):
        def row(ns, losses):
            return dict(a={"ns": ns}, b={"ns": 100},
                        comparisons={"b": dict(ratio=ns/100, slower=losses, faster=16-losses)})

        report = dict(roles={"ruvex": "a", "boa": "b"}, regressions=["object-a"],
                      suite=op_baseline.SUITE, cases={
                          "object-a": row(90, 0), "object-b": row(130, 15),
                          "object-c": row(180, 11), "object-d": row(140, 12),
                          "object-e": row(80, 3), "control-a": row(200, 16)})
        groups = rvbench.priorities(report, "boa")["groups"]
        self.assertEqual(set(groups), {"object"})
        self.assertEqual([r["case"] for r in groups["object"]],
                         ["object-a", "object-d", "object-b", "object-c"])
        report["suite"] = op_baseline.SUITES["holdout"][0]
        with self.assertRaises(ValueError):
            rvbench.priorities(report, "boa")
