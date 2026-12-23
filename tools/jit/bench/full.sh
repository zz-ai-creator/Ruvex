set -eu
cd target/j
test ! -e raw.jsonl
for group in basic/closure basic/call basic/nested closures intl json properties prototypes strings v8-benches/crypto v8-benches/delta v8-benches/earley v8-benches/navier v8-benches/ray v8-benches/regexp v8-benches/rich v8-benches/splay; do
 echo "$group"
 taskset -c 1 python3 -B ../../tools/jit/bench/run.py "$group" >>raw.jsonl
done
python3 -B ../../tools/jit/bench/stats.py >summary.txt
cat summary.txt
