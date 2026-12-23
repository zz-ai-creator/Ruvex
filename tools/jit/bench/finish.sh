set -eu
base=target/work/test262
out=target/work/jit-$1
host=$PWD/target/j/$1
export RUVEX_JIT=$1 JIT_LOG=$PWD/$out/hits
folders=()
for i in {0..7};do
 d=$out/part-$i
 test -s "$d/summary.json"
 if grep -Eq '"(timeout|unrun)": [1-9]' "$d/summary.json";then
 if [ ! -f "$out/retry-$i/summary.json" ];then
 python3 -B tools/conformance/retry.py "$base/tests.tar.gz" "$base/index/cases.jsonl" "$host" "$d" "$out/retry-$i" || test -f "$out/retry-$i/summary.json"
 fi
 d=$out/retry-$i
 fi
 folders+=("$d")
done
if [ ! -f "$out/merged/summary.json" ];then
python3 -B tools/conformance/merge.py "$base/index/cases.jsonl" "$out/merged" "${folders[@]}" || test -f "$out/merged/summary.json"
fi
python3 -B tools/conformance/compare.py target/work/jit-off/merged "$out/merged" >"$out/compare.json"
head -c 600 "$out/compare.json"
