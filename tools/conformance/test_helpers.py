import unittest

from helpers import diagnostic


class HelperTests(unittest.TestCase):
    def test_offsets_count_input_bytes(self):
        data = b"/*\xc3\xa9*/\r\nswitch(1){}"
        self.assertEqual(diagnostic(data, b"Syntax(Error { at: 8, kind: Expected })"),
                         dict(result="Expected", offset=8, line=2, token="switch"))
        self.assertEqual(diagnostic(data, b"Unsupported(Span { start: 8, end: 14 })"),
                         dict(result="Unsupported", offset=8, line=2, token="switch"))
        self.assertEqual(diagnostic(data, b"input exceeds byte limit"),
                         dict(result="cli-size-limit"))

    def test_unexpected_errors_are_not_ordinary_gaps(self):
        for data in (b"anything", b"Syntax(Error { at: 1, kind: Trailing })",
                     b"Unsupported(Span { start: 1, end: 0 })", b"Invalid"):
            with self.assertRaises(ValueError):
                diagnostic(b"", data)
