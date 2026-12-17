import unittest
import inventory


class InventoryTests(unittest.TestCase):
    def test_annotated_feature_names(self):
        tags = inventory.sections(b"## Standard language features\nsort  # spec reference\n"
                                  b"## Test-Harness Features\nitem\n")
        self.assertEqual(tags, {"sort": "standard", "item": "host"})
        self.assertEqual(inventory.classify("test/language/a.js", ["sort"], tags), "edition-review")

    def test_modes(self):
        self.assertEqual(inventory.modes(set()), ["sloppy","strict"])
        self.assertEqual(inventory.modes({"onlyStrict","async"}), ["strict"])
        self.assertEqual(inventory.modes({"noStrict"}), ["sloppy"])
        with self.assertRaises(ValueError):
            inventory.modes({"noStrict","onlyStrict"})

    def test_raw_can_be_a_module(self):
        row = inventory.describe("test/language/example.js", b"/*---\nflags: [module, raw]\n---*/", {})
        self.assertEqual(row["modes"], ["module"])
        self.assertEqual(row["harness"], [])

    def test_phase_harness_and_unmapped_feature(self):
        row = inventory.describe("test/built-ins/sample.js",
                                 b"/*---\nnegative: {phase: resolution, type: SyntaxError}\n"
                                 b"features: [unknown]\nflags: [async, module]\n"
                                 b"includes: [compareArray.js]\n---*/", {})
        self.assertEqual(row["phase"], "resolution")
        self.assertEqual(row["error"], "SyntaxError")
        self.assertEqual(row["scope"], "unmapped")
        self.assertEqual(row["harness"], ["assert.js","sta.js","doneprintHandle.js","compareArray.js"])

    def test_features_not_assumed_to_be_in_edition(self):
        self.assertEqual(inventory.classify("test/language/x.js", ["foo"], {"foo":"standard"}), "edition-review")
        self.assertEqual(inventory.classify("test/language/x.js", ["foo"], {"foo":"proposal"}), "proposal")
        self.assertEqual(inventory.describe("x.js",b"// missing",{})["scope"],"unmapped")
