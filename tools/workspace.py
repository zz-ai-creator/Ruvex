"""Validate the shipping graph, select local checks and run isolated crate tests."""
import argparse
import json
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parents[1]

def check_output(path):
    """Permit CI scratch directories or a dedicated, ignored local subtree."""
    resolved = path.resolve()
    if resolved.is_relative_to(ROOT) and not resolved.is_relative_to(ROOT / "target" / "work"):
        raise ValueError("use target/work or an external output directory")


ALLOWED = {
    "source": set(), "identifier": set(), "syntax": {"source", "identifier"}, "ir": {"source"}, "bytecode": set(),
    "integer": set(), "regexp": {"identifier"}, "flow": {"bytecode"},
    "compiler": {"integer", "source", "syntax", "ir", "flow", "bytecode"},
    "buffer": set(), "value": set(), "object": set(), "calendar": set(), "heap": {"calendar", "object", "value", "buffer"}, "vm": {"integer", "value", "heap", "bytecode"},
    "intrinsics": {"value", "heap"},
    "engine": {"calendar", "integer", "source", "value", "heap", "compiler", "bytecode", "vm", "intrinsics", "regexp"},
    "image": {"bytecode"}, "cli": {"engine", "image"},
}
DIRS = {key: ("apps/" if key == "cli" else "crates/") + key for key in ALLOWED}
DEFAULT = {"vm", "bytecode"}
FLAGS = ["--offline", "--locked"]


def metadata():
    return json.loads(subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", *FLAGS], cwd=ROOT))


def validate(data):
    """Fail closed on an unreviewed edge, including dev, build and target edges."""
    paths = {key: (ROOT / folder).resolve() for key, folder in DIRS.items()}
    by_id = {p["id"]: p for p in data["packages"]}
    names = {p["id"]: p["name"].removeprefix("ruvex-") for p in data["packages"]}
    if set(by_id) != set(data["workspace_members"]) or len(names) != len(paths) or set(names.values()) != set(paths):
        raise ValueError("unreviewed workspace member or dependency")
    if {names[i] for i in data["workspace_default_members"]} != DEFAULT:
        raise ValueError("unexpected default packages")
    edges = {}
    for ident, p in by_id.items():
        key = names[ident]
        if p["name"] != "ruvex-" + key or Path(p["manifest_path"]).resolve() != paths[key] / "Cargo.toml":
            raise ValueError(f"{key}: package path mismatch")
        if key != "cli":
            roots = [Path(t["src_path"]) for t in p["targets"] if "lib" in t["kind"]]
            if (roots != [paths[key] / "src" / "lib.rs"]
                    or "#![no_std]" not in roots[0].read_text(encoding="utf8").splitlines()):
                raise ValueError(f"{key}: expected a no_std library root")
        if any({"custom-build", "proc-macro"}.intersection(t["kind"]) for t in p["targets"]):
            raise ValueError(f"{key}: build-time code in shipping graph")
        edges[key] = set()
        for dep in p["dependencies"]:
            name = dep["name"].removeprefix("ruvex-")
            if (name not in ALLOWED[key] or dep["name"] != "ruvex-" + name
                    or not dep.get("path") or Path(dep["path"]).resolve() != paths[name]):
                raise ValueError(f"{key}: forbidden dependency {dep['name']} ({dep['kind']})")
            if dep["features"] or dep["uses_default_features"]:
                raise ValueError(f"{key}: unexpected dependency features on {name}")
            edges[key].add(name)
    for node in data["resolve"]["nodes"]:
        key = names[node["id"]]
        if node["features"] or {names[x] for x in node["dependencies"]} - edges[key]:
            raise ValueError(f"{key}: unexpected resolved dependencies or features")
    return edges


def closure(edges, seeds, *, reverse=False):
    found = set(seeds)
    while True:
        before = len(found)
        for key, deps in edges.items():
            if reverse and deps & found:
                found.add(key)
            if not reverse and key in found:
                found.update(deps)
        if len(found) == before:
            return found


def owners(paths):
    selected = set()
    for name in paths:
        path = (ROOT / name).resolve().relative_to(ROOT)
        for key, folder in DIRS.items():
            if path.is_relative_to(folder):
                selected.add(key)
                break
        else:
            if path.as_posix() in {"README.md", "README.zh-CN.md", "CONTRIBUTING.md", "CONTRIBUTING.zh-CN.md"}:
                continue
            if not path.parts or path.parts[0] not in {"research", "release", "docs", "tools", ".github"}:
                selected.update(DIRS)
    return selected


def changed():
    # Include staged edits, deletions and untracked files even before an initial commit.
    paths = set()
    for args in (["diff", "--name-only", "--no-renames"],
                 ["diff", "--cached", "--name-only", "--no-renames"],
                 ["ls-files", "--others", "--exclude-standard"]):
        out = subprocess.check_output(["git", *args, "-z"], cwd=ROOT)
        paths.update(item.decode("utf8") for item in out.split(b"\0") if item)
    return paths


def commands(data, graph, paths, action, affected=False, *, unit=False):
    """Resolve changes to a small set of Cargo invocations with no shell interpolation."""
    packages, focused, suites = set(), {}, set()
    features = set()
    tests = {Path(target["src_path"]).resolve(): target
             for pkg in data["packages"] for target in pkg["targets"]
             if "test" in target["kind"]}
    for name in paths:
        path = (ROOT / name).resolve()
        keys = owners([name])
        if len(keys) == 1:
            key = next(iter(keys))
            if path.is_relative_to(ROOT / DIRS[key] / "tests"):
                if path in tests:
                    test = tests[path]
                    group = tuple(sorted(test.get("required-features", ())))
                    focused.setdefault((key, group), set()).add(test["name"])
                else:
                    # Shared test helpers, removed targets and nested modules.
                    suites.add(key)
                continue
        if path == (ROOT / "crates/vm/src/memory.rs").resolve():
            features.add("ruvex-vm/host-memory")
        packages.update(keys)
    if affected:
        packages = closure(graph, packages, reverse=True)
    base = ["cargo", action, *FLAGS]
    source_flags = ["--features", ",".join(sorted(features))] if features else []
    if unit and action == "test":
        # A shared test helper still requires its package's entire suite.
        # Explicit integration targets remain selected below, even when a
        # source file in the same package was edited at the same time.
        targets = packages - suites
        if targets:
            flags = (["--lib"] if targets - {"cli"} else []) + (["--bins"] if "cli" in targets else [])
            yield base + [arg for name in sorted(targets) for arg in ("-p", "ruvex-" + name)] + flags + source_flags
        packages.clear()
    if action == "test":
        packages.update(suites)
    if packages:
        yield base + [arg for name in sorted(packages) for arg in ("-p", "ruvex-" + name)] + source_flags
    # Keep opt-in targets separate even if a default package test also runs.
    for key, group in sorted({(key, ()) for key in suites} | focused.keys()):
        if not group and key in packages and action == "test":
            continue
        if not group and key in suites:
            yield base + ["-p", "ruvex-" + key, "--tests"]
        else:
            flags = ["--features", ",".join(group)] if group else []
            yield base + ["-p", "ruvex-" + key] + flags + [
                arg for name in sorted(focused[key, group]) for arg in ("--test", name)]


# Explicit file selection can also target the development workspaces. They
# never become implicit consumers of a shipping edit or a default Git scan.
AUXILIARY = ("release/ruvex", "tools/conformance/host", "tools/dispatch", "tools/measurement", "research")


def auxiliary_commands(paths, action, affected):
    selected = {}
    for name in paths:
        path = (ROOT / name).resolve().relative_to(ROOT)
        for folder in AUXILIARY:
            if path.is_relative_to(folder):
                selected.setdefault(folder, set()).add(path)
                break
    for folder in sorted(selected):
        manifest = folder + "/Cargo.toml"
        base = ["cargo", action, *FLAGS, "--manifest-path", manifest]
        if folder != "research":
            # A package build does not select examples, and cargo test
            # normally compiles examples without executing their tests.
            paths_here = selected[folder]
            examples = {p for p in paths_here if p.is_relative_to(folder + "/examples")}
            if not examples:
                yield base
            elif paths_here != examples:
                yield base + ["--all-targets"]
            else:
                info = json.loads(subprocess.check_output(
                    ["cargo", "metadata", "--format-version", "1", "--no-deps",
                     *FLAGS, "--manifest-path", manifest], cwd=ROOT))
                names = {Path(t["src_path"]).resolve().relative_to(ROOT): t["name"]
                         for pkg in info["packages"] for t in pkg["targets"]
                         if "example" in t["kind"]}
                if examples <= names.keys():
                    yield base + [a for name in sorted({names[p] for p in examples})
                                  for a in ("--example", name)]
                else:
                    yield base + ["--examples"]
            continue
        # Query only the explicitly selected study workspace. Derive the
        # package names and reverse order from its actual locked graph.
        info = json.loads(subprocess.check_output(
            ["cargo", "metadata", "--format-version", "1", *FLAGS,
             "--manifest-path", manifest], cwd=ROOT))
        packages = {p["id"]: p for p in info["packages"] if p["id"] in info["workspace_members"]}
        edges = {n["id"]: set(n["dependencies"]) & packages.keys()
                 for n in info["resolve"]["nodes"] if n["id"] in packages}
        requested = set()
        for path in selected[folder]:
            keys = {key for key, pkg in packages.items()
                    if (ROOT / path).is_relative_to(Path(pkg["manifest_path"]).parent.resolve())}
            if not keys:
                requested = set(packages)
                break
            requested.update(keys)
        if affected:
            requested = closure(edges, requested, reverse=True)
        if requested == set(packages):
            yield base + ["--workspace"]
        else:
            yield base + [a for p in sorted(packages[k]["name"] for k in requested)
                          for a in ("-p", p)]


def impact(data, graph, paths, *, explicit=True, affected=False, unit=False):
    """Explain package-level impact without issuing a build or reading target caches."""
    paths = sorted(set(paths))
    sources, tests, auxiliary = set(), set(), set()
    for name in paths:
        path = (ROOT / name).resolve().relative_to(ROOT)
        keys = owners([name])
        for key in keys:
            if path.is_relative_to(DIRS[key] + "/tests"):
                tests.add(key)
            else:
                sources.add(key)
        auxiliary.update(folder for folder in AUXILIARY if path.is_relative_to(folder))
    downstream = closure(graph, sources, reverse=True)
    cold = closure(graph, sources | tests)
    # Keep Git discovery free of secondary workspace metadata. For explicit
    # edits, include exactly the commands that a matching --plan would show.
    def selected(action):
        plan = list(commands(data, graph, paths, action, affected, unit=unit))
        if explicit and auxiliary:
            plan.extend(auxiliary_commands(paths, action, affected))
        return plan

    return {
        "source_packages": sorted(sources),
        "test_packages": sorted(tests),
        "fresh_packages": sorted(cold),
        "local_rebuild": sorted(downstream & cold),
        "workspace_rebuild": sorted(downstream),
        "unaffected_packages": sorted(graph.keys() - downstream),
        "other_workspaces": sorted(auxiliary),
        "local_commands": list(commands(data, graph, paths, "check")),
        "check_commands": selected("check"),
        "build_commands": selected("build"),
        "test_commands": selected("test"),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["graph", "impact", "check", "build", "test", "isolated"])
    parser.add_argument("files", nargs="*", help="repository-relative source paths, default Git changes")
    parser.add_argument("--affected", action="store_true", help="include all consumers")
    parser.add_argument("--plan", action="store_true", help="print selected Cargo commands only")
    parser.add_argument("--unit", action="store_true",
                        help="select unit targets for shipping sources and retain explicit test files")
    args = parser.parse_args()
    if args.unit and args.action not in ("test", "impact"):
        parser.error("--unit applies to test and impact")
    plan = []
    if args.files and args.action in ("check", "test", "build"):
        plan = list(auxiliary_commands(args.files, args.action, args.affected))
    if plan and not owners(args.files):
        # A separate lockfile must remain usable even if the shipping
        # manifest is undergoing edits.
        run(plan, args.plan)
        return
    data = metadata()
    graph = validate(data)
    if args.action == "impact":
        print(json.dumps(impact(data, graph, args.files or changed(),
                                explicit=bool(args.files), affected=args.affected, unit=args.unit), indent=2))
        return
    if args.action == "graph":
        for name, adjacent in sorted(graph.items()):
            print(f"{name:12} {' '.join(sorted(adjacent))}")
        return
    if args.action == "isolated":
        plan = [["cargo", "check", *FLAGS, "--no-default-features", "-p", "ruvex-" + name]
                for name in sorted(graph)]
    else:
        plan = list(commands(data, graph, args.files or changed(), args.action, args.affected, unit=args.unit)) + plan
    run(plan, args.plan)


def run(plan, preview):
    if not plan:
        print("No package selected")
    for cmd in plan:
        print(" ".join(cmd), flush=True)
        if not preview:
            subprocess.run(cmd, cwd=ROOT, check=True)


if __name__ == "__main__":
    main()
