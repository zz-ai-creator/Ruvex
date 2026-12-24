#!/usr/bin/env bash
# Serial development acceptance. Use one fresh ignored evidence root across rounds.
set -euo pipefail
end=${1:?end phase}
out=${2:?target evidence directory}
case "$end" in 102|108|114) ;; *) exit 2 ;; esac
case "$(realpath -m "$out")" in "$PWD"/target/*) ;; *) exit 2 ;; esac
: "${CARGO_TARGET_DIR:?set isolated build directory}"
dir=tools/jit/g1
native=tools/jit/native/Cargo.toml
python3 -B "$dir/audit.py"
cargo test --locked --offline -p ruvex-vm --features jit --lib
for manifest in tools/jit/Cargo.toml "$native"; do
  cargo fmt --manifest-path "$manifest" --check
  cargo clippy --locked --offline --manifest-path "$manifest" --all-targets -- -D warnings
  args=()
  if [[ $manifest = "$native" ]]; then args=(--test native); fi
  cargo test --locked --offline --manifest-path "$manifest" "${args[@]}"
  cargo test --locked --offline --manifest-path "$manifest" --release "${args[@]}"
done
cargo build --locked --offline --manifest-path "$native" --release --bins
python3 -B "$dir/focused.py" "$end" "$out/f$end"
for ((phase=end-5;phase<=end;phase++)); do
  python3 -B "$dir/ablate.py" "$phase" "$out/$phase"
done
python3 -B "$dir/ablate.py" "$end" "$out/r$end" round
python3 -B "$dir/review.py" "$out" "$end"
