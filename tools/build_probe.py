"""Time production build scopes on disposable sources, never on the daily target."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
from statistics import median
import subprocess
import tempfile
from time import perf_counter as monotonic
import workspace as ws

SCOPES = {"default": [], "front": ["-p", "ruvex-syntax"], "whole": ["--workspace"]}
SCOPES.update({name: ["-p", "ruvex-" + name] for name in ws.DIRS})
EDITS = {
    "vm": ("self.pc\n    }", "core::hint::black_box(self.pc)\n    }"),
    "intrinsics": (None, "pub const GLOBAL_COUNT: usize = GLOBAL_CONSTANTS.len();"),
    "syntax": ("        &self.s[self.pos..]\n", "        &self.s[core::hint::black_box(self.pos)..]\n"),
    "bytecode": (None, "pub const WORD_BYTES: usize = size_of::<u32>();"),
    "cli": ("const FUEL: u64 = 1_000_000;", "const FUEL: u64 = 999_999;"),
}


def stage(root):
    for item in ["crates", "apps", ".cargo"]:
        shutil.copytree(ws.ROOT / item, root / item, ignore=shutil.ignore_patterns("target", ".local"))
    for item in ["Cargo.toml", "Cargo.lock", "rust-toolchain.toml"]:
        shutil.copyfile(ws.ROOT / item, root / item)
    h = hashlib.sha256()
    for f in sorted(root.rglob("*")):
        if f.is_file():
            h.update(f.relative_to(root).as_posix().encode() + b"\0")
            h.update(hashlib.sha256(f.read_bytes()).digest())
    return h.hexdigest()


def edit_path(key):
    filename = "command.rs" if key == "cli" else "lib.rs"
    return Path(ws.DIRS[key]) / "src" / filename


def edit(root, key):
    path = root / edit_path(key)
    text = path.read_text(encoding="utf8")
    old, new = EDITS.get(key, (None, 'pub const BUILD_PROBE: u8 = 1;'))
    if old is not None and text.count(old) != 1:
        raise ValueError(f"refresh the {key} probe for the current source")
    text = text.replace(old, new) if old else text + "\n" + new + "\n"
    path.write_text(text, encoding="utf8", newline="\n")


def build(root, scope, expected, deadline, action):
    cmd = ["cargo", action, *ws.FLAGS, "-v", "--message-format=json",
           "--target-dir", str(root / "cache" / scope), *SCOPES[scope]]
    env = dict(os.environ, CARGO_TERM_COLOR="never", CARGO_INCREMENTAL="1")
    env["CARGO_BUILD_BUILD_DIR"] = str(root / "cache" / scope)
    start = monotonic()
    if start >= deadline:
        raise TimeoutError("batch expired")
    run = subprocess.run(cmd, cwd=root, capture_output=True, env=env, timeout=deadline - start)
    elapsed = (monotonic() - start) * 1000
    logs = run.stderr.decode(errors="replace")
    if run.returncode:
        raise RuntimeError(logs + run.stdout.decode(errors="replace"))
    artifacts = [x for x in map(json.loads, run.stdout.splitlines()) if x["reason"] == "compiler-artifact"]
    dirty = set()
    artifact_bytes = 0
    for item in artifacts:
        if item["features"]:
            raise RuntimeError(f"unexpected features {item['features']}")
        if not item["fresh"]:
            key = Path(item["manifest_path"]).parent.name
            dirty.add(key)
            artifact_bytes += sum(Path(p).stat().st_size for p in item["filenames"])
    compiles = sum(bool(re.search(r"\bRunning .+--crate-name ", line)) for line in logs.splitlines())
    if dirty != expected or compiles != len(dirty):
        raise RuntimeError(f"expected {expected}, found {dirty}, {compiles} invocations\n{logs}")
    return dict(scope=scope, ms=elapsed, dirty=sorted(dirty), rustc=compiles, artifact_bytes=artifact_bytes)


def matrix(edges, all_edits, package):
    if package is not None:
        if all_edits or package not in edges:
            raise ValueError("select a single package or the full sweep")
        return {key: [package, "whole"] for key in ["fresh", "unchanged", package]}
    extra = sorted(edges.keys() - EDITS.keys()) if all_edits else []
    scenarios = {}
    for key in ["fresh", "unchanged", *EDITS, *extra]:
        order = ["default", "whole"]
        if key in {"fresh", "unchanged", "syntax"} or key in extra:
            order.append("front")
        scenarios[key] = ["whole"] if key == "cli" else order
    return scenarios


def batch(out, rounds, offset, all_edits=False, action="build", package=None):
    deadline = monotonic() + 270
    edges = ws.validate(ws.metadata())
    scopes = {"default": ws.closure(edges, ws.DEFAULT), "front": ws.closure(edges, {"syntax"}),
              "whole": set(edges)}
    scenarios = matrix(edges, all_edits, package)
    if package:
        scopes[package] = ws.closure(edges, {package})
    out = out.resolve()
    ws.check_output(out)
    out.mkdir(parents=True, exist_ok=False)
    manifest = {c: subprocess.check_output([c, "-Vv"], cwd=ws.ROOT, text=True)
                for c in ["rustc", "cargo"]}
    additional = sorted(edges.keys() - EDITS.keys()) if all_edits else []
    manifest.update(rounds=rounds, offset=offset, additional=additional, action=action, package=package)
    rows = []
    with (out / "builds.jsonl").open("x", encoding="utf8") as raw:
        for i in range(offset, offset + rounds):
            with tempfile.TemporaryDirectory(dir=out) as tmp:
                root = Path(tmp)
                digest = stage(root)
                if digest != manifest.setdefault("source_sha256", digest):
                    raise RuntimeError("shipping sources changed during measurement")
                for key, order in scenarios.items():
                    if key in edges:
                        edit(root, key)
                    if key == "fresh":
                        invalidated = set(edges)
                    elif key == "unchanged":
                        invalidated = set()
                    else:
                        invalidated = ws.closure(edges, {key}, reverse=True)
                    # All scopes have independent caches. Rotate and reverse pairs.
                    k = (i // 2) % len(order)
                    order = order[k:] + order[:k]
                    if i % 2:
                        order.reverse()
                    for scope in order:
                        row = build(root, scope, scopes[scope] & invalidated, deadline, action)
                        row.update(round=i, edit=key)
                        rows.append(row)
                        print(json.dumps(row, sort_keys=True), file=raw, flush=True)
            print(f"verified round {i + 1}", flush=True)
    summary = []
    for key, scope in sorted({(r["edit"], r["scope"]) for r in rows}):
        part = [r for r in rows if (r["edit"], r["scope"]) == (key, scope)]
        if len(part) != rounds:
            raise RuntimeError("incomplete timing set")
        summary.append(dict(edit=key, scope=scope, dirty=part[0]["dirty"],
                            median_ms=round(median(r["ms"] for r in part), 2),
                            median_bytes=median(r["artifact_bytes"] for r in part)))
    manifest.update(rows=len(rows), summary=summary)
    (out / "summary.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf8")


if __name__ == "__main__":
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument("output", type=Path)
    args.add_argument("--rounds", type=int, default=16)
    args.add_argument("--offset", type=int, default=0)
    selection = args.add_mutually_exclusive_group()
    selection.add_argument("--package", choices=sorted(ws.DIRS),
                           help="compare just this package to the whole workspace on the same edit")
    selection.add_argument("--all-edits", action="store_true", help="also change every remaining shipping library in turn")
    args.add_argument("--action", choices=("build", "check"), default="build")
    opts = args.parse_args()
    if opts.rounds < 1 or opts.offset < 0:
        args.error("invalid round range")
    batch(opts.output, opts.rounds, opts.offset, opts.all_edits, opts.action, opts.package)
