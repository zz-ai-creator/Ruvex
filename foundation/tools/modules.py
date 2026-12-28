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


# Check production sources, including ops. Test fixtures may implement host
# callbacks but the library must never allocate a private cache or allocator.
RUNTIME_ONLY = re.compile(
    r"\b(?:struct|enum|trait)\s+(?:BlockCache|BlockStorage|StoragePolicy|"
    r"BufferStack|Scratch|Workspace|Snapshot|Slots|Vacancies|Bitmap|Cache|"
    r"AdaptivePool|PagedVec|OrderedIndex|Index|Bin|Lease|PagePool)\b"
    r"|\.\s*(?:try_)?reserve(?:_exact)?\s*\("
    r"|\b(?:Vec\s*::\s*with_capacity|Box\s*::\s*new)\s*\("
    r"|\b(?:impl\s+(?:\w+::)*BlockStorage\s+for|thread_local|global_allocator)\b"
)


# Match source tokens outside comments, string literals and test-only modules.
# Do not stop scanning at the first test module: production items may follow.
LITERALS = re.compile(
    r'//[^\n]*|/\*.*?\*/|\br(?P<fence>#+)".*?"(?P=fence)|"(?:\\.|[^"\\])*"'
    r"|'(?:\\.|[^'\\\n])'", re.S)
TEST_ITEM = re.compile(r"#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]\s*"
                       r"(?:use\s+[^;]+;|mod\s+\w+\s*\{)")
RAW_VECTOR = re.compile(r"\bVec\b|\bvec\s*!|\.\s*to_vec\s*\(|\bvec\s*::\s*\*"
                        r"|\buse\s+(?:std|alloc)\s*::\s*vec\s*(?:as\s+\w+\s*)?;")


def production(text):
    source = LITERALS.sub(" ", text)
    offset = 0
    while match := TEST_ITEM.search(source, offset):
        yield source[offset:match.start()]
        offset = match.end()
        if match.group().endswith("{"):
            depth = 1
            for brace in re.finditer(r"[{}]", source[offset:]):
                depth += 1 if brace.group() == "{" else -1
                if not depth:
                    offset += brace.end()
                    break
            if depth:
                raise ValueError("Unbalanced test module")
    yield source[offset:]


def check_sequence(path, text):
    relative = path.relative_to(ROOT)
    if relative.parts[0] not in ("runtime", "types", "ops") or "src" not in relative.parts:
        return
    if relative.as_posix() == "runtime/memory/src/standard.rs":
        return
    for region in production(text):
        match = RAW_VECTOR.search(region)
        if match:
            raise ValueError(f"Direct vector in {relative}: {match.group()}. Use Sequence.")


def check_ownership(path, text):
    relative = path.relative_to(ROOT)
    if relative.parts[0] not in ("types", "ops") or "src" not in relative.parts:
        return
    if relative.as_posix() == "types/magnitude/src/stages.rs":
        return  # Test-only timing diagnostics.
    source = re.split(r"(?m)^#\[cfg\(test\)\]\s*mod tests\s*\{", text, maxsplit=1)[0]
    source = re.sub(r"//[^\n]*", "", source)
    match = RUNTIME_ONLY.search(source)
    if match:
        raise ValueError(f"Runtime ownership in {relative}: {match.group()}")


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
            check_sequence(source, text)
            check_ownership(source, text)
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
