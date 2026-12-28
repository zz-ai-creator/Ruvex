"""Exercise public shard validation without timing any subprocess."""
import json
from pathlib import Path
import tempfile
import unittest

import op_ci as ci


class ShardTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.run_id = "123"
        self.build = "a" * 64
        self.parts = []
        for i, group in enumerate(ci.groups()):
            data = ci.header(self.run_id, self.build, i, 16)
            data["values"] = {name: {role: [1 if role == "ruvex" else 2]*16
                                     for role in ci.ROLES} for name in group}
            part = self.root / f"part-{i}.json"
            part.write_text(json.dumps(data))
            self.parts.append(part)

    def merge(self):
        return ci.merge(self.root, self.run_id, self.build, 16)

    def test_repair_one_missing_part(self):
        part = self.parts[4]
        saved = part.read_bytes()
        part.unlink()
        with self.assertRaisesRegex(ValueError, "incomplete"):
            self.merge()
        part.write_bytes(saved)
        self.assertEqual(self.merge()["scores"]["quickjs-ng"]["stable_wins"], 33)

    def test_mixed_cohorts_and_unexpected_fields(self):
        part = self.parts[0]
        original = json.loads(part.read_bytes())
        for key, value in [("run", "124"), ("shard", 1), ("shard", False),
                           ("trials", 8), ("binaries", "b"*64), ("path", "private")]:
            part.write_text(json.dumps(original | {key: value}))
            with self.assertRaises(ValueError):
                self.merge()
        part.write_bytes(self.parts[1].read_bytes())
        with self.assertRaises(ValueError):
            self.merge()

    def test_invalid_metrics_and_duplicate_keys(self):
        part = self.parts[2]
        data = json.loads(part.read_bytes())
        row = next(iter(data["values"].values()))
        for invalid in ([0]*16, [True]*16, [1]*15, [float("nan")]*16, ["unknown"]*16):
            row["v8"] = invalid
            part.write_text(json.dumps(data))
            with self.assertRaisesRegex(ValueError, "timing"):
                self.merge()
        part.write_text('{"run":"123","run":"123"}')
        with self.assertRaisesRegex(ValueError, "duplicate"):
            self.merge()

    def test_case_reassignment_and_extra_files(self):
        part = self.parts[1]
        data = json.loads(part.read_bytes())
        data["values"]["other"] = data["values"].pop(next(iter(data["values"])))
        part.write_text(json.dumps(data))
        with self.assertRaisesRegex(ValueError, "membership"):
            self.merge()
        (self.root / "extra").touch()
        with self.assertRaisesRegex(ValueError, "unexpected"):
            self.merge()
