#!/usr/bin/env bash
set -eu
p="$PWD/target/work/five"
export CARGO_TARGET_DIR="$p/build"
cargo build --manifest-path target/jetstream-adapters/ruvex/Cargo.toml --release \
    --locked --offline --features ruvex-engine/diagnostic-general \
    --message-format=json > "$p/slot-build.jsonl"
heap=$(python -B -c 'import json,sys
for r in map(json.loads,sys.stdin):
    if r.get("target",{}).get("name")=="ruvex_heap" and "filenames" in r:
        print(next(f for f in r["filenames"] if f.endswith(".rlib")))' < "$p/slot-build.jsonl")
rustc --edition=2024 -O tools/jetstream/slots.rs -L "dependency=$p/build/release/deps" \
    --extern "ruvex_heap=$heap" -o "$p/bin/${1:?supply a binary name}"
