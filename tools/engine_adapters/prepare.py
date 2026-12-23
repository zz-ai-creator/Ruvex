"""Materialize independent benchmark manifests outside the engine workspace."""
from pathlib import Path
import json
import os
import shutil

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
OUT = ROOT / "target" / "engine-adapters"


def prepare():
    for name, dependency in {
        "ruvex": "ruvex-engine = { path = " + json.dumps(os.path.relpath(
            ROOT / "crates" / "engine", OUT / "ruvex").replace(os.sep, "/")) + " }",
        "boa": 'boa_engine = "=0.22.0"',
        "quickjs_ng": 'rquickjs-sys = "=0.15.0"',
        "v8": 'v8 = "=158.1.0"',
    }.items():
        dest = OUT / name
        (dest / "src").mkdir(parents=True, exist_ok=True)
        for src, output in [(name, "main"), ("common", "common")]:
            shutil.copyfile(HERE / (src + ".rs"), dest / "src" / (output + ".rs"))
        manifest = f"""[workspace]
[package]
name = "measure-{name}"
version = "0.1.0"
edition = "2024"
publish = false
[dependencies]
{dependency}
"""
        (dest / "Cargo.toml").write_text(manifest, encoding="utf8")


if __name__ == "__main__":
    prepare()
