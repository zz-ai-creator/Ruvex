import hashlib
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import bounded_intl as bounded


class EmbeddedLimits(unittest.TestCase):
    def test_only_reviewed_helper_is_reframed(self):
        case = dict(path="case.js", flags=[], scope="intl", locale=[],
                    harness=["first.js", "testIntl.js", "last.js"])
        left = b"function a(){return b()}\n" + b" " * 33000
        right = b"function b(){return 42}\n" + b" " * 33000
        helper = left + right

        def packet(data):
            return bounded.run.packet(case, "strict", helper, [b"first", *data, b"last"])

        original = packet([helper])
        with patch.object(bounded, "HELPER_SHA256", hashlib.sha256(helper).hexdigest()), \
                patch.object(bounded, "BOUNDARY", len(left)):
            split, sizes = bounded.segment(case, original, 1)
            self.assertEqual(sizes, [len(left), len(right)])
            self.assertEqual(split, packet([left, right]))
            for bad in (packet([helper[:-1] + b"x"]), bytes([bounded.run.MODULE]) + original[1:],
                        original[:len(helper) + 100]):
                with self.assertRaises(ValueError):
                    bounded.segment(case, bad, 1)
            case["harness"][1] = "other.js"
            with self.assertRaises(ValueError):
                bounded.segment(case, original, 1)

    def test_segmented_helper_must_execute_guest(self):
        entry = (dict(path="test.js", phase="positive"), "strict", b"original")
        record = dict(primary=dict(status="limit-helper", offset=1))
        with patch.object(bounded, "segment", return_value=(b"split", [41000, 31000])), \
                patch.object(bounded.run, "probe") as probe:
            for status in ("limit-helper", "runtime-Test262Error", "timeout"):
                probe.return_value = [(status, 1)]
                with self.assertRaisesRegex(ValueError, "execution failed"):
                    bounded.recover("host", entry, record, 100)
            probe.return_value = [("normal", 12)]
            row = bounded.recover("host", entry, record, 100)
            self.assertEqual(row["outcome"], "execution-match")
            self.assertEqual(probe.call_args.args[1][0][2], b"split")
            self.assertNotIn("resume", row)

    def test_pause_uses_embedded_profile_and_same_budget(self):
        entry = (dict(path="test.js", phase="positive"), "strict", b"guest")
        record = dict(primary=dict(status="limit-fuel", offset=19),
                      resume=dict(offset=23, pauses=1, used=1000050))
        with patch.object(bounded.subprocess, "run") as command:
            command.return_value = SimpleNamespace(stderr=b"", stdout=b"normal 23 19 1 0 1000050")
            row = bounded.recover("host", entry, record, float("inf"))
            self.assertEqual(command.call_args.args[0], ["host", "--resume"])
            self.assertEqual(command.call_args.kwargs["input"], b"guest")
            self.assertEqual(row["resume"]["used"], 1000050)
            for reply in (b"normal 23 17 1 0 1000050", b"normal 23 19 1 0 1000051",
                          b"normal 23 19 2 0 2000001", b"normal 23 19 8 0 8000001",
                          b"limit-fuel 23 19 1 0 1000050"):
                command.return_value.stdout = reply
                with self.assertRaises(ValueError):
                    bounded.recover("host", entry, record, float("inf"))
