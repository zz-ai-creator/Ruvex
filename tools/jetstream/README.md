# BrowserBench JavaScript diagnostics

This is a Linux development harness, independent of the core and extension acceptance
gates. It exercises the complete **SunSpider group** of JetStream 2.2 and 3.0
(12 scripts each). The remaining groups are outside this diagnostic set. The original workload definitions
are in [2.2](https://browserbench.org/JetStream2.2/JetStreamDriver.js) and
[3.0](https://browserbench.org/JetStream3.0/JetStreamDriver.js). No Wasm, browser,
worker or DOM emulation is used. Downloaded files stay under ignored target/.
Never derive an official JetStream score from these records.

## Build from the repository root

Use the isolated toolchain and offline crate cache in docs/build.md. The four
existing adapter locks pin Boa 0.22.0, rquickjs-sys 0.15.0 (QuickJS-NG 0.18.0),
rusty_v8 158.1.0 and the local Ruvex checkout. Provide the matching V8 archive
and generated bindings via the rusty_v8 environment variables or the local
vendor layout in build.sh. Use a fresh target/work/five for a new baseline.
The setup step regenerates the ignored adapter workspace. It exposes the
quickjs-rs eval_source compile stage on a temporary copy of quickrs-core,
then calls the compiled script through Context::call. No VM changes are needed.

```sh
git clone https://github.com/zz-ai-creator/quickjs-rs.git target/work/five/rs
git -C target/work/five/rs checkout --detach 483313bba2f1dab55d95650384bb49404f6260b4
python -B tools/jetstream/setup.py
bash tools/jetstream/build.sh
bash tools/jetstream/slots.sh slots_before
cp target/work/five/bin/general target/work/five/bin/parent
export BENCH_CPU=2
python -B tools/jetstream/run.py once single --fetch
python -B tools/jetstream/run.py probe original
python -B tools/jetstream/run.py kernel baseline
python -B tools/jetstream/run.py array controls --engines general quickjs_ng
python -B tools/jetstream/report.py target/work/jet/baseline.jsonl
taskset -c "$BENCH_CPU" target/work/five/bin/slots_before
```

Choose an allowed logical CPU. Runs are serial. Each label creates a new JSONL
file and refuses to overwrite it. On a slower machine split the probe by
--engines to keep each invocation under five minutes. Each process gets at
most four seconds. For repeated modes a timeout includes warmup and all batches and does not
imply that the first iteration failed. The Ruvex adapter retains its original
1,000,000-unit resume budget and 65,536 frame setting. Paused, failed,
unsupported and timed-out records stay visible. Never average partial successes.

* once executes a single wrapped runIteration and records first execution
  time without warmup or subsequent evaluations. Use it for completion counts.
* probe wraps each pinned script in a function, constructs Benchmark, calls
  runIteration once per evaluation and checks for normal completion. Internal
  workload checks stay active. Isolation, random inputs, timing and driver
  globals differ from the browser. Treat this as a compatibility probe.
* kernel uses extracted MMulti/VMulti, NBodySystem and Base64 code with bounded
  deterministic inputs and numeric checks independently evaluated in Node.
  These are **derived workloads**. Matching sources across releases are not
  independent evidence. Reserve gravity and codec for transfer checks.
* array uses synthetic JS writes and reads at three sizes. The independent
  slots probe prints size, pattern, logical bytes charged per array and ns
  per private heap write. It excludes setup. Private writes also serve scratch
  records, sorting and JSON. Ordinary guest assignment has additional
  descriptor and prototype checks. Never infer application speed from slots.

Each engine/case/round gets a process. For repeated modes, the first evaluation and preparation
are separate. After 2n warmups, store seven batches of n evaluations (probe 1,
kernel 4, array 32), checking every result. Summaries use the median of batch
means in each process and the median across rounds. Source order is shuffled
per round and engine order rotated. Record the revision, platform, toolchain,
CPU affinity and binary hashes alongside results. Use the general build for
decisions and the default only for regression. For an experiment keep the
baseline binaries, then run the following on the same machine.

```sh
bash tools/jetstream/build.sh candidate
bash tools/jetstream/slots.sh slots_after
python -B tools/jetstream/run.py array paired --rounds 16 --engines parent candidate
python -B tools/jetstream/run.py kernel transfer --rounds 16 --engines parent candidate
```

For any 16-round two-engine pair, report.py also displays the median of
same-round second/first ratios and the number above parity. It flags
ratios above 1.05 with at least 12 slower pairs. Run offline checks with
`python -B tools/jetstream/test_report.py`.

This comparison does not replace the three isolated rvbench checks, fixed
hardware confirmation, semantic tests or full CI required by docs/build.md.

## Frozen diagnostic run

See [baseline.md](baseline.md) for coverage and the experiment log. Reproduce
the only common original workload from the first pass in independent processes.

```sh
python -B tools/jetstream/run.py once dna --rounds 6 --cases 2.2-regex-dna 3.0-regex-dna
python -B tools/jetstream/report.py target/work/jet/dna.jsonl
```

## Dispatch and budget attribution

Build the instrumented VM separately from the timed adapters. Source checks
and the wrapped JS body match run.py. First run the original configuration,
then change only the diagnostic task's wall clock binding.

```sh
bash tools/jetstream/build.sh profile
python -B tools/jetstream/profile.py pristine --restart
python -B tools/jetstream/profile.py clocked --clock --restart
python -B tools/jetstream/compare_profiles.py target/work/jet/pristine.jsonl target/work/jet/clocked.jsonl
```

Each JSONL row includes first-run dispatch counts by opcode, fuel, heap
allocation count, cumulative requested bytes, peak logical bytes, collections
and the integer work balance. The work balance also covers regular expression
operations. With --restart, only completed tasks are restarted once. The
diagnostic records the carried balance and second outcome. A paused task is
never resumed. --clock explicitly supplies UTC milliseconds from the host.
Neither option changes the timed adapters or the engine's default bindings.

## M1 controls

Before changing source, build the general and instrumented adapters and preserve
the original binaries and counters. After rebuilding the candidate, run serially.

```sh
# Before
cp target/work/five/bin/general target/work/five/bin/parent
python -B tools/jetstream/profile.py before_change --restart
# After
bash tools/jetstream/build.sh candidate
bash tools/jetstream/build.sh profile
python -B tools/jetstream/profile.py after_change --restart
python -B tools/jetstream/compare_costs.py target/work/jet/before_change.jsonl target/work/jet/after_change.jsonl
python -B tools/jetstream/run.py dispatch dispatch_pair --rounds 16 --engines parent candidate
python -B tools/jetstream/report.py target/work/jet/dispatch_pair.jsonl
```

The dispatch controls share one object write per loop. Only the expression
that feeds the checksum changes. Compare like cases across builds. Allocation
counts cover the task heap, excluding temporary vectors in the host allocator.
Check all changed outcomes, budgets and dispatch counts before interpreting timing.

### Mixed write controls

Run the six additional write controls separately from the BrowserBench inputs.
These cover three-element push, push.call, interleaved insertion, and indexed
versus method-based writes of numbers and objects. Each script verifies the
sum of 120 values. Use 12 calls per batch and keep all 16 rounds.

```sh
python -B tools/jetstream/run.py mixed mixed_pair --rounds 16 --engines parent candidate
python -B tools/jetstream/report.py target/work/jet/mixed_pair.jsonl
```

### Numeric versus precomputed text keys

```sh
python -B tools/jetstream/run.py keys keys_baseline --rounds 16 --engines general
python -B tools/jetstream/report.py target/work/jet/keys_baseline.jsonl
```

These synthetic controls build both key tables and the same initial receiver
in every script. Each pair selects one table, then repeats insertion on fresh
arrays, overwrites on the original array, or reads seven times. The checksum
includes the final receiver. Compare within an operation only. Setup, key-table
reads and checksum time are included. Differences reflect the whole key path,
including string handling, and cannot be attributed to formatting alone.

### Isolated numeric key costs

```sh
bash tools/jetstream/keys.sh key_cost
taskset -c 2 target/work/five/bin/key_cost >target/work/jet/key_cost.tsv
```

This independent Rust control links the value crate selected by the
diagnostic-general adapter. It checks UTF-16 output and numeric round trips
before timing. One warmup and 16 rotating trials cover 65,536 keys per row.
Compare medians within each input family. Times include the loop and
optimization barriers. They are independent measurements and do not add up.

* `lower_exp` writes the unsigned scientific notation to a Decimal buffer.
  It omits ECMAScript layout and midpoint handling.
* `render` calls the complete Decimal renderer.
* `reuse` and `allocate` widen precomputed ASCII digits to UTF-16 with a
  retained buffer or a fresh fallible reservation per key.
* `combined` renders and widens with fresh storage. It excludes property
  resolution, VM dispatch and guest heap accounting.
