# Direct and retained field access

[Measurement options](MEASUREMENTS.md#separating-traversal-costs) · [Previous receiver layout](RECEIVER_LAYOUT.md)

## Choosing a lifetime

* Use `try_for_each_field` for a single visit. The ordinary `scan`
  view remains two references (16 B on x86-64) and needs no allocation.
  Receivers retain their original key descriptors, inline or spilled
  value cells, edit records and order logs.
* Use `borrow_fields(&ids, max_fields)` for repeated visits to the same
  immutable receivers when seeking through the order log repeatedly
  costs more than constructing the batch. It stores a full key and
  a direct reference to the corresponding encoded cell, in insertion
  order. A shared borrow of the store protects the addresses and
  escape roots. No raw pointers or per-site inline caches are needed.
* Use `bind_atoms` if all keys are atoms and the registry can also be
  borrowed until the last pass. The `borrow_fields` API accepts
  symbols and permits independent registry updates. The consumer must
  check identity when requesting a payload. A reused atom slot cannot
  silently replace a saved identity.

The borrowed batch reuses the existing bounded projection and slot
iterator. A preflight count checks the receiver and property limits
before allocation, counting repeated IDs separately. Empty receivers
are preserved. Preparation costs O(receivers + scanned storage),
including tombstones. Each subsequent traversal takes O(receivers +
live fields) with O(1) addressing per field. Each pair costs 16 B on
x86-64. Nonuniform batches also store a length per receiver. Releasing
a batch permits edits again. A visitor error ends that pass only.

The direct visitor and receiver storage retain their original
implementation. A shared loop for short moves and indexed logs increased
static instruction count and slowed the full Mixed sweep in both
directions. Outlining the indexed walk increased its scan time on wide
objects. Several saved-span prototypes traded a small-object gain for a
slower full traversal. The retained batch instead uses the existing
ordered field projection. The same consumer walks row and field views.
No runtime choice depends on a property count or benchmark input.

## Measurement protocol

Serial Windows x86-64 release measurements used one logical CPU and
shared background load. Rust 1.95.0 used `diagnostic-general`, Balanced,
four inline cells and four shared continuations. QuickJS-NG 0.18.0
used MSVC /O2. Both sides ran native object operations without bytecode
or call-site inline caches. Both consumed the same keys and numeric
values and produced matching ordered digests. The native adapter reads
stored atom IDs. Rust checks the receiver at borrowing time and looks
up each key in the live registry at consumption time.

Single passes use the same [driver](DIRECT_ACCESS.md#method) on both
Rust versions. Paired launches reverse process order, holding the seed
constant within each pair. The primary sample sums the two strides at
each width, with 128 receivers per stride for widths one through four.
The complete matrix contains 34 width and stride pairs. One traversal
follows correctness checks and does not imply cold memory. Ratios use
medians of paired observations, which can differ from ratios of medians.

CPU time, cycles and peak working set cover the whole process, including
setup and result checks. Total time sums construction, two initial edits,
subsequent edits, scanning and lookups. CPU accounting has coarse
granularity. Per-receiver retained bytes are equal-weight means across
cases, excluding registry and receiver-list storage. The C estimate
excludes object headers.

## Single visits

| Single pass | Width one µs | Small µs | All µs | Total ms | CPU ms | M cycles | Peak MiB | Retained B |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Frozen Mixed | 2.10 | 10.90 | 1496.05 | 75.42 | 109.38 | 248.05 | 7.66 | 9854 |
| Updated Mixed | 2.15 | 11.05 | 1498.10 | 74.92 | 109.38 | 242.79 | 7.66 | 9854 |
| Frozen Packed | 2.00 | 11.05 | 1472.60 | 75.88 | 109.38 | 246.15 | 7.66 | 9854 |
| Updated Packed | 2.00 | 10.80 | 1491.40 | 75.31 | 109.38 | 241.21 | 7.66 | 9854 |
| Frozen Wide | 1.70 | 9.55 | 1365.65 | 77.42 | 109.38 | 249.11 | 8.36 | 14328 |
| Updated Wide | 1.70 | 9.35 | 1362.00 | 75.94 | 109.38 | 245.34 | 8.36 | 14328 |
| QuickJS-NG | 0.70 | 4.30 | 882.40 | 98.32 | 125.00 | 283.58 | 12.18 | 18055 |

There were 16 forward launches, ten with reversed width and stride
order and ten interleaved launches with 2,048 receivers and varied edit
histories. Intervals are descriptive 95% bootstrap ranges from 1,600
resamples of complete seed pairs. The regular registry can release
individual names. The append-only table has a different lifetime.

| Mixed | Small | All scans | Total | Cycles | Small ratio interval |
| --- | ---: | ---: | ---: | ---: | ---: |
| Forward mutable | 0.0% | +0.4% | +0.5% | -0.9% | 0.932–1.038 |
| Forward append-only | -11.8% | -0.3% | +0.2% | +0.5% | 0.790–1.022 |
| Reverse mutable | +1.9% | -1.4% | -0.5% | -0.2% | 0.902–1.061 |
| Reverse append-only | -9.0% | +1.6% | -0.2% | -0.6% | 0.828–0.976 |
| Interleaved mutable | +0.9% | +1.4% | +0.7% | +1.0% | 0.983–1.034 |
| Interleaved append-only | -3.8% | -3.1% | 0.0% | -0.5% | 0.954–0.985 |

The unchanged direct path shows no reliable improvement for small
Mixed receivers with mutable atoms. They still cost about 2.6 times
the native scan. Code generation and shared load can move the measurements
in either direction. The table results do not establish a change to
atom lookup. No registry implementation changed.

## Retained view lifetimes

Twelve launches per arm used 32 visits. The suffix gives the number
of passes per setup. The timer includes creation and destruction.
The original and updated row views use `FIELD_PREPARE_SCAN=rows`.
The new interface uses `FIELD_PREPARE_SCAN=fields`, with the same
`FIELD_SCAN_REBUILD=fresh` and `FIELD_SCAN_PASSES`. The native control
visits its ordinary shape directly. Extra KiB is the maximum auxiliary
storage in the matrix, not total memory or storage per receiver.

| Mixed, 32 visits | Width one µs | Small µs | All ms | Total ms | CPU ms | M cycles | Peak MiB | Max extra KiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Frozen direct | 37.85 | 246.60 | 36.78 | 101.82 | 125.00 | 295.31 | 7.68 | 0 |
| Updated direct | 38.90 | 246.95 | 36.47 | 102.75 | 125.00 | 300.12 | 7.67 | 0 |
| Frozen rows / 1 | 51.10 | 307.25 | 37.64 | 103.38 | 140.62 | 300.21 | 7.63 | 2 |
| Updated rows / 1 | 56.15 | 315.05 | 38.90 | 105.31 | 140.62 | 305.73 | 7.62 | 2 |
| Borrowed fields / 1 | 196.65 | 1025.90 | 149.04 | 214.69 | 250.00 | 557.70 | 9.74 | 2048 |
| Frozen rows / 4 | 39.35 | 257.35 | 37.24 | 102.70 | 125.00 | 302.17 | 7.64 | 2 |
| Updated rows / 4 | 44.30 | 269.00 | 38.92 | 105.33 | 140.62 | 304.91 | 7.62 | 2 |
| Borrowed fields / 4 | 69.95 | 399.65 | 66.67 | 132.31 | 156.25 | 372.06 | 9.73 | 2048 |
| Frozen rows / 32 | 35.45 | 242.35 | 37.34 | 103.25 | 125.00 | 304.08 | 7.63 | 2 |
| Updated rows / 32 | 39.65 | 251.30 | 38.71 | 105.15 | 140.62 | 308.57 | 7.62 | 2 |
| Borrowed fields / 32 | 31.50 | 210.45 | 37.23 | 102.68 | 125.00 | 299.18 | 9.73 | 2048 |
| QuickJS-NG | 13.60 | 107.70 | 24.00 | 112.76 | 125.00 | 310.48 | 12.18 | 0 |

With one preparation per 32 passes, the paired small-scan time fell
12.1% for Mixed, 11.0% for Packed and 24.5% for Wide versus frozen
row views. Across all widths, Mixed fell 0.1%, Packed rose 1.3% and
Wide fell 11.9%. The existing two-reference view remains appropriate
for short sessions. Rebuilding a field batch every four passes or
more often was expensive. The separate direct and saved receiver
controls above include any changes in driver code generation.

## Isolating setup and replay

A separate Rust-only experiment shuffled 2,048 receivers with widths
zero through seven, inline and spilled cells and private edits. After
eight warmup passes, 256 setups and 256 replays were timed separately.
Results are medians of 16 launches in ns per receiver. Row setup
reuses preallocated view storage. Each field setup acquires its own
projection. A replay still resolves the live atom, decodes the cell
and folds the result. These numbers do not include a native analogue
of creating a Rust borrow.

| Shuffled | Setup ns | Replay ns | Auxiliary KiB |
| --- | ---: | ---: | ---: |
| Mixed Frozen rows | 1.29 | 14.71 | 32 |
| Mixed Updated rows | 1.27 | 14.33 | 32 |
| Mixed Borrowed fields | 73.47 | 7.49 | 128 |
| Packed Frozen rows | 1.31 | 15.04 | 32 |
| Packed Updated rows | 1.32 | 15.22 | 32 |
| Packed Borrowed fields | 74.03 | 7.73 | 128 |
| Wide Frozen rows | 1.19 | 12.54 | 32 |
| Wide Updated rows | 1.18 | 12.38 | 32 |
| Wide Borrowed fields | 69.93 | 6.58 | 128 |

This experiment isolates why setup frequency matters. Mixed replay
alone is about 49% cheaper, while preparing a batch takes substantially
longer. Width, fragmentation, prior edits and reuse all affect the
tradeoff. There is no fixed automatic crossover.

## Longer reuse

A supplemental run increased only the pass allowance and the traversal
loop to 128 in private adapters. It kept the same production libraries,
digests, setup and teardown. The regular driver still runs 32 passes.
Ten launches per arm used fresh seeds. Compare within this series.
The 128-pass drivers were compiled separately with optimized Rust and
MSVC /O2. The reference emitted four C4098 warnings in upstream string
release helpers and completed all comparisons.

| 128 visits | Small µs | All ms | Total ms | CPU ms | M cycles | Peak MiB | Max extra KiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Mixed frozen rows | 896.05 | 149.19 | 212.70 | 250.00 | 555.41 | 7.71 | 2 |
| Mixed updated rows | 901.35 | 142.05 | 205.53 | 234.38 | 545.79 | 7.71 | 2 |
| Mixed borrowed fields | 649.20 | 132.80 | 196.05 | 234.38 | 521.35 | 9.69 | 2048 |
| Packed frozen rows | 901.20 | 149.14 | 212.42 | 250.00 | 551.44 | 7.71 | 2 |
| Packed updated rows | 904.30 | 141.35 | 204.83 | 234.38 | 531.28 | 7.71 | 2 |
| Packed borrowed fields | 636.70 | 133.24 | 197.17 | 226.56 | 515.05 | 9.68 | 2048 |
| Wide frozen rows | 801.00 | 136.15 | 199.54 | 234.38 | 517.52 | 8.86 | 2 |
| Wide updated rows | 780.55 | 135.05 | 198.56 | 234.38 | 516.24 | 8.86 | 2 |
| Wide borrowed fields | 528.25 | 110.82 | 174.49 | 203.12 | 460.84 | 10.86 | 2048 |
| QuickJS-NG | 410.40 | 93.57 | 179.86 | 203.12 | 462.34 | 12.19 | 0 |

Versus frozen receiver views, paired small-scan time fell by 28.3%
for Mixed, 29.1% for Packed and 34.2% for Wide. All-width scan time
fell by 11.1%, 10.2% and 18.7%, respectively. Mixed process cycles
fell by 6.1% and total time by 7.9%. Relative to the updated receiver
view, borrowing individual fields also reduced Mixed small-scan time
and the full scan median. The native reference remains faster at
scanning. The extra storage depends on the number of fields, so
pass an explicit budget when choosing this interface.

## Code and verification

The production object modules grew from 1,903 to 1,911 nonblank lines,
excluding full-line comments and trailing test modules. The simple count
of control-flow keywords stayed at 171. The native digest alone measures
14 lines and three keywords. It excludes storage, lookup, shape mutation
and memory management, so it cannot be compared with a complete module.

With the same one-pass adapter, PE code sections measured 349,696 B
on both Rust builds and 774,144 B in the native probe. With the extra
batch mode the 32-pass Rust executable grew from 351,232 to 357,888 B.
This includes the harness. Both checked Rust visitors measured 1,071
static instructions, 25 call sites, 151 conditional jumps and zero
integer divides. Construction remained at 20 static instructions.
These counts include error blocks. No division rewrite was warranted.

Tests cover symbols, deleted and reused names, duplicate receivers,
limits, escaped numbers, replay after early exit and agreement with
an independent insertion-order model. The comparison is confined to
the Foundation object store. It does not measure VM or language
conformance performance.
