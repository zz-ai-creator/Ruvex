"""Offline checks for public examples and project references."""

import unittest

import documentation as docs


class DocumentationTests(unittest.TestCase):
    def test_repository_links_and_commands(self):
        self.assertEqual(docs.check(), [])
        self.assertTrue(any(p == docs.ROOT / "README.md" for p, _, _ in docs.examples()))

    def test_missing_page_anchor_and_command(self):
        page = docs.ROOT / "README.md"
        text = "[a](docs/absent.md) [b](#missing-anchor) [external](https://example.org) `cargo absent`"
        self.assertEqual(len(list(docs.issues(page, text, set()))), 3)

    def test_command_inputs_include_local_guides_and_manifests(self):
        page = docs.ROOT / "tools/README.md"
        valid = "python -B workspace.py\ncargo build --manifest-path tools/dispatch/Cargo.toml"
        self.assertEqual(list(docs.issues(page, valid, set())), [])
        stale = "python -B tools/gone.py\ncargo test --manifest-path=missing/Cargo.toml"
        self.assertEqual(len(list(docs.issues(page, stale, set()))), 2)

    def test_package_references_use_manifests_and_integration_targets(self):
        packages = dict(docs.package_paths())
        page = docs.ROOT / "README.md"
        valid = "use ruvex_engine::Task;\ncargo test -p ruvex-engine --test symbols"
        self.assertEqual(list(docs.package_issues(page, valid, packages)), [])
        stale = "use ruvex_missing::Task;\ncargo test -p ruvex-engine --test absent"
        self.assertEqual(len(list(docs.package_issues(page, stale, packages))), 2)

    def test_only_declared_c_calls_are_accepted(self):
        page = docs.ROOT / "extensions/c-api/README.md"
        errors = list(docs.package_issues(page, "ruvex_task_create ruvex_task_typo", {}))
        self.assertEqual(errors, ["README.md: unknown package ruvex_task_typo"])

    def test_headings_preserve_unicode_and_number_duplicates(self):
        self.assertEqual(docs.headings("# Example!\n## Example\n## A B\n## \u00e9"),
                         {"example", "example-1", "a-b", "\u00e9"})
