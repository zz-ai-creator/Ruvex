import unittest
from unittest.mock import patch

import stability


class Stability(unittest.TestCase):
    def repeat(self, trials, primary="normal", historical="limit-fuel", span=55, offset=5):
        probes = [dict(profile="primary", status=s, offset=5) for s in trials]
        paired = [dict(profile="primary", status="normal", outcome="execution-match",
                       offset=5, clock_reads=10, clock_range_ms=span)]
        with patch.object(stability.limits, "measure", side_effect=probes), \
                patch.object(stability.limits, "paired_fuel", return_value=paired) as clock:
            row = stability.repeat(dict(path="a", phase="positive"), "strict", b"source",
                                   "driver", 100, historical, primary, offset)
            self.assertEqual(row["trials"], probes)
            self.assertEqual(clock.called, "paired" in row)
            return row

    def test_primary_match_does_not_hide_fuel_pauses(self):
        row = self.repeat(["limit-fuel"] * 3)
        self.assertEqual(row["primary"], "normal")
        self.assertEqual(row["paired"][0]["clock_range_ms"], 55)
        self.assertIn("paired", self.repeat(["normal"] * 3, "limit-fuel"))
        self.assertIn("paired", self.repeat(["normal", "limit-fuel", "normal"]))

    def test_uniform_fuel_history_still_records_the_clock(self):
        row = self.repeat(["normal"] * 3, span=0)
        self.assertFalse(row["varied"])
        self.assertIn("paired", row)
        row = self.repeat(["limit-fuel"] * 3, "limit-fuel")
        self.assertTrue(row["varied"])
        self.assertNotIn("paired", self.repeat(["limit-work"] * 3, "limit-work", "limit-work"))

    def test_change_of_offset_alone_requires_clock_evidence(self):
        with self.assertRaises(ValueError):
            self.repeat(["limit-fuel"] * 3, "limit-fuel", span=0, offset=6)
        with self.assertRaises(ValueError):
            self.repeat(["limit-work"] * 3, "limit-work", "limit-work", offset=6)
        row = self.repeat(["normal"] * 3, offset=6)
        self.assertTrue(row["varied"])
        self.assertEqual(row["primary_offset"], 6)

    def test_clock_cannot_explain_other_faults(self):
        for status in ("limit-work", "limit-storage", "runtime-TypeError"):
            with self.assertRaises(ValueError):
                self.repeat(["normal", "limit-fuel", status])
        with self.assertRaises(ValueError):
            self.repeat(["limit-fuel"] * 3, span=0)
        with self.assertRaises(ValueError):
            self.repeat(["limit-fuel"] * 3, historical="limit-work")

    def test_selection_includes_recovered_modes_and_excludes_intl(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory

        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "summary.json").write_text('{"driver":"hash","ledger":"hash"}')
            a, b, c = ("a", "strict"), ("a", "sloppy"), ("b", "strict")
            frozen = {a: ["limit", "limit-fuel"], b: ["mismatch", "parse-SyntaxError"],
                      c: ["limit", "limit-helper"]}

            def load(core, scopes, offsets):
                offsets.update(dict.fromkeys(frozen, 42))
                scopes.update({a: "staging", b: "staging", c: "intl"})
                return {}, dict.fromkeys(scopes, "normal")

            entries = [(dict(path=k[0]), k[1], b"packet") for k in frozen]
            with patch.object(stability.trend, "frozen_modes", return_value=frozen), \
                    patch.object(stability.compare, "load", side_effect=load), \
                    patch.object(stability.run, "linked_sources", return_value=entries), \
                    patch.object(stability.run, "INDEX_DIGEST", "hash"), \
                    patch.object(stability.run, "digest", return_value="hash"), \
                    patch.object(stability, "repeat") as repeat:
                result = stability.audit(None, None, root, "host")
                self.assertEqual(result["modes"], 1)
                self.assertEqual(repeat.call_args.args[1], "strict")
                self.assertEqual(repeat.call_args.args[-3:], ("limit-fuel", "normal", 42))
                entries.pop(0)
                with self.assertRaisesRegex(ValueError, "missing modes"):
                    stability.audit(None, None, root, "host")
