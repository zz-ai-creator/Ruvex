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
    for manifest in ("research", "release/ruvex"):
        commands.append(["cargo","test",*ws.FLAGS,"--workspace","--manifest-path",manifest+"/Cargo.toml"])
    for target in ("conformance/host", "dispatch", "measurement"):
        commands.append(["cargo", "test", *ws.FLAGS, "--manifest-path",
                         f"tools/{target}/Cargo.toml", "--all-targets"])
    commands += [["cargo", "build", *ws.FLAGS, "--release", "-p", "ruvex-cli"],
                 py + ["tools/documentation.py", str(Path(os.environ.get("CARGO_TARGET_DIR",ws.ROOT/"target")).resolve() / "release" /
                        ("ruvex.exe" if sys.platform == "win32" else "ruvex"))]]
    return level, commands


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("level", type=int, choices=range(4))
    parser.add_argument("paths", nargs="*")
    parser.add_argument("--plan", action="store_true")
    args = parser.parse_args()
    level, commands = plan(args.level, args.paths or sorted(ws.changed()))
    print(json.dumps(dict(level=level, commands=commands)), flush=True)
    if not args.plan:
        for command in commands:
            start = time.monotonic()
            result = subprocess.run(command, cwd=ws.ROOT)
            print(json.dumps(dict(command=command, seconds=time.monotonic()-start,
                                  status=result.returncode)), flush=True)
            result.check_returncode()
