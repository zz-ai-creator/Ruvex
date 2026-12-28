# Plain Object

[Foundations](../README.md) · [Source](../types/object/src/plain.rs) · [Controls](../benchmarks/types/read_layers.rs) · [Runner](../tools/plain_object.py)

## Scope and design

Use this candidate for stable own data properties and contiguous scans.
Keep Direct available for frequent deletion and reinsertion. The comparison
covers non-index string and symbol keys. Array indices, accessor calls,
proxies, prototypes and VM dispatch are outside this component.

* Each object owns a contiguous Sequence `StdVec` of cells. Its length also
  bounds its visible prefix of the shared keys. The store grows one ordered
  name vector and its existing Runtime position index. Rows with different
  insertion orders detach. Distinct private rows do not intern their layouts.
* `get` and `set` require no persistent state. `read_at` and `write_at`
  accept a caller-owned 8-byte position on x64. A hit needs a live receiver,
  an in-range slot and an exact match with the current key. Values are always
  read from the receiver. Writes check the current flags even on a hit.
  A change can preserve the predicted position without preserving the value.
* A validated hit is O(1). Index probes have expected O(1) cost and O(n)
  collision worst case. Append is amortized O(1) with ordinary hashing.
  Growth, first divergence and ordered deletion can cost O(n). Shared tail
  deletion only shortens the receiver. Other deletions compact the columns.
  The first middle deletion skips the removed key while building one index.
* Private flags are allocated through the last modified position.
  Untouched trailing properties use ordinary data defaults. Enumeration
  can scan insertion order, list strings before symbols, or filter for
  enumerable strings. Non-configurable and read-only fields reject invalid
  changes. Tests cover invalid handles, same-ordinal reuse, deletion, symbols,
  escape exhaustion, limits and order across Wide, Mixed and Packed storage.

## Layer costs

The frozen [minimal object](SIMPLE_READ.md) owns a fixed boxed value slice.
Its original checked Packed read is the cached control. A second driver
selection enables its existing linear search with the same Packed values
and checked receivers. All rows use 128 objects. The first two timing
columns are ns/read at width 16, first property. Hold is an irregular
127-property trace with eight layouts, 19-read runs and 53-read key periods.
Bytes count retained storage at width 16, excluding the site. CPU cycles
cover the entire cached ten-case process in millions.

| Layer | Off | IC | Hold off | Hold IC | B | IC M cycles |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| P0 Fixed | 2.91 | 2.94 | 25.77 | 5.22 | 21,632 | 237.10 |
| P1 StdVec | 2.54 | 2.83 | 28.06 | 5.41 | 45,056 | 237.61 |
| P1 Inline 2 | 2.62 | 2.78 | 29.08 | 5.63 | 47,104 | 237.27 |
| P1 Inline 4 | 2.39 | 2.80 | 28.49 | 5.43 | 48,128 | 232.86 |
| P2 Shared | 2.56 | 2.84 | 24.93 | 5.15 | 21,856 | 232.30 |
| P3 Index | 3.31 | 2.94 | 3.42 | 3.17 | 21,888 | 226.52 |
| P4 Growth | 4.33 | 2.99 | 4.90 | 3.67 | 21,664 | 245.29 |
| P5 Ordered | 4.47 | 3.17 | 5.03 | 4.17 | 21,664 | 252.17 |
| P6 Flags | 4.48 | 3.16 | 5.09 | 4.31 | 21,664 | 252.79 |

The 2-slot and 4-slot sequences reduce retained bytes for two properties
(16,384 and 17,408 B against 18,432 B). The larger header persists after
spilling. Prefer StdVec here. Sharing names saved 23,200 B at width 16.
Adding the index cost 32 B and reduced irregular uncached lookup from 24.93
to 3.42 ns. Linear search has a first-key advantage in the stable case.
Read-only controls know the complete layout set before timing. The mutable
store starts empty and only shares the initial path. At eight layouts and
width 127 it retains 289,792 B against 146,816 B for the preindexed control.

In this ten-case read-only comparison, cached time grew from 19.37 ms for
the fixed control to 21.38 ms with all capabilities. Process cycles grew
from 237.1 M to 252.8 M. The cost includes compiler layout effects. Attribute
checks run on writes, not on ordinary reads. Compare changes to the same
driver within a matrix. The separate access matrix uses a different order.

## Access comparison

| Path | 16 | Rotate | Alternate | Overwrite | Edit | Total ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Plain | 4.46 | 4.41 | 4.52 | 6.66 | 6.21 | 37.73 |
| Plain IC | 3.19 | 3.17 | 5.50 | 5.41 | 8.41 | 34.31 |
| Direct | 4.17 | 4.17 | 4.69 | 7.76 | 4.50 | 37.28 |
| Direct IC | 11.17 | 11.15 | 11.38 | 6.78 | 11.87 | 80.92 |
| Shape | 12.20 | 12.26 | 12.24 | 7.91 | 16.03 | 88.11 |
| Shape IC | 12.23 | 12.34 | 13.75 | 4.61 | 17.61 | 88.36 |
| Direct IC both inline | 3.54 | 3.53 | 4.55 | 6.77 | 4.29 | 34.67 |
| Shape IC both inline | 4.62 | 4.68 | 7.38 | 4.76 | 12.75 | 43.78 |
| QuickJS-NG | 3.75 | 3.69 | 3.65 | 3.76 | 6.01 | 30.73 |
| QuickJS-NG + adapter | 2.55 | 2.56 | 6.84 | 2.51 | 8.59 | 33.09 |
| Frozen Direct | 15.69 | 15.64 | 15.46 | 7.71 | 15.87 | 107.35 |
| Frozen Direct IC | 11.24 | 11.09 | 11.60 | 6.76 | 11.58 | 80.37 |
| Frozen Shape | 12.23 | 12.18 | 12.24 | 8.11 | 16.04 | 88.37 |
| Frozen Shape IC | 11.96 | 12.09 | 13.86 | 4.84 | 17.70 | 88.64 |

Read times are ns per operation. Rotate changes the key every 1,024 reads.
Alternate changes layout every read. Overwrite writes an existing property.
Edit rotates the key every 31 steps and deletes then reinserts the requested
property every 127 steps. That column is mean cost per trace step including
reads. It does not measure an isolated deletion. Total sums 14 timed cases
per trial in milliseconds before taking the median.

At widths 2, 4, 16 and 127, Plain with a position took 3.12, 3.24, 3.19 and
3.17 ns. At width 16 the 12 batch means spanned 3.01–4.22 ns, with 11 at
or below 4 ns. A shorter four-pair run gave 3.58 ns at width 16. The target
applies to medians under stable hits. There is no per-read latency bound.
The site saves about 28% at width 16. It loses time on alternating layouts,
changing keys and frequent edits. Keep it opt-in.

The first cold read misses. At width 16, 524,287 of 524,288 stable reads
hit. Rotation gives 99.90%. On alternating layouts Plain, Shape and the C
adapter have zero hits. Direct only predicts the shared prefix and keeps
that prediction while private rows miss, reaching 50%. With ten-read runs
the other three reach 90%. In the irregular trace Plain reaches 93.04%,
Direct 11.62%, Shape and the adapter 92.95%. Hits were counted separately
and checked against a schedule model for all traces without edits.

The original driver, the common inlined read wrapper and a second control
forcing both wrapper and library read entry inline give very different
results for unchanged stores. Generated code in an early Plain build had
an out-of-line tagged return on each read. Allowing both layers to inline
removed most of that overhead. Compare the last control when assessing
layout. Direct and Shape library sources are unchanged. The double-inline
control only changes read entry annotations. Its write timings measure
ordinary code layout variation.

## Process and storage costs

| Path | CPU ms | M cycles | Peak MiB | B at width 16 | Edit B | Site B |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Plain | 171.88 | 384.72 | 15.52 | 21,664 | 52,384 | 0 |
| Plain IC | 171.88 | 372.18 | 15.54 | 21,664 | 52,384 | 8 |
| Direct | 164.06 | 385.28 | 15.84 | 27,808 | 27,808 | 0 |
| Direct IC | 250.00 | 587.68 | 15.87 | 27,808 | 27,808 | 8 |
| Shape | 281.25 | 622.50 | 17.08 | 39,768 | 40,000 | 0 |
| Shape IC | 265.62 | 615.69 | 17.05 | 39,768 | 40,000 | 32 |
| Direct IC both inline | 156.25 | 369.30 | 15.85 | 27,808 | 27,808 | 8 |
| Shape IC both inline | 187.50 | 418.26 | 17.08 | 39,768 | 40,000 | 32 |
| QuickJS-NG | 171.88 | 393.39 | 17.12 | 48,464 | 127,204 | 0 |
| QuickJS-NG + adapter | 187.50 | 407.54 | 16.89 | 48,464 | 127,204 | 24 |
| Frozen Direct | 312.50 | 705.02 | 15.85 | 27,808 | 27,808 | 0 |
| Frozen Direct IC | 250.00 | 583.51 | 15.89 | 27,808 | 27,808 | 8 |
| Frozen Shape | 273.44 | 623.97 | 17.05 | 39,768 | 40,000 | 0 |
| Frozen Shape IC | 265.62 | 624.53 | 17.04 | 39,768 | 40,000 | 32 |

CPU time, cycles and peak working set are process metrics for the 14-case
matrix, including trace construction, warmup, hit counting and verification.
CPU time has coarse resolution. The trace contributes to peak memory.
Retained bytes are an estimate for the 128 receivers using Rust capacity
and C object, property and distinct shape sizes. They exclude common input
names, runtime globals, stack and allocator overhead. Edit bytes here
use one fixed key with reinsertion every 64 steps. The C site footprint
includes the cursor. Two layouts cost Plain 37,024 B, Direct 65,184 B,
Shape 41,680 B and QuickJS-NG 48,800 B at width 16.

## Activated mutation and enumeration costs

The [lifecycle probe](../benchmarks/types/own_lifecycle.rs) grows empty
objects, removes a middle name and restores it at the end, scans all entries
32 times including atom lookup, then hides the restored property from
enumeration. It checks matching scan digests and enumerable counts. Each
cell is the median of eight process medians over 32 measured batches of
128 objects after one warmup. Build and scan use ns per field. Edit and
flags use ns per receiver. The three byte columns are retained capacities
after each mutation stage. Small byte differences between drivers reflect separate heap and limit configurations.

| Store | Width | Build | First edit | Scan | Flags | Built B | Edited B | Flagged B |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Plain | 2 | 61.23 | 267.58 | 2.50 | 60.94 | 7,188 | 19,988 | 20,756 |
| Direct | 2 | 9.38 | 15.62 | 6.51 | 147.07 | 11,284 | 11,284 | 27,028 |
| Plain | 16 | 21.63 | 290.04 | 1.54 | 80.27 | 21,664 | 52,384 | 58,528 |
| Direct | 16 | 12.88 | 15.62 | 4.52 | 180.08 | 27,808 | 27,808 | 46,240 |
| Plain | 127 | 9.95 | 732.62 | 1.44 | 226.17 | 137,464 | 310,520 | 359,288 |
| Direct | 127 | 11.79 | 15.82 | 4.31 | 234.38 | 143,608 | 143,608 | 183,544 |

Building the private index once reduced first edit from 329.88, 357.62
and 916.02 ns to 267.58, 290.04 and 732.62 ns with unchanged retained
bytes. The remaining cost of copying metadata and compacting columns is
large. Direct can restore a known name without copying the layout. Plain
scans faster after the edit and costs more to build at small widths.
This comparison covers two stores with equivalent descriptor operations.

## Complexity and reproduction

Source counts exclude blank lines, standalone line comments and trailing
unit-test modules. The sequential snapshots for growth, ordered deletion
and flags have 202, 247 and 323 lines. The final Plain module has 332,
Direct 665 and the object root plus Shape site 998. The root also defines
shared facilities. Plain reuses the existing key, descriptor, flags, index,
heap and cell APIs. The original minimal read driver has 158 lines including
measurement code. QuickJS-NG's own lookup helper spans 23 lines including
its signature and comment, and the C comparison harness has 118 lines.
These are different scopes. The C helper alone does not implement object
mutation or memory management.

Use the [native build instructions](ACCESS_SITES.md#complexity-and-reproduction)
for `access_sites` plus `--bin own_lifecycle`. The reference is QuickJS-NG
0.18.0 with native own numeric data access. Its one-way cache is an external
benchmark adapter. It validates shape, key, position and flags. Rust checks
a generational receiver and decodes Mixed storage. C starts with a receiver
pointer. Each side uses the same numeric data and operation order.

Run on one logical processor in release with `diagnostic-general`.
Use `python -B foundation/tools/plain_object.py OUTPUT --pairs 6 --steps 524288`
and run `own_lifecycle` eight times. The optional `--snapshots` adds the
frozen read driver (baseline), growable store (bridge), deletion and scans
(ordered), and two-layer inlining control (fair). The first two mutable
snapshots run on read-only traces only. The current-only matrix rebuilds
without historical executables.

The reported Windows x64 results use six shuffled pairs with reverse order
and one held-out seed. Only the second pass is timed. All timed reads enter
a rolling digest. Every trace checks final values, including writes, against
the other implementations. The workload uses finite fractional numbers.
Reported times include trace selection and digest computation. They do not
predict whole-script, mixed-type or VM throughput.
