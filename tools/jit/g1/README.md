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
