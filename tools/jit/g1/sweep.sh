#!/usr/bin/env bash
# Separate diagnostic build, never accepted as the G1 candidate.
set -euo pipefail
root=${1:?directory}
export G1_TRACE=1 G1_SHORT=1 G1_SWEEP=1 G1_BINARY="$root/sweep-bench"
order=(133 134 115 120 127 128 121 122 123 124 125 126 129 130 131 132 116 117 118 119 135 136 137 138 139 140 {145..177})
for i in "${!order[@]}";do
    n=${order[i]}
    if ((n<=140));then base=140
    elif ((n<=162));then base=162
    elif ((n<=168));then base=168
    elif ((n<=174));then base=174
    else base=177;fi
    id=$((179+i))
    if ((id==237));then id=240;fi
    G1_CONTROL=$base python3 -B tools/jit/g1/ablate.py "$id" "$root/sweep/$n"
done
