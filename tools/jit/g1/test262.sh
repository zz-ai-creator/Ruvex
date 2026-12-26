#!/usr/bin/env bash
# Execute from the repository root with a freshly built driver per configuration.
set -eu
unset G1_TEST_PHASE
host=$(realpath "$1")
if [[ "$2" == g4-on ]]; then
    test "$("$host" --g1-candidate)" = 178
fi
base=target/work/test262
out=target/work/g1-"$2"
mkdir "$out"
export host base out
seq 0 7 | xargs -n1 -P"${G1_JOBS:-4}" bash -ec '
  export G1_NATIVE_LOG="$out/steps-$0"
  python3 -B tools/conformance/run.py "$base/tests.tar.gz" "$base/index/cases.jsonl" "$host" "$out/part-$0" --partition "$0" 8 >"$out/part-$0.log" || test -s "$out/part-$0/summary.json"'
parts=()
for i in {0..7};do
 d=$out/part-$i
 if grep -Eq '"(timeout|unrun)": [1-9]' "$d/summary.json";then
 G1_NATIVE_LOG="$out/retry-steps-$i" python3 -B tools/conformance/retry.py "$base/tests.tar.gz" "$base/index/cases.jsonl" "$host" "$d" "$out/retry-$i" || test -f "$out/retry-$i/summary.json"
 d=$out/retry-$i
 fi
 parts+=("$d")
done
python3 -B tools/conformance/merge.py "$base/index/cases.jsonl" "$out/merged" "${parts[@]}" || test -s "$out/merged/summary.json"
