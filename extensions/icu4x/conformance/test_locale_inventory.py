"""Protect the first-pass and resumed locale ledgers."""
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import locale_inventory as inventory


class LocaleInventory(unittest.TestCase):
    def test_locale_selection_checks_identity_not_just_count(self):
        with tempfile.TemporaryDirectory() as tmp:
            part = Path(tmp)
            (part / "summary.json").write_text(json.dumps(dict(
                index=inventory.run.INDEX_DIGEST, bundled="full")), encoding="utf8")
            row = dict(path="example.js", mode="strict", locale=["fr"], bundled="unsupported-host")
            (part / "ledger.jsonl").write_text(json.dumps(row), encoding="utf8")
            expected = {("example.js", "strict")}
            inventory.check_locale_selection([part], expected, "full")
            with self.assertRaisesRegex(ValueError, "differ"):
                inventory.check_locale_selection([part], {("example.js", "sloppy")}, "full")
            with self.assertRaisesRegex(ValueError, "changed"):
                inventory.check_locale_selection([part], expected, "other")
            with self.assertRaisesRegex(ValueError, "duplicate"):
                inventory.check_locale_selection([part, part], expected, "full")

    def test_resume_cannot_hide_regressions(self):
        summary = dict(modes=688, standard_source={"execution-match": 682, "limit": 6},
                       resumed={"execution-match": 6})
        self.assertTrue(inventory.accepted(summary))
        for replay in ({}, {"execution-match": 5, "mismatch": 1}, {"execution-match": 7}):
            self.assertFalse(inventory.accepted(dict(summary, resumed=replay)))
        self.assertFalse(inventory.accepted(dict(summary, modes=689)))
        self.assertFalse(inventory.accepted(dict(summary, modes=689,
            standard_source={"execution-match": 682, "limit": 7}, resumed={"execution-match": 7})))
        self.assertFalse(inventory.accepted(dict(summary,
            standard_source={"execution-match": 681, "mismatch": 1, "limit": 6})))

    def test_source_only_preserves_status_and_offset(self):
        entry = ({"path": "example.js"}, "strict", b"unchanged")
        first = dict(status="limit-fuel", offset=9)
        for difference in (dict(status="limit-helper"), dict(offset=10)):
            with self.assertRaisesRegex(ValueError, "source-only divergence"):
                inventory.evaluate("host", entry, first, dict(first, **difference), 42)

    def test_resume_requires_original_suspension(self):
        entry = ({"path": "example.js"}, "strict", b"unchanged")
        initial = dict(status="limit-fuel", offset=9)
        with patch.object(inventory.run, "classify", return_value="limit"), \
                patch.object(inventory.limits, "measure") as measure:
            for count, pc in ((0, 9), (1, 8)):
                measure.return_value = dict(pauses=count, first_pc=pc)
                with self.assertRaisesRegex(ValueError, "suspension"):
                    inventory.evaluate("host", entry, initial, initial, 42)
                measure.assert_called_with("host", b"unchanged", "standard-source-resume", 42)
