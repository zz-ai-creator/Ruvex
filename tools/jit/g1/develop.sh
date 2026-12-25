#!/usr/bin/env bash
set -euo pipefail
out=${1:?use fresh target path}
round=${2:?round}
case "$round" in
  1) phases=(114 133 134 115 120 127 128);;
  2) phases=(128 121 122 123 124 125 126);;
  3) phases=(126 129 130 131 132 116 117);;
  4) phases=(117 118 119 135 136 137 138);;
  5) phases=(138 139 140);;
  *) exit 2;;
esac
mkdir -p "$out"
export G1_BINARY="$out/driver-$round"
cp "$CARGO_TARGET_DIR/release/g1-bench" "$G1_BINARY"
export G1_CONTROL=${phases[0]}
for phase in "${phases[@]:1}"; do
 python3 -B tools/jit/g1/ablate.py "$phase" "$out/$phase"
 G1_CONTROL=$phase
done
G1_CONTROL=${phases[0]} python3 -B tools/jit/g1/ablate.py "$phase" "$out/round-$round" paired
