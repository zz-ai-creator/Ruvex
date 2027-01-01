"""Exercise provider coverage and profile isolation without engine binaries."""
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import merge_providers as merge
import probe


class ProviderCoverage(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.index = self.root / "cases.jsonl"
        self.core = self.root / "core"
        self.bundled = self.root / "bundled"
        self.core.write_bytes(b"core")
        self.bundled.write_bytes(b"full")
        self.case = dict(path="test/language/sample.js", features=["Temporal"],
                         locale=[], scope="edition-review", phase="positive", modes=["strict"])
        self.index.write_text(json.dumps(self.case), encoding="utf8")
        self.row = dict(path=self.case["path"], locale=[], mode="strict", core="limit-helper",
                        bundled="limit-helper", before="limit", after="limit",
                        standard_source=dict(core="runtime-TypeError", bundled="normal",
                                             before="mismatch", after="execution-match"))
        self.row["standard_source"]["bundled_offset"] = 5
        self.row["source_only"] = self.row["standard_source"].copy()
        self.summary = dict(index=probe.run.digest(self.index), core=probe.run.digest(self.core),
                            bundled=probe.run.digest(self.bundled), scope="providers",
                            changes={"limit -> limit": 1}, outcomes={"limit": 1}, partition=[0, 1], modes=1,
                            standard_source={"mismatch -> execution-match": 1},
                            lost_matches=0, standard_source_losses=0)

    def verify(self, count=1):
        (self.root / "summary.json").write_text(json.dumps(self.summary), encoding="utf8")
        (self.root / "ledger.jsonl").write_text((json.dumps(self.row) + "\n") * count, encoding="utf8")
        with patch.object(probe.run, "INDEX_DIGEST", self.summary["index"]):
            return merge.verify(self.index, self.core, self.bundled, [self.root])

    def test_supplemental_success_does_not_erase_primary_limit(self):
        result = self.verify()
        self.assertEqual(result["changes"], {"limit -> limit": 1})
        self.assertEqual(result["coverage_by_family"], {"temporal": {"standard-source": 1}})
        self.assertEqual(result["source_only"], {"mismatch -> execution-match": 1})

    def test_source_only_evidence_required_and_checked(self):
        original = self.row.pop("source_only")
        with self.assertRaisesRegex(ValueError, "replay selection"):
            self.verify()
        for change in (dict(bundled_offset=6), dict(core="runtime-RangeError"),
                       dict(bundled="limit-fuel", after="limit")):
            self.row["source_only"] = dict(original, **change)
            with self.assertRaisesRegex(ValueError, "source-only divergence"):
                self.verify()

    def test_intl_temporal_overlap_counted_once(self):
        case = dict(self.case, scope="intl")
        self.assertEqual(merge.provider_family(case), "intl-temporal")
        case["features"] = []
        self.assertEqual(merge.provider_family(case), "intl")
        case["path"] = "test/intl402/Temporal/Instant/sample.js"
        self.assertEqual(merge.provider_family(case), "intl-temporal")

    def test_shared_failures_cannot_hide_in_unchanged_totals(self):
        for status, outcome in [("runtime-TypeError", "mismatch"), ("limit-work", "limit"),
                                ("unsupported-host", "unsupported")]:
            row = dict(core=status, bundled=status, before=outcome, after=outcome, mode="strict")
            merge.transition(self.case, row)
            with self.assertRaisesRegex(ValueError, "unresolved bundled"):
                merge.coverage_path(self.case, row)

    def test_only_explicit_locale_host_gaps_can_be_deferred(self):
        case = dict(self.case, locale=["fr"])
        row = dict(bundled="unsupported-host", after="unsupported", mode="strict")
        self.assertEqual(merge.coverage_path(case, row), "explicit-locale-required")
        with self.assertRaisesRegex(ValueError, "unresolved bundled"):
            merge.coverage_path(case, dict(row, bundled="unsupported-runtime"))

    def test_standard_source_must_resolve_a_shared_helper_limit(self):
        self.assertEqual(self.verify()["coverage_paths"], {"standard-source": 1})
        self.row["standard_source"].update(bundled="runtime-TypeError", after="mismatch")
        self.row["source_only"].update(bundled="runtime-TypeError", after="mismatch")
        with self.assertRaisesRegex(ValueError, "unresolved bundled"):
            self.verify()

    def test_missing_or_duplicate_mode(self):
        for count in (0, 2):
            with self.assertRaises(ValueError):
                self.verify(count)

    def test_resume_must_match_profile_offset_and_result(self):
        first = self.row["standard_source"]
        first.update(bundled="limit-fuel", bundled_offset=27, after="limit")
        with self.assertRaises(ValueError):
            merge.resumed_match(self.case, self.row)
        resume = dict(profile="standard-source-resume", first_pc=27, status="normal",
                      pauses=1, used=1000001, depth=1, peak=3200, collections=0, offset=9)
        self.row["bundled_resume"] = resume
        self.assertEqual(merge.resumed_match(self.case, self.row), "standard-source-resume")
        for change in (dict(first_pc=28), dict(profile="fuel-only"), dict(status="limit-fuel"),
                       dict(used=999999), dict(pauses=0)):
            with self.assertRaises(ValueError):
                merge.resumed_match(self.case, dict(self.row, bundled_resume=dict(resume, **change)))
        first.update(bundled="normal")
        with self.assertRaises(ValueError):
            merge.resumed_match(self.case, self.row)

    def test_reject_modified_host(self):
        self.core.write_bytes(b"different")
        with self.assertRaises(ValueError):
            self.verify()

    def test_reject_wrong_profile(self):
        self.row.pop("standard_source")
        with self.assertRaises(ValueError):
            self.verify()

    def test_reject_replay_loss(self):
        self.row["standard_source"].update(core="normal", before="execution-match",
                                           bundled="limit-fuel", after="limit")
        self.summary["standard_source"] = {"execution-match -> limit": 1}
        with self.assertRaises(ValueError):
            self.verify()

    def test_reported_outcome_must_match_transport(self):
        self.row["bundled"] = "normal"
        with self.assertRaises(ValueError):
            self.verify()

    def test_new_failure_after_unsupported_is_a_regression(self):
        with self.assertRaisesRegex(ValueError, "provider regression"):
            merge.transition(self.case, dict(core="unsupported-runtime", bundled="limit-fuel",
                                             before="unsupported", after="limit"))

    def test_reject_incorrect_outcome_totals(self):
        self.summary["outcomes"] = {"execution-match": 1}
        with self.assertRaises(ValueError):
            self.verify()

    def test_missing_partition(self):
        self.summary["partition"] = [0, 2]
        with self.assertRaises(ValueError):
            self.verify()

    def test_only_helper_limits_replay_exact_packets(self):
        entries = [(self.case, "strict", b"one"), (self.case, "sloppy", b"two")]
        with patch.object(probe.run, "probe", return_value=[("limit-helper", 2), ("limit-fuel", 1)]), \
                patch.object(probe, "source_results", return_value=[dict(status="normal", offset=5)]) as replay, \
                patch.object(probe.limits, "measure", return_value=dict(pauses=1, first_pc=1)) as resume:
            rows = list(probe.paired(entries, "core", "full", 10, "providers"))
        resume.assert_called_once_with("full", b"two", "fuel-only", 10)
        self.assertEqual([call.args[3] for call in replay.call_args_list],
                         ["source-only"] * 2 + ["standard-source"] * 2)
        for call in replay.call_args_list:
            self.assertEqual(call.args[1], entries[:1])
        self.assertIn("standard_source", rows[0])
        self.assertNotIn("standard_source", rows[1])
