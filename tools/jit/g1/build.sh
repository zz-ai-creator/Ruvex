#!/usr/bin/env bash
set -eu
out=$PWD/target/g1
mkdir -p "$out/history"
git archive 4ba76cb | tar xf - -C "$out/history"
for name in history plain; do
  root=$PWD
  if [ "$name" = history ];then root=$out/history;fi
  dest=$out/$name-build
  cargo build --release --locked --offline -p ruvex-engine --features host-memory --manifest-path "$root/Cargo.toml" --target-dir "$dest"
  rustc --edition 2024 -C opt-level=3 -C codegen-units=16 tools/jit/g1/driver.rs -L dependency="$dest/release/deps" --extern ruvex_engine="$dest/release/libruvex_engine.rlib" -o "$out/$name-bench"
done
cargo build --manifest-path tools/jit/native/Cargo.toml --bin g1-bench --release --offline --locked
cp "$CARGO_TARGET_DIR/release/g1-bench" "$out/native-bench"
