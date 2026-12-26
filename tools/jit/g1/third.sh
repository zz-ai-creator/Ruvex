#!/usr/bin/env bash
# Development only. Validation and formal evaluation are separate.
set -euo pipefail
root=${1:?fresh target path}
round=${2:?round number}
case "$round" in
1) base=162; end=168;;
2) base=168; end=174;;
3) base=174; end=177;;
*) exit 2;;
esac
export G1_BINARY="$root/b$round" G1_TRACE=1 G1_SHORT=1
pair(){
  G1_CONTROL="$1" python3 -B tools/jit/g1/ablate.py "$2" "$root/$3" "${4:-short}"
}
for ((n=base+1;n<=end;n++));do pair $((n-1)) "$n" "$n"; done
pair "$base" "$end" "round-$round" paired
for ((n=base+1;n<=end;n++));do pair "$end" $((n+59)) "remove-$n"; done
if ((round==1)); then
    for n in 237 238 239;do pair 168 "$n" "bridge-$n"; done
fi
if ((round==3)); then
    pair 177 178 178
    pair 162 178 candidate paired
fi
