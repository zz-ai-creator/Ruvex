"""Protocol tests plus optional real-engine checks with locally built adapters."""
from pathlib import Path
import sys
import tempfile
import time
import unittest
from unittest.mock import patch

from op_resident import Resident, run


def isolation_check(paths):
    for path in paths:
        runner = Resident(path, time.monotonic() + 45, 3)
        try:
            runner.request("globalThis.__benchSentinel = 42", 42)
            runner.request("typeof globalThis.__benchSentinel === 'undefined' ? 1 : 0", 1)
            runner.request("'a\\nb'.length", 3)
            runner.request("6*7", 42)
            if runner.starts != 2:
                raise ValueError("worker restart count")
        finally:
            runner.close()


class ResidentTests(unittest.TestCase):
    def test_no_invalid_invocations(self):
        runner = Resident(Path("missing"), time.monotonic()-1)
        for text, number in (("", 42), ("x" * 1048577, 1), ("42", float("nan"))):
            with self.assertRaises(ValueError):
                runner.request(text, number)
        with self.assertRaises(TimeoutError):
            runner.request("42", 42)
        self.assertIsNone(runner.child)

    def test_diagnostic_output_cannot_be_imported_as_full(self):
        with tempfile.TemporaryDirectory() as tmp:
            paths = [Path(tmp) / str(i) for i in range(4)]
            output = Path(tmp) / "resident"
            records = [{"build": str(i)} for i in range(4)]
            with patch("op_identity.build_records", return_value=records), \
                    patch("op_identity.environment", return_value="sample"), \
                    patch.object(Resident, "request", return_value=(1, [2] * 7, 3)):
                result = run(output, paths, ["number-add"], trials=2)
            self.assertEqual(result["session"]["protocol"], "op-resident-1")
            self.assertFalse((output / "runs.jsonl").exists())
            self.assertEqual(len((output / "diagnostics.jsonl").read_bytes().splitlines()), 8)

    def test_selection_limits(self):
        paths = list(map(Path, "abcd"))
        for names in ([], ["unknown"], ["number-add"]*2):
            with self.assertRaises(ValueError):
                run(Path("unused"), paths, names)


if __name__ == "__main__":
    if len(sys.argv) == 5:
        isolation_check(list(map(Path, sys.argv[1:])))
    else:
        unittest.main()
