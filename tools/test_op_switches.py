"""Check that the documented diagnostic groups remain reachable."""
import re
import tomllib
import unittest
from unittest.mock import patch

import op_build


class Switches(unittest.TestCase):
    def test_general_report_requires_current_feature_graph(self):
        record = {"role": "ruvex", "version": "ruvex-engine-0.1.0+diagnostic-general"}
        self.assertFalse(op_build.current_general(record))
        self.assertFalse(op_build.current_general({"role": "ruvex", "version": None}))
        tag = op_build.inventory_tag()
        record["version"] = "ruvex-engine-0.1.0" + tag
        self.assertTrue(op_build.current_general(record))
        self.assertFalse(op_build.current_general(dict(record, role="boa")))
        load = tomllib.loads

        def mutated(text):
            result = load(text)
            if result["package"]["name"] == "ruvex-engine":
                groups = result["features"]
                groups["diagnostic-general"].reverse()
                if change_edge:
                    groups["disable-root-words"] = []
            return result

        with patch.object(op_build.tomllib, "loads", side_effect=mutated):
            change_edge = False
            self.assertEqual(tag, op_build.inventory_tag())
            change_edge = True
            self.assertFalse(op_build.current_general(record))

    def test_inventory_matches_aggregate(self):
        root = op_build.prepare.ROOT
        text = (root / "docs/specializations.md").read_text(encoding="utf8")
        documented = re.findall(r"^\| `(disable-[a-z-]+)`", text, re.M)
        self.assertEqual(len(documented), len(set(documented)))
        expected = set(op_build.switches()) - {"diagnostic-general"}
        self.assertEqual(expected, set(documented))
        def features(name):
            return tomllib.loads((root / "crates" / name / "Cargo.toml").read_text(encoding="utf8"))["features"]
        engine = features("engine")
        vm = features("vm")
        compiler = features("compiler")
        for manifest in (root / "crates").glob("*/Cargo.toml"):
            layer = tomllib.loads(manifest.read_text(encoding="utf8")).get("features", {})
            self.assertFalse({name for name in layer if name.startswith("disable-")} - expected, manifest)
            for source in (manifest.parent / "src").rglob("*.rs"):
                guards = set(re.findall(r'feature\s*=\s*"(disable-[^"]+)"', source.read_text(encoding="utf8")))
                self.assertFalse(guards - layer.keys(), source)
        groups = set(engine["diagnostic-general"])
        self.assertIn("unfused", groups)
        self.assertEqual(expected, (groups - {"unfused"}) | set(engine["unfused"]))
        self.assertEqual(engine["unfused"], vm["unfused"])
        for flag in expected:
            crate = "engine"
            if flag in features("intrinsics"):
                crate = "intrinsics"
                self.assertIn("ruvex-intrinsics/"+flag, engine[flag])
            if flag in features("value"):
                crate = "value"
                self.assertIn("ruvex-value/"+flag, engine[flag])
            if flag in features("object"):
                crate = "object"
                self.assertIn("ruvex-heap/"+flag, engine[flag])
                self.assertIn("ruvex-object/"+flag, features("heap")[flag])
                if flag == "disable-slot-hints":
                    self.assertIn(f'feature = "{flag}"', (root / "crates/heap/src/object.rs").read_text(encoding="utf8"))
            elif flag in features("heap") and flag not in vm:
                crate = "heap"
                self.assertIn("ruvex-heap/"+flag, engine[flag])
            if flag in vm and flag in features("heap"):
                self.assertIn("ruvex-heap/"+flag, vm[flag])
                self.assertTrue(any(f'feature = "{flag}"' in p.read_text(encoding="utf8")
                                    for p in (root / "crates/heap/src").rglob("*.rs")), flag)
            if flag in compiler:
                crate = "compiler"
                self.assertIn("ruvex-compiler/"+flag, engine[flag])
            if flag in vm:
                crate = "vm"
                self.assertIn("ruvex-vm/"+flag, engine[flag])
            self.assertTrue(any(f'feature = "{flag}"' in p.read_text(encoding="utf8")
                                for p in (root / "crates" / crate / "src").rglob("*.rs")), flag)

    def test_root_program_access_is_audited(self):
        source = (op_build.prepare.ROOT / "crates/vm/src/code.rs").read_text(encoding="utf8")
        # Admission, installation and address selection own the root reference.
        # Every other use must be reviewed against common unit resolution.
        expected = {
            "admission": (1, None), "install": (2, None),
            "functions": (1, None), "locate": (1, None),
            "at": (2, "disable-root-words"), "literal": (1, "disable-root-words"),
            "constant": (1, "disable-root-constants"),
            "direct_result": (2, "disable-root-functions"),
            "has_nonterminal_write": (2, "disable-root-functions"),
            "writes_cell": (2, "disable-root-functions"),
        }
        root = re.compile(r"\bself\s*\.\s*root\b")
        methods = re.findall(r"^    (?:pub(?:\(super\))? )?fn (\w+)\b(.*?)^    }", source, re.M | re.S)
        counts = {}
        for name, body in methods:
            uses = len(root.findall(body))
            if not uses:
                continue
            self.assertIn(name, expected)
            count, flag = expected[name]
            self.assertEqual(uses, count, name)
            if flag:
                self.assertIn(f'!cfg!(feature = "{flag}")', body, name)
            counts[name] = uses
        self.assertEqual(set(counts), set(expected))
        self.assertEqual(sum(counts.values()), len(root.findall(source)))

    def test_index_cursor_callers_are_audited(self):
        src = op_build.prepare.ROOT / "crates"
        calls = {}
        for path in src.rglob("*.rs"):
            count = len(re.findall(r"\.\s*load_index_cursor\s*\(", path.read_text(encoding="utf8")))
            if count:
                calls[path.relative_to(src).as_posix()] = count
        self.assertEqual(calls, {"vm/src/objects.rs": 1, "vm/src/runs.rs": 1})

    def test_no_unregistered_build_or_freeze(self):
        for role, revision, flag in (("boa", None, "diagnostic-general"),
                                     ("ruvex", "a"*40, "disable-json-batching"),
                                     ("ruvex", None, "unknown")):
            with self.assertRaises(ValueError):
                op_build.build(role, revision, disable=flag)

    def test_every_switch_has_independent_workloads(self):
        import op_shortcuts
        import op_baseline
        reserved = {src for k in op_baseline.SUITES if op_baseline.reserved(k)
                    for src, _ in op_baseline.workloads(k).values()}
        self.assertEqual(set(op_shortcuts.PROBES),
                         {k for k in op_build.switches() if k.startswith("disable-")})
        for flag in op_shortcuts.PROBES:
            samples = op_shortcuts.cases(flag)
            self.assertGreaterEqual(len(samples), 3)
            self.assertFalse(reserved.intersection(src for src, _ in samples.values()))
