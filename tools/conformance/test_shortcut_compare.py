"""Keep engine agreement distinct from matching Test262 expectations."""
import unittest
from unittest.mock import patch

import shortcut_compare


class ShortcutComparisonTests(unittest.TestCase):
    def test_shared_failures_are_visible_and_separate(self):
        cases = [
            (dict(path="test/" + name, phase="positive"), "strict", "")
            for name in ("common", "changed", "matched", "pending", "capped")
        ]
        outputs = [
            [(status, 0) for status in ("runtime-TypeError", changed, "normal", "unsupported-feature", "limit")]
            for changed in ("normal", "runtime-RangeError")
        ]
        with patch.object(shortcut_compare.run, "digest", side_effect=str), \
                patch.object(shortcut_compare.run, "linked_sources", return_value=cases), \
                patch.object(shortcut_compare.run, "probe", side_effect=outputs):
            report = shortcut_compare.compare(["a", "b"], None, None, ["test/"])
        self.assertEqual(report["cases"], 5)
        self.assertEqual(report["shared_limits"], [["test/capped", "strict", "limit"]])
        self.assertEqual(report["shared_mismatches"], [["test/common", "strict", "runtime-TypeError"]])
        self.assertEqual(report["changes"], [["test/changed", "strict", "normal", "runtime-RangeError"]])
        self.assertEqual([row["mismatch"] for row in report["totals"]], [1, 2])

    def test_review_rules_preserve_raw_mismatches_and_changes(self):
        path = "test/built-ins/Array/prototype/sort/precise-length-1-no-access.js"
        cases = [(dict(path=path, phase="positive"), mode, "") for mode in ("strict", "sloppy")]
        failure = "runtime-Test262Error"
        outputs = [[(failure, 0), (other, 0)] for other in (failure, "normal")]
        with patch.object(shortcut_compare.run, "digest", side_effect=str), \
                patch.object(shortcut_compare.run, "linked_sources", return_value=cases), \
                patch.object(shortcut_compare.run, "probe", side_effect=outputs):
            report = shortcut_compare.compare(["a", "b"], None, None, ["test/"])
        self.assertEqual(report["edition_review"], [[path, "strict", failure, "singleton-sort"]])
        self.assertEqual(report["shared_mismatches"], [[path, "strict", failure]])
        self.assertEqual(report["changes"], [[path, "sloppy", failure, "normal"]])
        self.assertEqual([row["mismatch"] for row in report["totals"]], [2, 1])

    def test_scope_totals_keep_proposals_and_changes_visible(self):
        cases = [(dict(path="test/" + name, phase="positive", scope=name), "strict", "")
                 for name in ("core", "proposal", "edition-review")]
        outputs = [[("normal", 0), ("runtime-TypeError", 0), (other, 0)]
                   for other in ("normal", "limit")]
        with patch.object(shortcut_compare.run, "digest", side_effect=str), \
                patch.object(shortcut_compare.run, "linked_sources", return_value=cases), \
                patch.object(shortcut_compare.run, "probe", side_effect=outputs):
            report = shortcut_compare.compare(["a", "b"], None, None, ["test/"])
        self.assertEqual(len(report["changes"]), 1)
        for index, total in enumerate(report["totals"]):
            self.assertEqual(report["by_scope"]["proposal"][index]["mismatch"], 1)
            self.assertEqual(sum((rows[index] for rows in report["by_scope"].values()),
                                 shortcut_compare.Counter()), total)
