#!/usr/bin/env bash
# From the repository root, with a populated Cargo cache and pinned sources.
set -eu
out="$PWD/target/j"
mkdir -p "$out"
export CARGO_TARGET_DIR="$out/build"
manifest=tools/jit/Cargo.toml
cargo build --release --locked --offline --manifest-path tools/conformance/host/Cargo.toml --target-dir "$out/base"
cp "$out/base/release/ruvex-conformance" "$out/off"
cargo build --release --offline --locked --manifest-path "$manifest" --bins --examples
cp "$CARGO_TARGET_DIR/release/examples/bench" "$out/plain"
cp "$CARGO_TARGET_DIR/release/ruvex-jit" "$out/plaincli"
cargo build --release --offline --locked --manifest-path "$manifest" --features jit --bins --examples
cp "$CARGO_TARGET_DIR/release/examples/bench" "$out/jitbench"
cp "$CARGO_TARGET_DIR/release/ruvex-jit" "$out/jitcli"
cargo build --release --offline --locked --manifest-path tools/jit/conformance/Cargo.toml
for mode in auto force;do cp "$CARGO_TARGET_DIR/release/ruvex-jit-conformance" "$out/$mode";done
CARGO_HOME="${BOA_HOME:-$CARGO_HOME}" cargo +1.100.0 build --release --offline --locked --manifest-path tools/jit/bench/Cargo.toml --target-dir "$out/boa-build"
cp "$out/boa-build/release/boa22" "$out/boa22"
q="$out/quickjs-0.18.0"
(
    cd "$q"
    gcc -O3 -DNDEBUG -D_GNU_SOURCE -c quickjs.c dtoa.c libregexp.c libunicode.c
    ar rcs libqjs.a quickjs.o dtoa.o libregexp.o libunicode.o
)
gcc -O3 -I"$q" tools/jit/bench/quick.c "$q/libqjs.a" -lm -lpthread -ldl -o "$out/qjs"
cd "$out"
python3 -B ../../tools/jit/bench/prepare.py
for i in plaincli jitcli plain jitbench boa22 qjs;do
    strip --strip-all -o "$i.stripped" "$i"
    echo "$i" "$(stat -c %s "$i")" "$(stat -c %s "$i.stripped")" "$(gzip -9nc "$i.stripped"|wc -c)"
done >sizes.txt
