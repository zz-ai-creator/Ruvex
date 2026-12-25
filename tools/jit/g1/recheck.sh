#!/usr/bin/env bash
# Recheck reviewed paths against the frozen final driver.
set -euo pipefail
out=${1:?target/g2}
export G1_BINARY="$out/native-bench" G1_TRACE=1
for pair in 114:133 134:115 127:128 123:124 124:125 125:126 132:116 138:139 139:140; do
  phase=${pair#*:}
  G1_CONTROL=${pair%:*} python3 -B tools/jit/g1/ablate.py "$phase" "$out/recheck/$phase"
done
