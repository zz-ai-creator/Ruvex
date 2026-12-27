"""Check the standalone workspace graph, including optional and test edges."""

import argparse
import json
from pathlib import Path
import re
import subprocess

ROOT = Path(__file__).resolve().parents[1]
LAYERS = {"runtime": 0, "types": 1, "ops": 2, "benchmarks": 3}
FACADE = "ruvex-kernel"
PROBE = "foundation-probe"


def cargo(*args, **kwargs):
    return subprocess.run(["cargo", *args, "--offline", "--locked"],
                          cwd=ROOT, check=True, **kwargs)


def graph():
    result = cargo("metadata", "--format-version=1", "--all-features",
                   stdout=subprocess.PIPE)
    data = json.loads(result.stdout)
    members = {p["name"]: p for p in data["packages"] if p["id"] in data["workspace_members"]}
    dirs = {name: Path(p["manifest_path"]).parent.resolve() for name, p in members.items()}
    levels = {name: LAYERS[d.relative_to(ROOT).parts[0]] for name, d in dirs.items()}
    edges = {}
    for name, package in members.items():
        edges[name] = set()
        for dep in package["dependencies"]:
            target = dep["name"]
            if "path" not in dep:
                if target.startswith("ruvex-"):
                    raise ValueError(f"External engine dependency in {name}: {target}")
                continue
            if target not in dirs or Path(dep["path"]).resolve() != dirs[target]:
                raise ValueError(f"Non-member path dependency in {name}: {target}")
            if levels[target] > levels[name] or (target == FACADE and name != PROBE):
                raise ValueError(f"Invalid edge {name} -> {target}")
            edges[name].add(target)
        for target in package["targets"]:
            if not Path(target["src_path"]).resolve().is_relative_to(dirs[name]):
                raise ValueError(f"External source for {name}: {target['name']}")
        for source in dirs[name].rglob("*.rs"):
            text = source.read_text(encoding="utf8")
            for path in re.findall(r'(?:#\[\s*path\s*=|include!\s*\()\s*"([^"]+)"', text):
                if not (source.parent / path).resolve().is_relative_to(dirs[name]):
                    raise ValueError(f"External source included by {source.name}: {path}")
    return edges


def order(edges):
    """Topological order with test dependencies included."""
    done = set()
    while len(done) < len(edges):
        ready = sorted(name for name, deps in edges.items() if name not in done and deps <= done)
        if not ready:
            raise ValueError(f"Cyclic package dependencies: {sorted(set(edges) - done)}")
        for name in ready:
            done.add(name)
            yield name


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--test", action="store_true", help="Test each package separately")
    parser.add_argument("--release", action="store_true")
    parser.add_argument("packages", nargs="*")
    opts = parser.parse_args()
    edges = graph()
    targets = set(opts.packages) or set(edges)
    if targets - edges.keys():
        parser.error(f"Unknown packages: {sorted(targets - edges.keys())}")
    for name in order(edges):
        if name not in targets:
            continue
        print(name, "->", ", ".join(sorted(edges[name])) or "-", flush=True)
        if opts.test:
            args = ["test", "-p", name, "-j1", "--features", "diagnostic-general"]
            if opts.release:
                args.append("--release")
            cargo(*args)


if __name__ == "__main__":
    main()
