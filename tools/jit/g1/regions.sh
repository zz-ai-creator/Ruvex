#!/usr/bin/env bash
# Each binary is immutable for one complete round.
set -euo pipefail
root=${1:?fresh evidence directory}
round=${2:?round 1..3}
[[ $round =~ ^[123]$ ]]
export G1_BINARY="$root/b$round" G1_TRACE=1
start=$((145+6*(round-1)))
end=$((start+5))
base=$((start-1))
if ((round==1));then base=140;fi
control=$base
run_pair() {
    G1_CONTROL="$1" python3 -B tools/jit/g1/ablate.py "$2" "$root/$3" "${4:-short}"
}
for ((i=start;i<=end;i++));do
    run_pair "$control" "$i" "$i"
    control=$i
done
run_pair "$base" "$end" "round-$round" paired
for ((i=start;i<=end;i++));do
    run_pair "$end" "$((200+i-145))" "remove-$i"
done
