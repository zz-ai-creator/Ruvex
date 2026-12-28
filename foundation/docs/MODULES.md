# Module boundaries and verification

[Component index](../README.md) · [Storage measurements](REUSE.md) · [Signed words](../types/bigint/README.md)

[Consumer contracts](CONSUMERS.md) track which Runtime library owns each
storage policy. The module check also rejects direct fallible reservations,
private pools and host recycling callbacks in type and operator code.

## Dependency direction

The directory table is relative to the Foundations workspace. Its lockfile and
package graph are independent of the engine workspace. Library code uses
safe Rust, `core` and `alloc`. The probes run on the host.

| Directory | Ownership | Allowed internal dependencies |
| --- | --- | --- |
| `runtime/` | Identity domains, memory budgets, sequences, cells, projections and indexes | Other runtime packages |
| `types/` | Values, numbers, integers, strings, arrays, objects, collections and typed views | Runtime and prerequisite types |
| `ops/` | Operators over multiple types, coercion and host hooks | Types and runtime |
| `benchmarks/` | Runtime, type and operator drivers, external C references | All lower layers |
| `tools/` | Workload generation, differential checks and graph verification | Host tools only |
| `docs/` | Contracts, reproduction instructions and results | No build dependencies |

The optional [kernel facade](../types/kernel/src/lib.rs) re-exports the original
module names for consumers that need several types together. Its integration
test covers escape ownership across stores. Only the multi-type probe depends
on the facade. Source modules belong to one crate. In particular,
[identity](../runtime/identity/src/lib.rs) is compiled once and shared by the
value and text stores. A scalar cannot be converted into an arbitrary handle.
The tagged representation reserves reference tags for existing local identities.
A rotating heap has no host ticket API. Its owner must remap all live references
together and may never apply a remap to external input.

The [signed integer library](../types/bigint/src/lib.rs) needs only memory.
The optional sign-and-magnitude control belongs to the
[comparison executable](../benchmarks/types/complement/src/main.rs).
Mixed operators continue to use the existing magnitude contract.
The two representations have different APIs.

## Working on one component

Run from this guide's directory with a populated offline Cargo cache. Select a
package explicitly. Use the library target for a portable build.

```sh
cargo build --offline --locked -p ruvex-array --lib
cargo test --offline --locked -p ruvex-object --features diagnostic-general
cargo tree --offline --locked -p ruvex-bigint --edges normal
python -B ../tools/modules.py
python -B ../tools/modules.py --test ruvex-storage ruvex-value
python -B ../tools/modules.py --test
python -B -m unittest discover -s ../tools
```

The [graph check](../tools/modules.py) reads Cargo metadata with optional
and test dependencies included. It rejects cycles, upward path dependencies,
use of the aggregate by implementation crates and literal source paths that
cross package boundaries. The test option invokes Cargo separately per
package, including integration and documentation tests. The multi-binary
probe also runs the embedded tests of its Cargo binary targets. Check every executable with
`cargo check --locked --offline --workspace --all-features --all-targets`.
Use the ordinary general build for timing.

## Replacing an implementation

* To substitute a package, keep its Cargo name, features and contract. Change
  the member path and matching dependency entry in the
  [workspace manifest](../Cargo.toml). Consumers inherit that path. Test
  both the replacement and its reverse dependencies. The reservation check
  can use amortized growth instead of exact growth, preserving bounds,
  error mapping and the original live prefix. Capacity may differ.
* For an operator, implement [NumberOp](../types/value/src/lib.rs) outside
  the storage crate. The [consumer test](../types/value/tests/operation.rs)
  exercises all three storage layouts, destination aliasing and failed writes.
  Selection is static. A new numeric operation requires no new dependency
  from value storage to the operator package.
* A layout supplies both a cell and a register type. Preserve invalidation,
  escape root accounting, failure atomicity and all numeric payload bits.
  Check these contracts with the relevant package tests and the aggregate
  escape recovery suite.

These are source-level substitutions. They require recompilation and do
not establish a binary plugin ABI.

## Split workspace measurements

Windows x86-64, Rust 1.95.0, locked offline dependencies, one Cargo job.
The control is the source tree immediately before the split, including
uncommitted library changes. All execution arms use `diagnostic-general`.
Results concern native components only. Timing is serial with shared host
activity, including intermittent background builds.

### Compilation

Median elapsed milliseconds over three alternating pairs, with a new target
directory per cold build. Build the dev libraries with `cargo build --lib`
for the same six roots on both sides (kernel, ops, text, table, identity and
memory). Warm repeats use the same targets. For the two edit steps, append a
public non-inlined integer function in a scratch copy of the corresponding
module, then rebuild the same roots. Check the rebuilt packages using
Cargo JSON artifact freshness. The isolated steps request only the smallest
package containing the edited type. The control requires the full kernel.

| Step | Before | Split | Change |
| --- | ---: | ---: | ---: |
| Clean library group | 6111.5 | 6838.7 | +11.9% |
| No changes | 90.7 | 102.0 | +12.5% |
| Object edit, group | 1629.2 | 569.9 | −65.0% |
| Array edit, group | 1459.0 | 211.5 | −85.5% |
| Object edit, isolated | 865.4 | 351.1 | −59.4% |
| Array edit, isolated | 550.0 | 175.6 | −68.1% |

The split adds Cargo scheduling work. Clean times overlap substantially
(5.82–7.83 s before, 5.66–7.22 s after). Object edits now rebuild object,
ops and the facade. Array edits rebuild only array and the facade. Previously
both edits rebuilt the kernel, text and ops. Timing excludes the separate
signed experiment and benchmark executables.

### Execution and memory

Use the same [driver](../benchmarks/runtime/substitution.rs) against both
release library sets, compiled with `rustc -O --edition=2024` and again with
`--cfg bulk`. Each arm has 30 cases with 524,288 elements per case and
24 fresh processes. Only column reading changes between the two drivers.
For [signed integers](../tools/signed_compare.py), use u64 words, 384 cases
per group and the same inputs in each paired round. Primary and holdout use
seeds 74461 and 391889, scale 3 and 12 and 10 rounds respectively. Stress
uses 64 live results, seed 74461, scale 2 and 8 rounds. Shuffle and reverse
the arm order, pin all children to the same logical processor and compare
checksums or signed results.

Times are medians of summed timed operations per process. Ratios are
medians of paired split/control samples, so they may differ from dividing
the displayed medians. Cycles cover the whole process. Peak working set
includes startup and allocator effects. The last column counts processes
where a build tool was present at launch.

| Group | Before ms | Split ms | Time ratio | Cycle ratio | Peak KiB before → split | Shared |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Scalar | 59.431 | 58.328 | 0.992 | 0.990 | 3972 → 4040 | 6/96 combined |
| Bulk | 52.959 | 53.039 | 1.001 | 0.999 | 4044 → 3908 | same sample |
| Integer primary | 112.159 | 111.704 | 1.003 | 1.004 | 3712 → 3746 | 2/36 |
| Integer holdout | 113.617 | 112.801 | 0.994 | 0.994 | 3736 → 3736 | 6/30 |
| Integer stress | 186.098 | 187.634 | 1.009 | 1.009 | 3850 → 3852 | 0/24 |

Across all nine width/layout combinations, object, array and column
headers and retained bytes matched exactly. Signed idle bytes matched
for every paired case. QuickJS-NG 0.18.0 integer medians were 221.013,
221.226 and 138.443 ms respectively. The 64-live-result workload remains
slower than the reference. Median per-case split/control ratios for
multiplication, division and remainder were 1.003, 1.002 and 1.003 in the
primary sample and 1.007, 1.006 and 1.004 under stress.

### Outliers

The bulk executable showed a 1.260 ratio for wide columns of length 1024,
also seen in a separate shared-load sample (1.265). An additional 24 paired
runs produced 1.033 for the same full executable, 1.035 with a non-inlined
copy boundary and 1.001 with only the wide layout instantiated. The
isolated wide read emitted identical assembly after symbol normalization.
The excess depends on the surrounding binary or run conditions. The exact
cause remains open. Packed array reads at length 1024 in the bulk executable
were 1.073 times the control, even though that driver switches only the
column operation. No input-specific path was added. Aggregate results do
not imply uniform gains.
