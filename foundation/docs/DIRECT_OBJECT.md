# Direct Object

This page records the original per-receiver design. See [shared names and ordered slot reuse](DIRECT_ORDER.md) for the current implementation.

[Object code](../types/object/src/direct.rs) · [Tests](../types/object/tests/direct.rs) · [Probe](../benchmarks/types/direct.rs) · [Protocol](MEASUREMENTS.md)

**Keep Direct opt-in.** It simplifies independent objects and reduces the cost of
some small, one-off reads. Adaptive remains the default recommendation for
shared layouts, repeated traversal and growth. Mixed missed both the 5% time
and cycle budgets against Adaptive. The comparisons below cover data storage
only. They do not measure JS execution.

## Storage and semantics

- The existing Shape, Flexible, Dictionary and Adaptive stores are unchanged.
  Direct uses their name, borrowed field and limit contracts. It owns no shared
  descriptor graph, transitions, prepared projection or side table of edits.
- Each row keeps full name identity, three data attributes and the cell together
  in an ordered Sequence InlineVec. Two entries fit inline by default.
  A checked fields or edit borrow fixes the receiver until the borrow ends.
  refs lends slots without decoding them. entries decodes on demand.
- Linear search covers up to eight entries before promotion. Larger rows
  index one-based positions in a Sequence StdVec with linear probing.
  Search continues past a removed key. Reuse its bucket on a miss and append
  the new pair at the end. Lookup is expected constant time once indexed.
  Collisions, rehashing, shrinking and compaction can take linear time.
- Unindexed deletion moves the suffix. Indexed deletion releases the value
  and leaves a hole. Compact in order at one quarter dead and retire a small
  index at four or fewer live pairs. At one quarter of spilled capacity,
  stage a smaller row before releasing the removed root. Failed reservations
  may change capacity but cannot publish a new property.
- The caller supplies canonical non-index names and validates the registry
  when requesting a payload. Preserve owner, generation and atom/symbol family.
  A recyclable heap checks live identity. A table requires permanent names.
  Stored order, enumerable strings and string-then-symbol own keys have
  separate APIs. Read-only writes fail and non-configurable keys resist deletion.
  This is a data-property subset without accessors, index classification,
  prototype dispatch or observable conversions.

## One pass, Mixed cells

Each row below is a median over 12 launches. Durations sum the same 34
width and stride cases inside each launch. Phase medians need not add up.
Direct won 14 case totals against Adaptive and 26 against QuickJS-NG.
It won zero of the 34 scan comparisons against QuickJS-NG.

| Metric | Frozen Adaptive | Direct | QuickJS-NG |
| --- | ---: | ---: | ---: |
| Six timed phases, ms | 67.40 | 75.08 | 89.46 |
| Process cycles, millions | 214.01 | 232.19 | 255.50 |
| Process CPU, ms | 93.75 | 109.38 | 109.38 |
| Peak working set, MiB | 7.67 | 10.97 | 12.18 |
| Peak commit, MiB | 5.35 | 10.40 | 10.02 |
| Mean retained bytes per receiver | 9,853.82 | 17,804.71 | 18,055.06 |
| Build, µs | 5,569.55 | 13,508.20 | 15,875.20 |
| First delete and reinsert, µs | 99.10 | 1,907.60 | 204.60 |
| Second, µs | 94.65 | 129.35 | 186.15 |
| Remaining 511, µs | 55,543.40 | 51,765.60 | 68,133.05 |
| Scan, µs | 1,177.45 | 1,716.20 | 769.65 |
| Scan at width 1, µs | 1.50 | 1.20 | 0.70 |
| Scan at widths 1–4, µs | 8.40 | 8.50 | 4.10 |
| Point reads, µs | 4,883.85 | 5,858.00 | 4,573.55 |

CPU and memory peaks include initialization, untimed checksums and teardown.
Process CPU time has coarse resolution. Retention averages the per-case
post-edit allocation estimates equally. Rust includes row storage, spilled
pairs and indexes. C counts shape buckets, descriptors and property arrays,
excluding receiver headers. Neither includes the atom registry in this
estimate. Compare process peaks separately.

A full ordered buffer can grow immediately after a deletion. At width 4,096
and stride 7,919, the first reinsert across 32 receivers took 638.95 µs in
Direct, 1.05 µs in Adaptive and 3.20 µs in QuickJS-NG. Reserving space for the
entire index load range cut the sum of first edits from 1.75 to 0.09 ms in
a separate six-launch screen. It also increased total time from 73.96 to
94.30 ms and the 96-step peak from 2.14 to 5.39 ms. Keep independent growth.

## Other workloads

| Timed totals, ms | Frozen Adaptive | Direct | QuickJS-NG |
| --- | ---: | ---: | ---: |
| 32 scan passes | 100.96 | 121.85 | 112.96 |
| Shared and divergent layouts | 12.47 | 12.71 | 12.32 |
| Growth through 33 | 5.10 | 12.63 | 12.56 |
| Growth through 96 | 11.01 | 38.28 | 44.11 |
| Shuffled lengths | 5.13 | 13.08 | 14.36 |
| Varied reads | 68.82 | 81.31 | 91.60 |
| Scattered misses | 71.95 | 82.43 | 91.14 |
| Shuffled length holdout | 5.15 | 13.42 | 14.33 |
| One pass, Wide | 68.36 | 74.27 | 89.46 |
| One pass, Packed | 68.04 | 74.74 | 89.46 |

Growth includes setup in totals. Peaks below exclude setup and measure
a batch of 4,096 receivers adding one field each. P99 uses nearest rank
across all timed steps and both strides. Peak is the median of per-launch
maxima. The worst observed batch is sensitive to scheduling.

| Step latency, µs | Frozen Adaptive | Direct | QuickJS-NG |
| --- | ---: | ---: | ---: |
| 33 steps, peak | 685.25 | 1,121.85 | 1,563.70 |
| 33 steps, P99 | 688.00 | 1,117.20 | 1,524.90 |
| 33 steps, worst observed | 769.90 | 1,290.60 | 1,817.10 |
| 33 steps, most common peak step | 33 | 33 | 29 |
| 96 steps, peak | 1,208.60 | 2,294.05 | 4,799.70 |
| 96 steps, P99 | 897.40 | 2,131.00 | 4,275.60 |
| 96 steps, worst observed | 1,574.40 | 2,458.00 | 5,327.10 |
| 96 steps, most common peak step | 65 | 86 | 95 |

The sharing matrix has 256 receivers with 1, 2, 4 or 256 layout groups,
0, 1 or 16 replacements and 2 to 64 initial fields. Direct spent 7.69 ms
on subsequent construction against 4.77 ms in Adaptive, then 2.69 ms
against 4.46 ms on replacements. Mean retained bytes were 797 and 579.
Shared descriptors still have a use. Keep sharing in Adaptive instead of
adding a second storage mode inside Direct.

## Representation choices

Six launches per inline setting, Mixed. The default trades inline space
against spilling. No setting wins every workload.

| Inline pairs | Split total, ms | Shuffled lengths, ms | Mean bytes per shuffled batch |
| ---: | ---: | ---: | ---: |
| 0 | 100.14 | 14.57 | 1,450,048 |
| 1 | 73.30 | 14.31 | 1,450,112 |
| 2 | 73.21 | 13.08 | 1,455,616 |
| 4 | 72.44 | 11.96 | 1,510,400 |

An independent search crossover screen at 4, 8 and 16 pairs traded
point lookup time for construction time. Keep eight as a compromise.
Eight paired launches with permanent atoms lowered Direct scan time
from 1.69 to 1.34 ms. Total time moved from 74.78 to 75.44 ms.
The main comparison retains recyclable atoms.

A separate point-read diagnostic sums the numeric fields of 512 receivers
in insertion order. Each width runs 1 + floor(512 / width) passes.
These are median ns per field over ten launches, excluding construction.
Reacquiring resolves a receiver for every key. Holding borrows it once
per receiver per pass. Neither stores a slot offset.

| Width | Adaptive reacquire | Direct reacquire | Adaptive held | Direct held |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 4.80 | 2.98 | 5.29 | 2.98 |
| 4 | 4.26 | 3.26 | 2.87 | 2.67 |
| 16 | 3.96 | 3.37 | 2.77 | 2.85 |
| 64 | 3.90 | 3.09 | 2.40 | 2.46 |
| 127 | 3.96 | 3.25 | 2.35 | 2.55 |

## Size and source scope

| Metric | Frozen Adaptive | Direct | QuickJS-NG |
| --- | ---: | ---: | ---: |
| PE SizeOfCode, bytes | 347,136 | 235,008 | 774,144 |
| Nonblank source lines excluding comments | 1,066 | 423 | 277 |
| Control keywords | 90 | 35 | 39 |

PE code covers complete linked probes including runtime support. The C
executable links QuickJS-NG. Source counts cover flexible.rs plus adaptive.rs
before test modules, direct.rs, and six C helpers (find_own_property,
add_shape_property, resize_properties, compact_properties, delete_property,
js_shape_prepare_update). Counts exclude shared Rust support and other C
dependencies. Keywords count if, for, while, loop, match and switch.
The scopes differ in functionality. Neither metric measures a hot loop alone.

## Reproduction

Use release mode, diagnostic-general, rustc 1.95.0 on Windows x64 and
QuickJS-NG 0.18.0 built with MSVC /O2. Build the flexible probe with
FIELD_INLINE=4 and FIELD_BRANCHES=4 and no profile feature (Balanced).
Build direct with FIELD_INLINE=2. Set FIELD_DIRECT_PASSES=1 for both
builds and use a matching one-pass C driver. Repeat with 32 for the
multi-pass comparison. Run each Rust binary with arguments
`1015916 589 --split-delete mixed` and the C control with
`1015916 --split-delete`. The atom base must match the C registry.

Use the [same workload](../benchmarks/types/field_driver.rs) and checksum
for each arm. No call-site IC or precomputed scan. C reads JSAtom tokens
directly and Rust checks the registry when resolving a name. C prepares
private shapes for ordinary objects. This measures the corresponding
operations, with different internal representations and safety costs.

Use one CPU affinity, shuffle launch order and reverse it for the paired run.
Advance the seed by 137132 per pair. Use initial seeds 1015916 for main,
repeat and growth, 1371736 for holdouts, 1365343 for inline sizes and
1051390 for permanent atoms and extended growth. Run ten launches for
repeat, growth, shuffled lengths and sharing, eight for held-out workloads
and permanent atoms, six for extended growth and inline sizes. Compare all
result digests before aggregating. Host load is shared. Short single-width
timings approach timer resolution.
