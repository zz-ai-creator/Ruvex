import re
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from copy import deepcopy
from functools import cache
import documentation
import workspace as ws
import build_probe


@cache
def member_names(manifest):
    return frozenset(p["name"] for p in ws.member_packages(manifest))


def documented_packages(page):
    # Match Cargo's manifest search when running a guide's commands in its directory.
    manifest = next(d / "Cargo.toml" for d in page.parents if (d / "Cargo.toml").is_file())
    return member_names(manifest)


class Graph(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.data = ws.metadata()
        cls.graph = ws.validate(cls.data)

    def test_output_boundaries(self):
        ws.check_output(ws.ROOT / "target/work/run")
        for relative in ("crates", "target/work/../../tools", "target/workspace", "target/release"):
            with self.subTest(relative=relative), self.assertRaises(ValueError):
                ws.check_output(ws.ROOT / relative)

    def test_documented_build_boundaries(self):
        guide = (ws.ROOT / "docs/build.md").read_text(encoding="utf8")
        section = guide.split("## Maximum direct dependencies\n", 1)[1].lstrip().split("\n\n", 1)[0]
        rows = re.findall(r"^\| ([a-z]+) \| ([a-z, ]+) \|$", section, re.MULTILINE)
        self.assertCountEqual([name for name, _ in rows], list(ws.ALLOWED))
        for name, deps in rows:
            self.assertEqual(set() if deps == "none" else set(deps.split(", ")), ws.ALLOWED[name], name)

    def test_documented_workspace_packages(self):
        for page in documentation.pages():
            for command in re.findall(r"\bcargo [^\n`]+", page.read_text(encoding="utf8")):
                if "--manifest-path" in command:
                    continue
                for name in re.findall(r"(?:-p |--package[= ])([\w-]+)", command):
                    self.assertIn(name, documented_packages(page), f"{page.relative_to(ws.ROOT)}: {command}")

    def test_documented_package_scope(self):
        root = documented_packages(ws.ROOT / "docs/build.md")
        foundation = documented_packages(ws.ROOT / "foundation/README.md")
        self.assertIn("ruvex-cli", root)
        self.assertNotIn("ruvex-cli", foundation)
        self.assertIn("ruvex-kernel", foundation)
        self.assertNotIn("ruvex-kernel", root)
        self.assertNotIn("ryu-js", foundation)

    def test_documented_alias_targets(self):
        config = (ws.ROOT / ".cargo/config.toml").read_text(encoding="utf8")
        guide = (ws.ROOT / "docs/build.md").read_text(encoding="utf8")
        commands = set(re.findall(r"\bcargo ([\w-]+)", guide))
        targets = {p["name"]: {(kind, t["name"]) for t in p["targets"] for kind in t["kind"]}
                   for p in self.data["packages"]}
        for alias, command in re.findall(r'^([\w-]+)\s*=\s*"([^"]+)"', config, re.MULTILINE):
            with self.subTest(alias=alias):
                self.assertIn(alias, commands)
                args = command.split()
                if "-p" not in args:
                    self.assertIn("--workspace", args)
                    continue
                package = args[args.index("-p") + 1]
                self.assertIn(package, targets)
                if "--test" in args:
                    self.assertIn(("test", args[args.index("--test") + 1]), targets[package])
                if "--lib" in args:
                    self.assertIn("lib", {kind for kind, _ in targets[package]})

    def test_daily_sets(self):
        self.assertEqual(ws.closure(self.graph, ws.DEFAULT), {"vm", "value", "bytecode", "heap", "calendar", "object", "integer", "buffer"})
        self.assertEqual(ws.closure(self.graph, {"syntax"}), {"syntax", "source", "identifier"})
        self.assertEqual(ws.closure(self.graph, {"compiler"}),
                         {"ir", "flow", "syntax", "source", "identifier", "compiler", "bytecode", "integer"})
        self.assertEqual(ws.closure(self.graph, {"flow"}), {"bytecode", "flow"})
        self.assertEqual(ws.closure(self.graph, {"flow"}, reverse=True),
                         {"cli", "engine", "compiler", "flow"})

    def test_rebuilds(self):
        self.assertEqual(ws.closure(self.graph, {"intrinsics"}, reverse=True),
                         {"cli", "engine", "intrinsics"})
        self.assertEqual(ws.closure(self.graph, {"vm"}, reverse=True), {"cli", "engine", "vm"})
        self.assertEqual(ws.closure(self.graph, {"bytecode"}, reverse=True),
                         {"cli", "engine", "bytecode", "vm", "compiler", "image", "flow"})

        self.assertEqual(ws.closure(self.graph, {"integer"}), {"integer"})
        self.assertEqual(ws.closure(self.graph, {"integer"}, reverse=True),
                         {"integer", "compiler", "vm", "engine", "cli"})
        self.assertEqual(ws.closure(self.graph, {"buffer"}), {"buffer"})
        self.assertEqual(ws.closure(self.graph, {"buffer"}, reverse=True),
                         {"buffer", "heap", "intrinsics", "vm", "engine", "cli"})
        self.assertEqual(ws.closure(self.graph, {"object"}), {"object"})
        self.assertEqual(ws.closure(self.graph, {"heap"}), {"heap", "calendar", "object", "value", "buffer"})
        self.assertEqual(ws.closure(self.graph, {"image"}), {"image", "bytecode"})
        self.assertEqual(ws.closure(self.graph, {"image"}, reverse=True), {"image", "cli"})

    def test_build_probe_edits_current_sources(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            build_probe.stage(root)
            for key in build_probe.EDITS:
                with self.subTest(key=key):
                    path = root / build_probe.edit_path(key)
                    before = path.read_bytes()
                    build_probe.edit(root, key)
                    self.assertNotEqual(before, path.read_bytes())

    def test_build_matrix(self):
        sweep = build_probe.matrix(self.graph, True, None)
        self.assertEqual(set(sweep), set(self.graph) | {"fresh", "unchanged"})
        self.assertEqual(sweep["object"], ["default", "whole", "front"])
        for key in self.graph:
            focused = build_probe.matrix(self.graph, False, key)
            self.assertEqual(focused, {k: [key, "whole"] for k in ("fresh", "unchanged", key)})
            self.assertEqual(build_probe.SCOPES[key], ["-p", "ruvex-" + key])
        for key in ["object", "unreviewed"]:
            with self.assertRaises(ValueError):
                build_probe.matrix(self.graph, key == "object", key)

    def test_files(self):
        self.assertEqual(ws.owners(["crates/vm/src/lib.rs", "docs/build.md"]), {"vm"})
        self.assertEqual(ws.owners(["tools/measurement/Cargo.toml"]), set())
        self.assertEqual(ws.owners(["release/ruvex/Cargo.toml"]), set())
        self.assertEqual(ws.owners([".cargo/config.toml"]), set(ws.DIRS))
        self.assertEqual(ws.owners(["Cargo.lock"]), set(ws.DIRS))
        self.assertEqual(ws.owners(["crates/new_member/Cargo.toml"]), set(ws.DIRS))

    def test_single_binary_and_helper_selection(self):
        test = "crates/vm/tests/text_lifetime.rs"
        for action in ("check", "test", "build"):
            base = ["cargo", action, *ws.FLAGS, "-p", "ruvex-vm"]
            self.assertEqual(list(ws.commands(self.data, self.graph, [test], action, True)),
                             [base + ["--test", "text_lifetime"]])
            self.assertEqual(list(ws.commands(self.data, self.graph, [test, "crates/vm/tests/support/mod.rs"], action)),
                             [base + ([] if action == "test" else ["--tests"])])

    def test_example_source_runs_its_own_tests(self):
        example = "tools/dispatch/examples/activation.rs"
        helper = "tools/dispatch/examples/support/mod.rs"
        source = "tools/dispatch/src/main.rs"
        for action in ("check", "build", "test"):
            base = ["cargo", action, *ws.FLAGS, "--manifest-path", "tools/dispatch/Cargo.toml"]
            for edited, flags in [([example], ["--example", "activation"]),
                                  (["tools/dispatch/examples/startup.rs"], ["--example", "startup"]),
                                  ([example, helper], ["--examples"]),
                                  ([source, example], ["--all-targets"])]:
                self.assertEqual(list(ws.auxiliary_commands(edited, action, True)), [base + flags])
                self.assertEqual(ws.impact(self.data, self.graph, edited)[action + "_commands"],
                                 [base + flags])

    def test_optional_target_does_not_change_default_package_checks(self):
        case = "crates/engine/tests/host_memory.rs"
        vm = "crates/vm/src/memory.rs"
        for action in ("check", "test", "build"):
            base = ["cargo", action, *ws.FLAGS]
            engine = base + ["-p", "ruvex-engine"]
            opted = engine + ["--features", "host-memory", "--test", "host_memory"]
            self.assertEqual(list(ws.commands(self.data, self.graph, [case], action)), [opted])
            both = [case, "crates/engine/src/library.rs"]
            self.assertEqual(list(ws.commands(self.data, self.graph, both, action)), [engine, opted])
            self.assertEqual(list(ws.commands(self.data, self.graph, [vm], action)),
                             [base + ["-p", "ruvex-vm", "--features", "ruvex-vm/host-memory"]])
            with_helper = [case, "crates/engine/tests/support/mod.rs"]
            self.assertIn(opted, list(ws.commands(self.data, self.graph, with_helper, action)))

    def test_unit_targets_keep_explicit_suites_and_affected_binaries(self):
        source = "crates/engine/src/library.rs"
        case = "crates/engine/tests/bigints.rs"
        helper = "crates/engine/tests/support/mod.rs"
        base = ["cargo", "test", *ws.FLAGS]
        engine = base + ["-p", "ruvex-engine"]
        cli = base + ["-p", "ruvex-cli"]

        def selected(paths, affected=False):
            plan = list(ws.commands(self.data, self.graph, paths, "test", affected, unit=True))
            self.assertEqual(plan, ws.impact(self.data, self.graph, paths, affected=affected,
                                            unit=True)["test_commands"])
            return plan

        tables = "crates/intrinsics/src/realm/tables.rs"
        self.assertEqual(selected([tables]), [base + ["-p", "ruvex-intrinsics", "--lib"]])
        self.assertEqual(selected([tables, "crates/engine/tests/intrinsics.rs"], True), [
            cli + ["-p", "ruvex-engine", "-p", "ruvex-intrinsics", "--lib", "--bins"],
            engine + ["--test", "intrinsics"],
        ])
        self.assertEqual(selected([source]), [engine + ["--lib"]])
        self.assertEqual(selected(["apps/cli/src/main.rs"]), [cli + ["--bins"]])
        self.assertEqual(selected([source], True), [cli + ["-p", "ruvex-engine", "--lib", "--bins"]])
        self.assertEqual(selected([case]), [engine + ["--test", "bigints"]])
        self.assertEqual(selected([source, case]), [engine + ["--lib"], engine + ["--test", "bigints"]])
        self.assertEqual(selected([source, case, helper]), [engine])
        self.assertEqual(selected([source, helper], True), [cli + ["--bins"], engine])
        self.assertEqual(selected(["docs/build.md"]), [])

    def test_one_cargo_pass_for_consumers(self):
        files = ["crates/vm/src/text.rs", "crates/vm/tests/text_lifetime.rs"]
        self.assertEqual(list(ws.commands(self.data, self.graph, files, "test", True)),
                         [["cargo", "test", *ws.FLAGS, "-p", "ruvex-cli", "-p", "ruvex-engine", "-p", "ruvex-vm"]])
        self.assertEqual(list(ws.commands(self.data, self.graph, files, "test")),
                         [["cargo", "test", *ws.FLAGS, "-p", "ruvex-vm"]])
        self.assertEqual(list(ws.commands(self.data, self.graph, ["docs/build.md"], "build")), [])

    def test_separate_workspaces_only_when_requested(self):
        for action in ("check", "build", "test"):
            base = ["cargo", action, *ws.FLAGS, "--manifest-path"]
            def select(paths, affected=False):
                return list(ws.auxiliary_commands(paths, action, affected))

            self.assertEqual(select(["crates/vm/src/calls.rs", "tools/bindings.py", "docs/build.md"], True), [])
            self.assertEqual(select(["tools/measurement/src/main.rs", "tools/measurement/Cargo.toml",
                                     "tools/conformance/host/src/main.rs"]),
                             [base + ["tools/conformance/host/Cargo.toml"],
                              base + ["tools/measurement/Cargo.toml"]])
            self.assertEqual(select(["tools/dispatch/src/main.rs"]),
                             [base + ["tools/dispatch/Cargo.toml"]])
            self.assertEqual(select(["release/ruvex/src/lib.rs"], True),
                             [base + ["release/ruvex/Cargo.toml"]])

    def test_standalone_parser_does_not_pull_in_engine_consumers(self):
        edits = ["release/ruvex/src/lib.rs", "release/ruvex/Cargo.lock"]
        info = ws.impact(self.data, self.graph, edits, affected=True)
        self.assertEqual(info["source_packages"], [])
        self.assertEqual(info["workspace_rebuild"], [])
        self.assertEqual(info["other_workspaces"], ["release/ruvex"])
        auto = ws.impact(self.data, self.graph, edits, affected=True, explicit=False)
        for action in ("check", "build", "test"):
            self.assertEqual(auto[action + "_commands"], [])
            self.assertEqual(info[action + "_commands"], [
                ["cargo", action, *ws.FLAGS, "--manifest-path", "release/ruvex/Cargo.toml"]])

    def test_project_guides_do_not_invalidate_shipping_builds(self):
        paths = ["README.md", "CONTRIBUTING.md", "README.zh-CN.md",
                 "CONTRIBUTING.zh-CN.md", "docs/build.zh-CN.md"]
        for explicit in (False, True):
            info = ws.impact(self.data, self.graph, paths, explicit=explicit, affected=True)
            self.assertEqual(info["fresh_packages"], [])
            for action in ("check", "build", "test"):
                self.assertEqual(info[action + "_commands"], [])
        self.assertEqual(ws.owners(paths + ["crates/vm/src/calls.rs"]), {"vm"})
        self.assertEqual(ws.owners(paths + ["Cargo.toml"]), set(self.graph))
        self.assertEqual(ws.owners(["crates/heap/src/fixture.md"]), {"heap"})

    def test_impact_keeps_source_consumers_separate_from_tests(self):
        info = ws.impact(self.data, self.graph, ["crates/compiler/src/control.rs"])
        self.assertEqual(info["workspace_rebuild"], ["cli", "compiler", "engine"])
        self.assertEqual(info["local_rebuild"], ["compiler"])
        self.assertEqual(set(info["fresh_packages"]), ws.closure(self.graph, {"compiler"}))
        self.assertIn("vm", info["unaffected_packages"])
        info = ws.impact(self.data, self.graph, ["crates/engine/tests/scripts.rs",
                                               "tools/conformance/host/src/main.rs"])
        self.assertEqual(info["workspace_rebuild"], [])
        self.assertEqual(info["test_packages"], ["engine"])
        self.assertEqual(info["test_commands"][0][-2:], ["--test", "scripts"])
        self.assertEqual(info["other_workspaces"], ["tools/conformance/host"])
        self.assertNotIn("image", info["fresh_packages"])
        self.assertEqual(ws.impact(self.data, self.graph, ["docs/build.md"])["fresh_packages"], [])
        self.assertEqual(ws.impact(self.data, self.graph, ["Cargo.lock"])["workspace_rebuild"],
                         sorted(self.graph))

    def test_explicit_and_automatic_build_plans(self):
        paths = ["crates/flow/src/lib.rs", "tools/dispatch/src/main.rs"]
        info = ws.impact(self.data, self.graph, paths, affected=True)
        self.assertEqual(info["local_rebuild"], ["flow"])
        self.assertEqual(info["fresh_packages"], ["bytecode", "flow"])
        self.assertEqual(info["workspace_rebuild"], ["cli", "compiler", "engine", "flow"])
        self.assertEqual(info["other_workspaces"], ["tools/dispatch"])
        for action in ("check", "build", "test"):
            expected = list(ws.commands(self.data, self.graph, paths, action, True))
            expected += list(ws.auxiliary_commands(paths, action, True))
            self.assertEqual(info[action + "_commands"], expected)
            self.assertEqual(expected[-1][-1], "tools/dispatch/Cargo.toml")
        auto = ws.impact(self.data, self.graph, paths, explicit=False)
        self.assertEqual(auto["check_commands"], auto["local_commands"])
        self.assertEqual(len(auto["test_commands"]), 1)
        self.assertEqual(auto["build_commands"][0][-1], "ruvex-flow")
        only_tool = ws.impact(self.data, self.graph, paths[1:])
        self.assertEqual(only_tool["workspace_rebuild"], [])
        self.assertEqual(len(only_tool["test_commands"]), 1)
        self.assertEqual(only_tool["test_commands"][0][-1], "tools/dispatch/Cargo.toml")

    def test_forbidden_edge(self):
        for kind in [None, "build", "dev"]:
            data = deepcopy(self.data)
            vm = next(p for p in data["packages"] if p["name"] == "ruvex-vm")
            vm["dependencies"].append({"name": "ruvex-compiler", "kind": kind, "rename": "hidden"})
            with self.assertRaisesRegex(ValueError, "forbidden dependency"):
                ws.validate(data)

    def test_core_must_remain_a_library(self):
        data = deepcopy(self.data)
        next(p for p in data["packages"] if p["name"] == "ruvex-image")["targets"].clear()
        with self.assertRaisesRegex(ValueError, "no_std"):
            ws.validate(data)

    def test_features_and_defaults(self):
        data = deepcopy(self.data)
        data["resolve"]["nodes"][0]["features"].append("diagnostics")
        with self.assertRaisesRegex(ValueError, "features"):
            ws.validate(data)
        data = deepcopy(self.data)
        data["workspace_default_members"].clear()
        with self.assertRaisesRegex(ValueError, "default packages"):
            ws.validate(data)


if __name__ == "__main__":
    unittest.main()
