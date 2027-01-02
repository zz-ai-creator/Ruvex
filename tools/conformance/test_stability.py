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

    def test_independent_replay_requires_same_inputs_and_cost(self):
        row = dict(path="a", mode="strict", packet="p", primary="limit-fuel")
        first = dict(profile="primary", status="limit-fuel", offset=5, clock_range_ms=0)
        last = dict(profile="fuel-only", status="normal", offset=10, first_pc=5,
                    pauses=1, used=1500000, outcome="execution-match")
        prior = dict(packet="p", historical="limit-fuel", attempts=[first, last])
        check = stability.replay_cost
        self.assertEqual(check(row, prior, [first, last]), "repeatable")
        for change in (dict(packet="q"), dict(historical="limit-work")):
            with self.assertRaises(ValueError):
                check(row, dict(prior, **change), [first, last])
        for change in (dict(used=1500001), dict(first_pc=6), dict(pauses=2),
                       dict(offset=8), dict(profile="fuel-lookup")):
            with self.assertRaises(ValueError):
                check(row, prior, [first, dict(last, **change)])
        timed = dict(first, clock_range_ms=70)
        different = dict(last, used=1700000)
        with self.assertRaises(ValueError):
            check(row, prior, [timed, different])
        prior["attempts"] = [timed, last]
        self.assertEqual(check(row, prior, [timed, different]), "varied-with-clock")
        for change in (dict(profile="fuel-lookup"), dict(outcome="mismatch")):
            with self.assertRaises(ValueError):
                check(row, prior, [timed, dict(different, **change)])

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
