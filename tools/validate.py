"""Plan one validation level without chaining overlapping lower levels."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import time
import workspace as ws


def plan(level, paths):
    data = ws.metadata()
    graph = ws.validate(data)
    known = paths and all(len(ws.owners([p])) == 1 and p.endswith(".rs")
                          and (ws.ROOT / p).is_file() for p in paths)
    if level < 3 and not known:
        level = 3
    if level < 3:
        report = ws.impact(data, graph, paths, affected=level == 2)
        commands = report["local_commands" if level == 0 else "test_commands"]
        if commands:
            if level == 2 and ("engine" in report["workspace_rebuild"] or "engine" in report["test_packages"]):
                commands = [cmd for cmd in commands if "--test" not in cmd or
                            cmd[cmd.index("--test")+1:] != ["host_memory"]]
                commands += [["cargo", "host-memory"], ["cargo", "host-memory", "--release"]]
            return level, commands
        level = 3
    py = [sys.executable, "-B"]
    commands = [py + ["-m", "unittest", "discover", "-s", folder]
                for folder in ("tools", "tools/conformance")]
    commands += [py + ["tools/workspace.py", "isolated"]]
    for profile in ([], ["--release"]):
        commands += [["cargo", "test", *ws.FLAGS, "--workspace", *profile],
                     ["cargo", "host-memory", *profile]]
    commands.append(["cargo", "test", *ws.FLAGS, "--workspace", "--manifest-path", "release/ruvex/Cargo.toml"])
    for target in ("conformance/host", "dispatch", "measurement"):
        commands.append(["cargo", "test", *ws.FLAGS, "--manifest-path",
                         f"tools/{target}/Cargo.toml", "--all-targets"])
    jit = ["--manifest-path", "tools/jit/Cargo.toml"]
    commands += [["cargo", "test", *ws.FLAGS, "-p", "ruvex-vm", "--features", "jit", "--lib"],
                 ["cargo", "fmt", *jit, "--check"],
                 ["cargo", "test", *ws.FLAGS, *jit],
                 ["cargo", "test", *ws.FLAGS, *jit, "--release"],
                 ["cargo", "clippy", *ws.FLAGS, *jit, "--all-targets", "--", "-D", "warnings"]]
    commands += [["cargo", "build", *ws.FLAGS, "--release", "-p", "ruvex-cli"],
                 py + ["tools/documentation.py", str(Path(os.environ.get("CARGO_TARGET_DIR",ws.ROOT/"target")).resolve() / "release" /
                        ("ruvex.exe" if sys.platform == "win32" else "ruvex"))]]
    return level, commands


def groups(paths):
    selected = set()
    for path in paths:
        name = Path(path).stem
        crate = path.split("/")[1]
        if crate in ("syntax", "compiler") and name in ("lib", "script", "pattern", "enumeration", "functions"):
            selected.update(("language/expressions/assignmenttargettype/", "language/expressions/assignment/",
                             "language/expressions/compound-assignment/", "language/statements/for-in/",
                             "language/statements/for-of/", "language/statements/for-await-of/"))
        if name in ("realm", "realms", "memory", "host_memory", "calls", "functions", "services", "heritage", "symbols", "collect", "library", "object"):
            selected.add("@createRealm")
        if crate == "buffer" or "binary" in Path(path).parts or name in ("binary", "elements", "host_memory", "atomic", "waiters", "shared"):
            selected.update(("built-ins/Atomics/", "built-ins/SharedArrayBuffer/", "built-ins/ArrayBuffer/",
                             "built-ins/DataView/", "built-ins/TypedArray/"))
        if name in ("weak", "collect", "memory", "host_memory", "promise", "arena", "keyed_collections"):
            selected.update(("built-ins/WeakRef/", "built-ins/FinalizationRegistry/",
                             "built-ins/WeakMap/", "built-ins/WeakSet/", "built-ins/Promise/"))
        if name in ("wrappers", "scalar"):
            selected.add("built-ins/Number/")
        if name in ("bindings", "names", "scripts", "enumeration", "memory", "dynamic", "functions", "services", "host_memory"):
            selected.update(("language/eval-code/", "built-ins/eval/", "language/statements/variable/",
                             "language/statements/function/"))
            selected.update(("language/global-code/", "language/identifier-resolution/",
                             "language/statements/let/", "language/statements/const/"))
        if crate == "calendar" or name in ("date", "instant", "temporal", "span", "duration", "plain", "clock", "civil", "zoned", "partial"):
            selected.update(("built-ins/Date/", "built-ins/Temporal/"))
        elif crate == "regexp" or "regexp" in name:
            selected.add("built-ins/RegExp/prototype/")
        elif crate == "integer" or "bigint" in name:
            selected.update(("built-ins/BigInt/", "language/literals/bigint/"))
        elif crate in ("syntax", "identifier", "source"):
            selected.update(("language/identifiers/", "language/asi/", "language/white-space/"))
        elif crate in ("compiler", "ir", "flow", "bytecode"):
            selected.update(("language/statements/for/", "language/expressions/assignment/",
                             "language/statements/if/"))
        elif crate not in ("image", "cli"):
            selected.update(("built-ins/Object/keys/", "language/expressions/call/"))
        for token, family in (("array", "Array"), ("promise", "Promise"), ("string", "String"),
                              ("proxy", "Proxy"), ("map", "Map"), ("symbol", "Symbol"),
                              ("iterator", "Iterator"), ("reflect", "Reflect"), ("binary", "DataView")):
            if token in name:
                selected.add("built-ins/" + family + "/")
    return sorted(selected)


def incremental(paths):
    py = [sys.executable, "-B"]
    commands = []
    rust = []
    paths = sorted({Path(p).as_posix() for p in paths})
    for p in paths:
        if p.endswith(".rs") and len(ws.owners([p])) == 1 and (ws.ROOT / p).is_file():
            rust.append(p)
        elif not (p.startswith(("tools/", "docs/", ".github/")) and p.endswith((".py", ".md", ".yml"))
                  or p in ("AGENTS.md", "README.md")):
            return plan(3, paths)
    if not paths:
        return 0, []
    if len(paths) != len(rust):
        for folder in ("tools", "tools/conformance"):
            commands.append(py + ["-m", "unittest", "discover", "-s", folder])
    if rust:
        level, tests = plan(2, rust)
        commands += [["cargo", "fmt", "--all", "--check"], *tests]
        prefixes = groups(rust)
        target = Path(os.environ.get("CARGO_TARGET_DIR", ws.ROOT / "target")).resolve()
        inputs = ws.ROOT / "target/work/test262"
        if prefixes and all((inputs / f).is_file() for f in ("tests.tar.gz", "cases.jsonl")):
            commands += [["cargo", "build", *ws.FLAGS, "--manifest-path",
                          "tools/conformance/host/Cargo.toml", "--target-dir", str(target)],
                         py + ["tools/conformance/focused.py", str(inputs), str(target / "debug" /
                               ("ruvex-conformance.exe" if sys.platform=="win32" else "ruvex-conformance")),
                               *prefixes]]
        elif prefixes:
            print("No pinned inputs. Test262 deferred to mandatory CI.", file=sys.stderr)
        return level, commands
    return 1, commands


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("level", nargs="?", default="auto", choices=["auto","0","1","2","3"])
    parser.add_argument("paths", nargs="*")
    parser.add_argument("--plan", action="store_true")
    args = parser.parse_args()
    paths = args.paths or sorted(ws.changed())
    level, commands = incremental(paths) if args.level=="auto" else plan(int(args.level), paths)
    print(json.dumps(dict(level=level, commands=commands)), flush=True)
    if not args.plan:
        for command in commands:
            start = time.monotonic()
            result = subprocess.run(command, cwd=ws.ROOT)
            print(json.dumps(dict(command=command, seconds=time.monotonic()-start,
                                  status=result.returncode)), flush=True)
            result.check_returncode()
