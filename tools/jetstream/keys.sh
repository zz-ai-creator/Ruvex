#!/usr/bin/env bash
set -eu
p="$PWD/target/work/five"
export CARGO_TARGET_DIR="$p/build"
cargo build --manifest-path target/jetstream-adapters/ruvex/Cargo.toml --release \
    --locked --offline --features ruvex-engine/diagnostic-general \
    --message-format=json > "$p/key-build.jsonl"
value=$(python -B -c 'import json,sys
for r in map(json.loads,sys.stdin):
    if r.get("target",{}).get("name")=="ruvex_value" and "filenames" in r:
        print(next(f for f in r["filenames"] if f.endswith(".rlib")))' < "$p/key-build.jsonl")
rustc --edition=2024 -O tools/jetstream/keys.rs -L "dependency=$p/build/release/deps" \
    --extern "ruvex_value=$value" -o "$p/bin/${1:?supply a binary name}"
