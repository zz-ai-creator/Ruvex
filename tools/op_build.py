"""Build one locked serial benchmark adapter and emit its local build identity."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tomllib

from engine_adapters import prepare
from op_identity import digest, validate_record

PACKAGES = {"ruvex": "ruvex-engine", "boa": "boa_engine",
            "quickjs-ng": "rquickjs-sys", "v8": "v8"}


def switches():
    root = prepare.ROOT / "crates" / "engine"
    features = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf8"))["features"]
    return tuple(k for k in features if k.startswith("disable-") or k == "diagnostic-general")


def inventory_tag():
    """Identify the registered feature graph independently of code revisions."""
    graph = {}
    for manifest in (prepare.ROOT / "crates").glob("*/Cargo.toml"):
        package = tomllib.loads(manifest.read_text(encoding="utf8"))
        groups = {key: sorted(set(edges)) for key, edges in package.get("features", {}).items()
                  if key.startswith("disable-") or key in ("unfused", "diagnostic-general")}
        if groups:
            graph[package["package"]["name"]] = groups
    if not graph.get("ruvex-engine", {}).get("diagnostic-general"):
        raise ValueError("missing diagnostic feature inventory")
    data = json.dumps(graph, sort_keys=True, separators=(",", ":")).encode()
    return "+diagnostic-general." + hashlib.sha256(data).hexdigest()[:24]


def current_general(record):
    return (record.get("role") == "ruvex"
            and (record.get("version") or "").endswith(inventory_tag()))


def fingerprint(directory, role, unfused=False, disable=None):
    files = [directory / "Cargo.toml", directory / "Cargo.lock",
             directory / "src/main.rs", directory / "src/common.rs"]
    root = prepare.ROOT
    if role == "ruvex":
        files += [root / "Cargo.toml"]
        files.extend(sorted(f for f in (root / "crates").rglob("*")
                            if f.is_file() and "target" not in f.parts
                            and not {"tests", "examples"}.intersection(f.relative_to(root).parts)))
    for config in (root / ".cargo/config.toml", root / ".cargo/config"):
        if config.is_file():
            files.append(config)
    flags = {k: v for k, v in os.environ.items() if k.startswith(
        ("RUSTFLAGS", "CARGO_PROFILE_", "CARGO_TARGET_", "CARGO_BUILD_", "CARGO_ENCODED_RUSTFLAGS",
         "RUSTC", "CC", "CXX", "CFLAGS", "RUSTY_V8"))}
    info = hashlib.sha256(json.dumps(flags, sort_keys=True).encode())
    for cmd in (["rustc", "-vV"], ["cargo", "-V"]):
        info.update(subprocess.check_output(cmd))
    info.update(b"release:locked:offline:unfused" if unfused else b"release:locked:offline:default")
    if disable:
        info.update((":" + disable).encode())
        if disable == "diagnostic-general":
            info.update(inventory_tag().encode())
    for path in files:
        info.update(path.relative_to(root).as_posix().encode() + b"\0")
        info.update(hashlib.sha256(path.read_bytes()).digest())
    return info.hexdigest()


def freeze(binary, record, revision):
    """Pin an already verified build without changing its executable bytes."""
    dest = prepare.ROOT / "target" / "benchmarks" / "frozen" / revision
    dest.mkdir(parents=True, exist_ok=True)
    target = dest / ("before" + binary.suffix)
    sidecar = target.with_name(target.name + ".build.json")
    expected = dict(record, role="before")
    if not target.exists():
        with target.open("xb") as out:
            out.write(binary.read_bytes())
    if digest(target.read_bytes()) != record["binary"]:
        raise ValueError("frozen executable differs")
    if not sidecar.exists():
        with sidecar.open("x", encoding="ascii") as out:
            json.dump(expected, out)
    if json.loads(sidecar.read_bytes()) != expected:
        raise ValueError("frozen build provenance differs")


def check_revision(revision):
    def git(*args):
        return subprocess.check_output(["git", *args], cwd=prepare.ROOT).strip()
    if git("rev-parse", "HEAD").decode() != revision:
        raise ValueError("freeze requires the exact checked-out revision")
    if git("status", "--porcelain", "--untracked-files=all", "--",
           "crates", "Cargo.toml", "Cargo.lock", "tools/engine_adapters", ".cargo"):
        raise ValueError("uncommitted engine or adapter inputs")


def build(role, revision=None, unfused=False, disable=None):
    if disable and (disable not in switches() or role != "ruvex" or revision or unfused):
        raise ValueError("invalid diagnostic configuration")
    if unfused and (role != "ruvex" or revision):
        raise ValueError("unfused is a diagnostic Ruvex build only")
    if revision:
        if role != "ruvex":
            raise ValueError("only Ruvex builds can be frozen")
        check_revision(revision)
    name = role.replace("-", "_")
    directory = prepare.OUT / name
    lock = tomllib.loads((directory / "Cargo.lock").read_text(encoding="utf8"))
    version, = [p["version"] for p in lock["package"] if p["name"] == PACKAGES[role]]
    for source, dest in ((name, "main"), ("common", "common")):
        if (directory / "src" / (dest + ".rs")).read_bytes() != (prepare.HERE / (source + ".rs")).read_bytes():
            raise ValueError("refresh generated adapter sources before building")
    identity = fingerprint(directory, role, unfused, disable)
    variant = "unfused" if unfused else disable
    extra = ["--features", "ruvex-engine/" + variant, "--target-dir",
             str(prepare.ROOT / "target" / variant)] if variant else []
    result = subprocess.check_output([
        "cargo", "build", "--manifest-path", str(directory / "Cargo.toml"),
        "--locked", "--offline", "--release", "--message-format=json-render-diagnostics", *extra,
    ], cwd=prepare.ROOT)
    binary, = [Path(item["executable"]) for item in map(json.loads, result.splitlines())
               if item.get("executable") and item["target"]["name"] == "measure-" + name]
    if identity != fingerprint(directory, role, unfused, disable):
        raise ValueError("build inputs changed")
    if variant:
        version += inventory_tag() if variant == "diagnostic-general" else "+" + variant
    record = dict(role=role, version=PACKAGES[role] + "-" + version,
                  build=identity, binary=digest(binary.read_bytes()))
    validate_record(record, role, record["binary"])
    binary.with_name(binary.name + ".build.json").write_text(json.dumps(record), encoding="ascii")
    if revision:
        check_revision(revision)
        freeze(binary, record, revision)
    print(json.dumps(record))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("role", choices=PACKAGES)
    parser.add_argument("--freeze", metavar="FULL_COMMIT")
    parser.add_argument("--unfused", action="store_true")
    parser.add_argument('--disable', choices=switches())
    args = parser.parse_args()
    build(args.role, args.freeze, args.unfused, args.disable)
