# Reproduce G1

Use Linux x86-64 from the repository root. Follow [AGENTS.md](../../../AGENTS.md)
for isolated Cargo homes and temporary directories. All generated output
belongs under ignored target directories. See the [admission rules](../../../docs/jit-next.md).
Use fresh output directories per run. Keep the benchmark alone on its CPU.

## Inputs

- The frozen input file [suite.json](suite.json) pins 6 Boa scripts, 4 compute
  programs, 3 application programs, 3 independent holdouts and 4 variants.
  Use Boa scripts from ddee16f3b89804868534d71e4fe734c065d2456f.
  Only use the explicit initialization switch to version a new suite before
  measurements. Never replace a failed item. Do not tune using holdouts.
- The reference adapters are the previously built Linux drivers
  target/j/boa22 and target/j/qjs. Their SHA-256 values are checked by
  measure.py. Driver sources are tools/jit/bench/boa.rs and quick.c in
  revision 8f6184d8dfb9edca3ea4639fd402e5ac0ca0a8d0. They call the compiled
  main function using Boa 0.22.0 release and QuickJS-NG 0.18.0 respectively.
  The pinned binary hashes identify this run. A different toolchain or
  adapter requires separate verification and a new recorded baseline.
- Use the complete inventory in target/work/test262 from the repository's
  pinned [conformance inputs](../../conformance/pin.json).
  The isolated Cargo lock requires the cached Cranelift 0.130.2 dependencies.

## Build and run

```sh
m=tools/jit/native/Cargo.toml
cargo fmt --manifest-path "$m" --check
cargo clippy --manifest-path "$m" --offline --locked --all-targets -- -D warnings
cargo test --manifest-path "$m" --offline --locked --test native
cargo test --manifest-path "$m" --offline --locked --test native --release
python3 -B tools/jit/g1/freeze.py target/boa/benches/scripts target/g1/cases
bash tools/jit/g1/build.sh
cargo build --offline --locked --release --manifest-path tools/conformance/host/Cargo.toml
cp "$CARGO_TARGET_DIR/release/ruvex-conformance" target/g1/off
cargo build --manifest-path "$m" --release --offline --locked --bin g1-conformance
cp "$CARGO_TARGET_DIR/release/g1-conformance" target/g1/final
bash tools/jit/g1/test262.sh target/g1/off off
bash tools/jit/g1/test262.sh target/g1/final final
python3 -B tools/jit/g1/compare.py target/work/g1-off/merged target/work/g1-final/merged target/g1/off target/g1/final >target/g1/compare.json
python3 -B tools/jit/g1/measure.py target/g1/sample
python3 -B tools/jit/g1/summarize.py target/g1/sample
```

The conformance script retries unfinished partitions under the same driver,
then checks the disjoint union against the entire inventory. Always inspect
the comparison exit code, including new faults on existing failures.
Optional native telemetry is per execution attempt, keyed by source digest.
Retries or split shards can duplicate attempts. Never use that log to
compute the G1 coverage gate. Worker agents remain interpreted.

## Measurement

The same Ruvex source harness runs historical 4ba76cb, current portable,
native-enabled with no compiler installed, and native-enabled with a fresh
per-task compiler. Each process preserves its realm and compiled main
function across task restarts. The Ruvex timing includes its common
bytecode trampoline. The external adapters call main directly. All use
two warmups and seven measured invocations. Freeze the Ruvex cache at
the end of warmup and reject a change in compilation time during sampling.

Rotate the six processes for each of five interleaved groups. Within a
case use the median inside each group, then the median of paired ratios.
Aggregate case ratios by equal-weight geometric mean. Ratios above one
for speed indicate faster native execution. CPU and RSS are JIT divided by
current portable. RSS peaks are sampled after calls. Sizes are stripped
driver binaries, including harnesses and embedded runtimes. Strings are
checked by length and undefined by completion tag, so separate correctness
tests remain necessary. For each case report VM-confirmed native steps,
all paid guest steps, machine code entries, deopts, OSR transfers, mapped
code bytes, compile time and break-even calls. Neither a cold miss nor an
unsupported instruction counts as an entered deopt. Missing data blocks G1.

## Development rounds 97–114

Follow the isolated environment and inputs above. Keep the reference
drivers and the interpreter from the frozen baseline in target/j and
target/g1 respectively. The focused differential expects target/g1/off
(the interpreter conformance driver). Use a fresh output root.

```sh
for end in 102 108 114; do
  bash tools/jit/g1/round.sh "$end" target/work/jit-development || break
done
```

Each invocation checks static policy, Debug and Release tests, the pinned
control-flow and arithmetic Test262 subset (1,272 modes, hot threshold one),
six three-group paired experiments and one five-group comparison. Stop to
review experimental evidence before advancing. The aggregate CSV is rebuilt
from sample ledgers by review.py, which rejects missing cells, unexpected
results, budget differences and inconsistent totals. Independent semantic
review is mandatory. No development command grants G1.

The development driver takes G1_PHASE only when G1_ENABLE is set. 96 is the
control. 97 and 98 are separate diagnostic modes versus 96. 99 also compares
against 96. Subsequent comparisons use adjacent cumulative settings. 105
switches from straight-line predecoded reads to a control-flow bank. Phase
numbers select compiler capabilities at installation only. No input program
can select one. The regular installer leaves the experiments off.

Short comparisons rotate off/before/after on both Boa basic cases, four
compute scripts and four variants. Round comparisons include all six Boa
cases, three applications, four compute scripts, four variants, the pinned
plain interpreter and both external engines. Holdouts are reserved for G1.
Use raw.jsonl for per-call counters and env.json for executable hashes and
sizes. Ratios in summary.json are control divided by candidate, including
CPU and RSS. RSS in development.csv is candidate divided by control. Time
includes VM/JIT handoff and any enabled diagnostic instrumentation. The
original string-length and undefined-result checks are limited. Use the
separate VM differential tests to validate semantics.

## Second G1 assessment

Keep the original frozen files, history and external drivers. Build the
portable conformance driver with the command above and the portable benchmark
using the plain build in build.sh. Copy them to target/g2/off and
target/g2/plain-bench. Use fresh evidence directories for the remaining
commands. In particular, never substitute the historical native-bench.

The second candidate is selected at build time. Both executables use
install_evaluation with phase 140 and threshold 128. Regular builds still use
the original installer. Formal scripts clear the diagnostic phase selectors.
The development runs use explicit phase selectors and a separate code cache
per process. To reproduce all five screening rounds on the current sources,
build the ordinary release g1-bench and run the following commands first.

```sh
for i in 1 2 3 4 5; do
  bash tools/jit/g1/develop.sh target/g2 "$i" || break
done
python3 -B tools/jit/g1/second.py target/g2 --development
```

These three-group comparisons and five-group round checks use two Boa basic
cases, four compute cases and four variants. Development baselines use the
previous setting in the reviewed order, including 114 as the initial control.
Only the final run opens the independent holdouts. The driver hashes in the
original ledgers reflect incremental builds. Replaying the same settings on
the final build may give different numbers.

```sh
m=tools/jit/native/Cargo.toml
cargo build --locked --offline --release --manifest-path "$m" --features g1-second --bins
cp "$CARGO_TARGET_DIR/release/g1-bench" target/g2/native-bench
cp "$CARGO_TARGET_DIR/release/g1-conformance" target/g2/on
cargo test --locked --offline --manifest-path "$m" --features g1-second --test native
cargo test --locked --offline --release --manifest-path "$m" --features g1-second --test native
cargo clippy --locked --offline --manifest-path "$m" --features g1-second --all-targets -- -D warnings
bash tools/jit/g1/test262.sh target/g2/off g2-off
bash tools/jit/g1/test262.sh target/g2/on g2-on
python3 -B tools/jit/g1/compare.py target/work/g1-g2-off/merged target/work/g1-g2-on/merged target/g2/off target/g2/on >target/g2/compare.json
python3 -B tools/jit/g1/measure.py target/g2/formal --second
python3 -B tools/jit/g1/summarize.py target/g2/formal
bash tools/jit/g1/recheck.sh target/g2
python3 -B tools/jit/g1/second.py target/g2
```

second.py verifies evidence integrity and emits gates.json. A valid record
can report failed gates. It cannot grant admission. The review must also
inspect source changes, cache bounds, exceptional exits and independent tests.
Helpers, ordinary dispatch and interpreted call/return steps do not count
toward native coverage. The candidate never uses a runtime type profile.

## Development phases 145–162

Use a fresh ignored directory, the locked offline toolchain and the pinned
sources in target/g1/cases. Each round uses a single immutable binary for
all of its modes. To repeat the design with current sources, use the same
fresh build for b1, bfix, b2 and b3. Historical per-round drivers and their
digests are retained with the local experiment. Do not mix runs.

```bash
out=target/g3-repeat
mkdir "$out"
cargo build --offline --locked --release --manifest-path tools/jit/native/Cargo.toml --features g1-second --bin g1-bench
for name in b1 bfix b2 b3; do cp "$CARGO_TARGET_DIR/release/g1-bench" "$out/$name"; done
bash tools/jit/g1/regions.sh "$out" 1
export G1_TRACE=1 G1_BINARY="$out/bfix"
G1_CONTROL=146 python3 -B tools/jit/g1/ablate.py 147 "$out/fix147"
G1_CONTROL=150 python3 -B tools/jit/g1/ablate.py 203 "$out/fix203"
G1_CONTROL=140 python3 -B tools/jit/g1/ablate.py 150 "$out/fix150" paired
bash tools/jit/g1/regions.sh "$out" 2
bash tools/jit/g1/regions.sh "$out" 3
python3 -B tools/jit/g1/region_profile.py "$out"
G1_BINARY="$out/b3" G1_CONTROL=140 python3 -B tools/jit/g1/ablate.py 162 "$out/total" paired
python3 -B tools/jit/g1/regions.py "$out" 3
```

Pass IDs 200–217 remove one option from the corresponding six-pass round
endpoint. Removal can disable dependent optimizations or be masked by later
ones. 218–221 enable diagnostic clocks on 140, 150, 156, 162 respectively.
The first two diagnostic columns are total VM attempt times for misses and
hits. The next four report backend lookup, preparation, execution and
commit (including copying), followed by backend miss time. These intervals
overlap. Clock costs are included. Freeze time covers entry indexing and
VM contract preparation and is separate from backend compile_ns.
Only VM-confirmed steps enter coverage. Short development comparisons cannot
grant G1 admission.

### Third evaluation (163–180)

Use the pinned suite, history and external drivers above. Start with a fresh
target/g4 and set CARGO_TARGET_DIR to an absolute build directory. Keep the
Test262 archive and index under target/work/test262. Populate references.json
from the previously frozen history, boa and quick hashes, before measuring.
Build plain-bench as above with the current driver and no JIT. Build the
conformance host from tools/conformance/host and copy ruvex-conformance to
target/g4/off. Use release, locked and offline builds throughout.

```bash
d=target/g4
m=tools/jit/native/Cargo.toml
python3 -B - <<'PY'
import json
drivers=json.load(open('target/g2/formal/environment.json'))['drivers']
with open('target/g4/references.json','x') as f:
    json.dump({k:drivers[k]['sha256'] for k in ('history','boa','quick')},f)
PY
cargo build --release --locked --offline --manifest-path "$m" --features g1-second --bin g1-bench
for i in 1 2; do
  cp "$CARGO_TARGET_DIR/release/g1-bench" "$d/b$i"
  bash tools/jit/g1/third.sh "$d" "$i"
done
cargo build --release --locked --offline --manifest-path "$m" --features g1-third --bins
cp "$CARGO_TARGET_DIR/release/g1-bench" "$d/b3"
cp "$d/b3" "$d/native-bench"
cp "$CARGO_TARGET_DIR/release/g1-conformance" "$d/on"
bash tools/jit/g1/third.sh "$d" 3
cargo build --release --locked --offline --manifest-path "$m" --features g1-sweep --bin g1-bench
cp "$CARGO_TARGET_DIR/release/g1-bench" "$d/sweep-bench"
bash tools/jit/g1/sweep.sh "$d"
python3 -B tools/jit/g1/third.py "$d" 3 --sweep
for mode in off on; do
  G1_JOBS=2 bash tools/jit/g1/test262.sh "$d/$mode" "g4-$mode"
done
python3 -B tools/jit/g1/compare.py target/work/g1-g4-off/merged target/work/g1-g4-on/merged "$d/off" "$d/on" >"$d/compare.json" || test "$?" = 1
python3 -B tools/jit/g1/measure.py "$d/formal" --third
python3 -B tools/jit/g1/summarize.py "$d/formal"
python3 -B tools/jit/g1/third.py "$d" 3 --formal
```

Run each round at its source snapshot for the original build identities.
Rebuilding all three on the final tree retests the configurations with the
latest fixes. Development runs use two warmups, three timed executions and
three groups (five for round pairs and the final candidate pair). The
separate sweep build reuses numeric IDs, so never substitute it for b3.
The 59 removals use compute and variant inputs only. Overlapping features
and prerequisite removals can hide or combine effects. Inspect gates.json
separately from successful evidence verification.
