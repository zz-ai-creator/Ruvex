"""Protect the first-pass and resumed locale ledgers."""
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import locale_inventory as inventory


class LocaleInventory(unittest.TestCase):
    def test_icu_only_requires_temporal_metadata_for_unsupported(self):
        case = dict(path="example.js", features=[], phase="positive")
        entry = (case, "strict", b"packet")
        row = dict(status="unsupported-runtime", outcome="unsupported")
        with self.assertRaises(ValueError):
            inventory.check_icu_only("host", entry, row, {}, 10)
        case["features"].append("Temporal")
        inventory.check_icu_only("host", entry, row, {}, 10)
        for status in ("unsupported-host", "timeout", "limit-helper", "runtime-ReferenceError"):
            with self.assertRaises(ValueError):
                inventory.check_icu_only("host", entry, dict(row, status=status), {}, 10)

    def test_temporal_free_packets_must_agree_before_replay(self):
        entry = (dict(path="example.js", features=[], phase="positive"), "strict", b"packet")
        normal = dict(status="normal", offset=12, outcome="execution-match")
        paused = dict(status="limit-fuel", offset=8, outcome="limit")
        inventory.check_icu_only("host", entry, normal, dict(primary=normal), 10)
        for a, b in ((normal, paused), (paused, normal), (normal, dict(normal, offset=13)),
                     (paused, dict(paused, offset=7))):
            with self.assertRaisesRegex(ValueError, "primary divergence"):
                inventory.check_icu_only("host", entry, a, dict(primary=b), 10)

    def test_icu_only_continuation_cannot_replace_primary_or_drift(self):
        entry = (dict(path="a", phase="positive", features=[]), "strict", b"packet")
        replay = dict(status="normal", offset=23, first_pc=9, pauses=1, used=1234567)
        both = dict(primary=dict(status="limit-fuel", offset=9), bounded=dict(resume=replay))
        row = dict(status="limit-fuel", outcome="limit", offset=9)
        with patch.object(inventory.bounded_intl, "continue_task", return_value=replay) as probe:
            inventory.check_icu_only("host", entry, row, both, 10)
            probe.assert_called_once_with("host", b"packet", 9, 10)
        self.assertEqual(row["outcome"], "limit")
        self.assertEqual(row["resume"], replay)
        for change in (dict(status="limit-fuel"), dict(first_pc=8), dict(offset=24),
                       dict(used=1234568), dict(pauses=2)):
            with patch.object(inventory.bounded_intl, "continue_task", return_value=dict(replay, **change)):
                with self.assertRaises(ValueError):
                    inventory.check_icu_only("host", entry, row, both, 10)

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

    def test_all_intl_counts_only_real_fuel_recoveries(self):
        summary = dict(modes=6842, primary={"normal": 6466, "limit-helper": 370, "limit-fuel": 6},
                       bounded={"execution-match": 376, "segmented": 370, "continued": 8, "max_resumes": 5},
                       helper_source={"execution-match": 6834, "limit": 8},
                       resumed={"execution-match": 8})
        self.assertTrue(inventory.accepted(summary, all_intl=True))
        isolated = dict(summary, host="both", icu_only_host="icu",
                        icu_only={"normal": 3152, "unsupported-runtime": 3686, "limit-fuel": 4})
        self.assertTrue(inventory.accepted(isolated, all_intl=True))
        self.assertFalse(inventory.accepted(dict(isolated, host="icu"), all_intl=True))
        for counts in ({"normal": 6841}, {"normal": 6841, "timeout": 1},
                       {"normal": 6833, "limit-fuel": 9}):
            self.assertFalse(inventory.accepted(dict(isolated, icu_only=counts), all_intl=True))
        for field, value in [("execution-match", 375), ("segmented", 369), ("continued", 5),
                             ("continued", 9), ("max_resumes", 8)]:
            invalid = dict(summary, bounded={**summary["bounded"], field: value})
            self.assertFalse(inventory.accepted(invalid, all_intl=True))
        for primary in ({"normal": 6841}, {"normal": 6841, "timeout": 1},
                        {"normal": 6833, "limit-fuel": 9}):
            self.assertFalse(inventory.accepted(dict(summary, primary=primary), all_intl=True))
        self.assertFalse(inventory.accepted(dict(summary, resumed={"execution-match": 7}), all_intl=True))
        self.assertFalse(inventory.accepted(dict(summary, helper_source={"execution-match": 6833,
            "limit": 9}, resumed={"execution-match": 9}), all_intl=True))
        entry = ({"path": "sample.js", "phase": "positive"}, "strict", b"original")
        with patch.object(inventory.limits, "measure") as measure:
            first = dict(status="limit-helper", offset=2)
            row = inventory.evaluate("host", entry, first, None, 42, all_intl=True)
            self.assertNotIn("resume", row)
            measure.assert_not_called()
            first = dict(status="limit-fuel", offset=20)
            measure.return_value = dict(status="normal", pauses=1, first_pc=20)
            row = inventory.evaluate("host", entry, first, None, 42, all_intl=True)
            measure.assert_called_once_with("host", b"original", "helper-source-resume", 42)
            self.assertEqual((row["outcome"], row["resumed_outcome"]), ("limit", "execution-match"))

    def test_all_intl_selects_by_scope_and_verifies_each_mode(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            index = root / "cases.jsonl"
            case = dict(scope="intl", path="a.js", modes=["sloppy", "strict"], locale=[], phase="positive")
            other = dict(case, scope="staging", path="b.js", locale=["fr"])
            index.write_text(json.dumps(case) + "\n" + json.dumps(other), encoding="utf8")
            rows = [(case, m, b"a") for m in case["modes"]] + [(other, "strict", b"b")]
            with patch.object(inventory.run, "INDEX_DIGEST", inventory.run.digest(index)), \
                    patch.object(inventory.run, "linked_sources", return_value=rows), \
                    patch.object(inventory.run, "probe", return_value=[("normal", 17)] * 2) as primary, \
                    patch.object(inventory, "source_results", return_value=[dict(status="normal", offset=17)] * 2) as probe:
                summary = inventory.audit(index, root, root / "out", all_intl=True)
                self.assertEqual(primary.call_args.args[1], tuple(rows[:2]))
                self.assertEqual(summary["primary"], {"normal": 2})
                self.assertEqual(probe.call_args.args[3], "helper-source")
                self.assertEqual(summary["helper_source"], {"execution-match": 2})
                rows[1] = rows[0]
                with self.assertRaises((KeyError, ValueError)):
                    inventory.audit(index, root, root / "out", all_intl=True)

    def test_primary_requires_first_oversized_helper(self):
        case = dict(path="a", harness=["small", "big"], flags=[], scope="intl",
                    phase="positive", locale=[])
        def run(size, position):
            packet = inventory.run.packet(case, "strict", b"0", [b"1", b" " * size])
            with patch.object(inventory.run, "probe", return_value=[("limit-helper", position)]):
                return inventory.primary_intl("host", [(case, "strict", packet)], {("a", "strict")}, 42)
        row = run(65537, 1)["a", "strict"]
        self.assertEqual((row["helper"], row["helper_bytes"], row["outcome"]), ("big", 65537, "limit"))
        for size, position in [(65536, 1), (65537, 0), (65537, 2)]:
            with self.assertRaises(ValueError):
                run(size, position)

    def test_primary_fuel_offset_cannot_change_in_replay(self):
        row = dict(status="limit-fuel", offset=37)
        inventory.check_primary(row, row)
        for change in (dict(status="normal"), dict(offset=38)):
            with self.assertRaisesRegex(ValueError, "diverged"):
                inventory.check_primary(row, dict(row, **change))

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
