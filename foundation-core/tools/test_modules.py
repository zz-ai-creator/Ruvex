"""Check graph validation without a build or network access."""
import json
import unittest
from types import SimpleNamespace
from unittest.mock import patch

import modules


class ModuleTests(unittest.TestCase):
    def test_prerequisites_first(self):
        self.assertEqual(list(modules.order({"upper": {"lower"}, "lower": set()})),
                         ["lower", "upper"])
        with self.assertRaisesRegex(ValueError, "Cyclic"):
            list(modules.order({"a": {"b"}, "b": {"a"}}))

    def check_edge(self, source, dest):
        packages = []
        for name, folder in (source, dest):
            packages.append({"name": name, "id": name, "targets": [], "dependencies": [],
                             "manifest_path": str(modules.ROOT / folder / "Cargo.toml")})
        packages[0]["dependencies"].append(
            {"kind": "dev", "name": dest[0], "path": str(modules.ROOT / dest[1])})
        data = {"packages": packages, "workspace_members": [source[0], dest[0]]}
        with patch.object(modules, "cargo", return_value=SimpleNamespace(stdout=json.dumps(data))):
            return modules.graph()

    def test_no_upward_test_dependency(self):
        with self.assertRaisesRegex(ValueError, "Invalid edge"):
            self.check_edge(("base", "runtime/base"), ("owner", "types/owner"))

    def test_facade_is_only_for_aggregate_consumers(self):
        facade = ("ruvex-kernel", "types/facade")
        with self.assertRaisesRegex(ValueError, "Invalid edge"):
            self.check_edge(("type", "types/leaf"), facade)
        edges = self.check_edge(("foundation-probe", "benchmarks/driver"), facade)
        self.assertEqual(edges["foundation-probe"], {"ruvex-kernel"})


if __name__ == "__main__":
    unittest.main()
