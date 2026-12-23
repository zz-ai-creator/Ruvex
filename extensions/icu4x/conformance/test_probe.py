"""Check paired accounting independently of the engine binaries."""
import contextlib
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import probe


class Comparison(unittest.TestCase):
    def compare(self, transitions):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            left, right = root / "left", root / "right"
            left.write_bytes(b"left")
            right.write_bytes(b"right")
            path = "test/intl402/Temporal/PlainDate/example.js"
            case = dict(path=path, scope="intl", modes=["strict", "sloppy"])
            (root / "cases.jsonl").write_text(json.dumps(case), encoding="utf8")
            rows = [dict(path=path, mode=mode, before=a, after=b)
                    for mode, (a, b) in zip(case["modes"], transitions)]
            with patch.object(probe.run, "linked_sources", return_value=()), \
                    patch.object(probe, "paired", return_value=rows), \
                    contextlib.redirect_stdout(io.StringIO()), \
                    contextlib.redirect_stderr(self.report):
                probe.compare_hosts(root, left, right, "intl402")

    def setUp(self):
        self.report = io.StringIO()

    def test_gains_cannot_cancel_a_lost_match(self):
        with self.assertRaises(SystemExit):
            self.compare([("unsupported", "execution-match"), ("execution-match", "limit")])
        data = json.loads(self.report.getvalue())
        self.assertEqual(data["lost_matches"], 1)
        self.assertEqual(data["modes"], 2)
        self.assertEqual(data["outcomes"], {"execution-match": 1, "limit": 1})

    def test_list_scope_is_independent_of_duration_format(self):
        for service in ("ListFormat", "DurationFormat", "RelativeTimeFormat", "DisplayNames", "Segmenter"):
            case = {"path": f"test/intl402/{service}/prototype/format/example.js"}
            for scope, name in probe.FORMATTERS.items():
                self.assertEqual(probe.selected_case(case, scope), service == name)

    def test_duration_scope_excludes_temporal_and_other_services(self):
        for path, expected in [("DurationFormat/prototype/format/example.js", True),
                               ("Temporal/Duration/example.js", False),
                               ("DurationFormatOther/example.js", False)]:
            self.assertEqual(probe.selected_case({"path": "test/intl402/" + path},
                                                 "durations"), expected)

    def test_missing_mode_is_incomplete(self):
        with self.assertRaises(ValueError):
            self.compare([("unsupported", "execution-match")])

    def test_locale_support_requires_both_hosts(self):
        with patch.object(probe.run, "probe", side_effect=[
            [("normal", 0)], [("runtime-Number", 0)],
            [("normal", 0)], [("normal", 0)],
        ]) as run:
            tags = probe.common_locales({"de-AT", "en-u-ca-iso8601"}, "left", "right", 12)
            self.assertEqual(tags, {"en-u-ca-iso8601"})
            self.assertEqual(run.call_args_list[2].args[1], run.call_args_list[3].args[1])
            self.assertIn(b"resolvedOptions().calendar", run.call_args_list[2].args[1][0][2])

    def test_live_locale_profiles_use_the_requested_service_once(self):
        for service in ("ListFormat", "DurationFormat", "RelativeTimeFormat", "DisplayNames", "Segmenter"):
            with patch.object(probe.run, "probe", return_value=[("normal", 0)]) as run:
                supported = probe.common_locales({"en-US"}, "host", "host", 12, service)
                self.assertEqual(supported, {"en-US"})
                run.assert_called_once()
                packet = run.call_args.args[1][0][2]
                self.assertIn(f"Intl.{service}.supportedLocalesOf".encode(), packet)
                self.assertNotIn(b"Intl.DateTimeFormat.", packet)

    def test_locale_timeout_is_not_an_unavailable_locale(self):
        with patch.object(probe.run, "probe", return_value=[("timeout", 0)]):
            with self.assertRaises(ValueError):
                probe.common_locales({"en"}, "left", "right", 12)

    def test_locale_profile_keeps_unavailable_modes(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            left, right = root / "left", root / "right"
            left.write_bytes(b"left")
            right.write_bytes(b"right")
            case = dict(path="test/intl402/Temporal/PlainDate/a.js", modes=["strict"], locale=["en"])
            other = dict(case, path="test/intl402/Temporal/PlainDate/b.js", locale=[])
            (root / "cases.jsonl").write_text(json.dumps(case) + "\n" + json.dumps(other))
            rows = [(case, "strict", b"a"), (other, "strict", b"b")]
            with patch.object(probe, "common_locales", return_value=set()), \
                    patch.object(probe.run, "linked_sources", return_value=rows), \
                    patch.object(probe.run, "probe", return_value=[("unsupported-host", 0)]), \
                    contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(self.report):
                probe.compare_hosts(root, left, right, "intl402", locale_required=True)
            data = json.loads(self.report.getvalue())
            self.assertEqual(data["profile"], "locale-required")
            self.assertEqual(data["unavailable"], ["en"])
            self.assertEqual(data["outcomes"], {"unsupported": 1})

    def test_scopes_do_not_overlap(self):
        case = {"path": "test/built-ins/Temporal/PlainDate/example.js", "scope": "edition-review"}
        self.assertTrue(probe.selected_case(case, "built-ins"))
        self.assertFalse(probe.selected_case(case, "intl402"))
        self.assertFalse(probe.selected_case(case, "intl"))
