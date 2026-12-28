# Performance measurement architecture

[Execution benchmarks](performance.md) · [Optimization policy](evaluation.md#core-optimization-policy)

## Evidence and boundaries

The reference revision is `4ba76cba06ac20e2f945ef619101a218a70b713d`. An earlier result with no verifiable build provenance remains historical. A revision alone does not identify a binary.

The operation suite is immutable. A manifest binds the ordered case IDs, JavaScript bytes, answers, controls and trip counts. Each independent trial rotates adapter order within a case. A sample is the median of seven batches after warmup. Ratios pair matching trials before taking the median. Never pool process timings across workers or mix persistent and isolated execution. Preserve cold initialization, compilation, first execution and warm execution separately when measured. Missing metrics remain unavailable.

The local evidence store accepts complete verified matrices. Identical evidence must not count as another run. Separate input identity, build provenance, machine eligibility and measurement identity. Historical imports cannot authorize skips. Export only a projection with fixed suite IDs, engine roles, numeric scores and counts. No raw ledgers, adapter paths, environment strings or private fixtures belong in reports for distribution.

## Scheduling contract

Keep serial execution until topology and calibration are verified. Allocate disjoint physical core groups and bandwidth tokens. Keep all engines for a case on one worker. Reject a parallel calibration if the paired ratio moves by more than 3%, dispersion exceeds 5%, or outliers exceed 10%. Unstable, near-tied, memory-sensitive and tail measurements need exclusive confirmation. Every batch including warmup stays below five minutes. CI partitions whole cases by historical cost and checks exact membership before aggregation. A failed shard cannot supply a partial acceptance result.

Smoke, Quick and Compare diagnose changes. Full and Audit require at least 16 paired trials. Only independent, eligible measurements can advance a per-reference pass streak. Three consecutive passes permit reuse in incremental runs. Changes to inputs, dependencies, toolchain, configuration, hardware or protocol invalidate reuse. Unknown impact, scheduled full checks and releases force fresh execution. Rotate a deterministic 5% sample of reusable cases. Keep correctness gates independent.

## Attribution

Separate native storage, bytecode, primitive operations, built-ins, combinations, workloads, general benchmarks and application validation. Preserve the general, mixed and holdout populations independently. Diagnose dependencies with controls, size sweeps, counters and ablations. Instrumented binaries are excluded from release rankings. Prioritize lost correctness, confirmed regressions, memory growth and complexity changes before scoring potential savings.

## Local calibration

Run `python tools/op_calibrate.py target/benchmarks/fresh RUVEX NG BOA V8` with four distinct release adapters produced by `tools/op_build.py`. Each executable requires its matching build receipt. The output directory must be new. Unsupported affinity or fewer than four confirmed physical cores preclude this probe.

One pinned core per case runs all engines in rotation. Four blocks of four trials reverse the concurrency sequence in the middle two blocks. Each group synchronizes at a barrier. A group must overlap in time. Speedup compares sums of group wall spans, including child startup and warmup but excluding pool setup and result aggregation. Each of twelve case/reference comparisons must pass. Drift measures the change in the median paired ratio. Dispersion is the median absolute relative deviation from that median. A sample farther than 15% from its own median is an outlier. Both serial and concurrent samples must meet the dispersion and outlier limits. Select the fastest passing configuration or retain serial execution. These probes cover only the specified cases and never grant ranking or skip credits.

The scheduler can also propose a mix of serial cases and intact concurrent groups. It minimizes the sum of measured group spans while requiring every member and every reference to pass. It never recombines members of different groups. A fresh 16-round control reverses the phase order and independently checks each proposed group. Missing data, drift, excess dispersion, outliers or no speedup disqualify that group. A proposal alone cannot authorize concurrency.

## Incremental operation selection

Use `python tools/op_incremental.py quick RUVEX NG BOA V8 --reference quickjs-ng` to preview selection. Replace the four placeholders with release adapter paths. Add `--execute` to measure. The full, audit, scheduled, release, final and unknown-impact modes always run all four adapters and every case. Diagnostic modes run Ruvex with one reference in 1, 4 or 8 rounds for smoke, quick or compare. The operation history is local to the ignored benchmark directory.

Only fresh complete sessions can contribute to the three-result window. Imported summaries, repeated run IDs and duplicate timing matrices cannot increase it. The candidate build fingerprint conservatively covers the whole engine. Changing that fingerprint invalidates every case. Changes to a reference adapter invalidate that comparison. Environment and measurement code changes also invalidate results. Select unknown mode when impact is unclear.

Controls and near ties always run. Ratios above 0.90 remain near ties even after three wins. Results at or below 0.75 expire after seven days, other reusable results after one day. Round up the rotating 5% sample. A diagnostic loss forces fresh observations before reuse. Selection and measured ratios are separate files. No skipped timing enters the current measurement.

## Scheduling sensitivity

Use `python tools/op_affinity.py target/affinity-run RUVEX V8 --reference v8 --cpu CORE --cases number-add string-code string-length array-stack object-read function-call` with a physical core ID from `tools/op_topology.py`. The same binaries and scripts run with the original mask and with one logical processor in alternating two-trial blocks, 16 trials per mode. Report both modes separately. Pinning can change a runtime's auxiliary thread behavior. These diagnostic comparisons cannot replace the default scheduling baseline or authorize reuse.

## Resident screening

Rebuild all four release adapters after regenerating their manifests. Run
`python tools/test_op_resident.py RUVEX NG BOA V8` to check global isolation and process recycling.
Use `python tools/op_resident.py target/resident-screen RUVEX NG BOA V8 --trials 4 --recycle 64`
for diagnostic runs. Optional `--cases` limits the fixed public workloads. Requests are serial.
Each process creates new script state per request, including a fresh isolate for V8.
The transport uses a little-endian byte count and expected binary64 value followed by UTF-8.
A zero byte count requests shutdown. Each script request is limited to one MiB.

Startup and request wall times are separate from the seven warm samples. Completion follows
state disposal. A timeout or incorrect result aborts the screening batch. The diagnostic
ledger has a separate protocol and filename. Never merge it into isolated performance history.
