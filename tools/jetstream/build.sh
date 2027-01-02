#!/usr/bin/env bash
# Run from the repository root with the locked crate cache already populated.
set -eu
p="$PWD/target/work/five"
export CARGO_TARGET_DIR="$p/build"
mkdir -p "$p/bin"
config=()
if [[ -f "$p/vendor.toml" ]]; then config=(--config "$p/vendor.toml"); fi
if [[ -f "$p/v8.a.gz" ]]; then
    echo "c5182b69b5530da17d086a99deb595509af439cc26cc3612713087ebd75b7894  $p/v8.a.gz" | sha256sum -c -
    export RUSTY_V8_ARCHIVE="$p/v8.a.gz"
fi
if [[ -d "$p/vendor/v8-158.1.0" ]]; then
    export RUSTY_V8_SRC_BINDING_PATH="$p/vendor/v8-158.1.0/gen/src_binding_release_x86_64-unknown-linux-gnu.rs"
fi
build_adapter() {
    local name=$1 output=$2
    shift 2
    cargo "${config[@]}" build --release --locked --offline \
        --manifest-path "target/jetstream-adapters/$name/Cargo.toml" "$@"
    cp "$CARGO_TARGET_DIR/release/measure-$name" "$p/bin/$output"
}
if [[ ${1:-} == profile ]]; then
    build_adapter profile profile --features ruvex-engine/diagnostic-general,ruvex-engine/dispatch-profile
elif [[ ${1:-} == candidate ]]; then
    build_adapter ruvex candidate --features ruvex-engine/diagnostic-general
else
    for name in rs boa quickjs_ng v8 ruvex; do build_adapter "$name" "$name"; done
    build_adapter ruvex general --features ruvex-engine/diagnostic-general
fi
