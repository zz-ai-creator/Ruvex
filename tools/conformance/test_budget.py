import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import budget


class Budget(unittest.TestCase):
    def test_only_accept_identical_outcome_with_zero_pauses(self):
        self.assertEqual(budget.unpack(b"normal 12 0 0 0 1000000", "normal"), (12, 1_000_000))
        for reply in (b"normal 12 0 0 0 0", b"normal 12 0 0 0 1000001", b"normal 12 0 1 0 1000000",
                      b"normal 12 0 0 1 1", b"normal 12 3 0 0 1", b"normal 12", b"runtime-TypeError 12 0 0 0 1"):
            with self.assertRaises(ValueError):
                budget.unpack(reply, "normal")

    def test_historical_population_is_not_selected_by_new_successes(self):
        key = ("a.js", "strict")
        rows = dict(path=key[0], mode=key[1], outcome="execution-match", used=1_000_003, status="normal")
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            first = root / "before"
            first.mkdir()
            (first / "summary.json").write_text('{"driver":"a","ledger":"b"}')
            for records, ok in [([rows], True), ([], False), ([rows, rows], False),
                                ([dict(rows, mode="sloppy")], False), ([dict(rows, status="runtime-TypeError")], False)]:
                ledger = root / "resume.jsonl"
                ledger.write_text("".join(json.dumps(r) + "\n" for r in records))
                (root / "summary.json").write_text(json.dumps(dict(
                    driver="a", candidate="b", ledger=budget.run.digest(ledger))))
                results = [({key: "limit"}, {key: "limit-fuel"}),
                           ({key: "execution-match"}, {key: "normal"})]
                with patch("budget.compare.load", side_effect=results):
                    if ok:
                        self.assertEqual(budget.historical(first, root, root), {key: rows})
                    else:
                        with self.assertRaises(ValueError):
                            budget.historical(first, root, root)
