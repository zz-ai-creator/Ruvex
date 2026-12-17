import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import build_audit
import build_probe
import workspace as ws


class Audit(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.data = ws.metadata()
        cls.graph = ws.validate(cls.data)
        cls.groups = {(edit, scope): {0: 1.5}
                      for edit, scopes in build_probe.matrix(cls.graph, True, None).items()
                      for scope in scopes}

    def test_same_toolchain_but_different_shipping_source(self):
        with patch("build_report.series", return_value=(
                {"action": "build", "source_sha256": "wrong"}, self.groups)):
            with self.assertRaisesRegex(ValueError, "source differs"):
                build_audit.audit([])

    def test_no_partial_or_package_sweep(self):
        for info in [{"action": "check"}, {"action": "build", "package": "vm"}, {"action": "build"}]:
            with patch("build_report.series", return_value=(info, {})):
                with self.assertRaises(ValueError):
                    build_audit.audit([])

    def test_actual_packages_and_compiler_counts_both_matched(self):
        with TemporaryDirectory() as root:
            directory = Path(root)
            row = {"scope": "whole", "edit": "flow", "round": 0,
                   "dirty": ["cli", "compiler", "engine", "flow"], "rustc": 4}
            def inspect(record):
                (directory / "builds.jsonl").write_text(json.dumps(record), encoding="utf8")
                return build_audit.verify([directory], self.data, self.graph, self.groups, "sample")

            result = inspect(row)
            self.assertEqual(result["checked"]["whole"], 1)
            self.assertEqual(result["packages"]["flow"]["rebuilt"], row["dirty"])
            for override in [{"rustc": 5}, {"dirty": ["cli", "compiler", "engine", "vm"]}]:
                with self.assertRaisesRegex(ValueError, "unexpected rebuild"):
                    inspect(row | override)
            self.assertEqual(inspect(row | {"scope": "default", "dirty": [], "rustc": 0})
                             ["checked"]["default"], 1)
