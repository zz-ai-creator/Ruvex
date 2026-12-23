set -eu
base=target/work/test262
out=target/work/jit-$1
host=$PWD/target/j/$1
mkdir -p "$out"
export base out host
export RUVEX_JIT=$1 JIT_LOG=$PWD/$out/hits
seq 0 7 | xargs -P3 -n1 bash -c 'python3 -B tools/conformance/run.py "$base/tests.tar.gz" "$base/index/cases.jsonl" "$host" "$out/part-$0" --partition "$0" 8 >"$out/part-$0.log"; echo $? >"$out/part-$0.status"; test -s "$out/part-$0/summary.json"'
