# Direct Object with shared names

[Implementation](../types/object/src/direct.rs) · [Tests](../types/object/tests/direct.rs) · [Workload](../benchmarks/types/field_driver.rs) · [Original design](DIRECT_OBJECT.md)

**Use Direct when receivers share a creation order and often restore names.**
Keep Adaptive available for divergent layouts and growth. Direct remains an
opt-in component. These results cover own data properties only.

## Layout and cost

A store keeps a single append-only name sequence and position index. A row
borrows a prefix by length and owns its cells. The shared budget is the
smaller of shape_keys and properties. Zero selects private names. The
sequence lasts until the store becomes empty. No transition graph, shape
IDs, call-site IC or prepared view is required.

- A checked `fields` or `edit` borrow resolves the receiver once. Point lookup
  uses the shared index followed, if needed, by a private suffix index.
  Full identity includes owner, generation and name family.
- Deletion hides the shared name and releases its value. Restoring the same
  name before divergence reuses its cell and appends its position to the
  logical order. A short edit log promotes to indexed order as edits accumulate.
- A divergent key or a descriptor change allocates private state on demand.
  New keys reuse vacant cells. A hidden prefix key stays hidden if its cell
  is reused. Only non-default attributes need flag storage.
- Indexed lookups are expected constant time. Scans visit ordered storage,
  including skipped positions. Promotion, rehashing and rebuilding at low
  occupancy can take linear time. Shrinking stages survivors before releasing
  the removed value. Shared names can outlive individual rows.

## One scan per receiver

Medians over 12 launches per arm. Each launch sums 34 cases at 17 widths
from 1 to 4,096 and strides 1 and 7,919. The six phases have separate
medians. Mixed uses packed cells. QuickJS-NG uses its native representation.

| Mixed workload | Frozen Direct | New Direct | Adaptive | QuickJS-NG |
| --- | ---: | ---: | ---: | ---: |
| Six phases, ms | 72.78 | 58.79 | 66.05 | 86.65 |
| Process cycles, millions | 224.72 | 195.55 | 208.25 | 247.50 |
| Process CPU, ms | 93.75 | 78.12 | 93.75 | 109.38 |
| Peak working set, MiB | 10.88 | 7.28 | 7.67 | 12.39 |
| Peak commit, MiB | 10.21 | 4.99 | 5.34 | 10.18 |
| Mean retained bytes per receiver | 17,804.71 | 9,004.35 | 9,853.82 | 18,055.06 |
| Build, µs | 12,746.55 | 6,925.90 | 5,258.75 | 14,632.80 |
| First delete and restore, µs | 1,691.15 | 76.25 | 97.95 | 200.85 |
| Second, µs | 122.00 | 77.20 | 92.85 | 194.55 |
| Remaining 511, µs | 50,664.80 | 45,313.80 | 54,706.15 | 66,497.55 |
| Scan, µs | 1,662.05 | 1,165.40 | 1,154.80 | 759.45 |
| Scan at width 1, µs | 1.20 | 1.45 | 1.40 | 0.60 |
| Scan at widths 1–4, µs | 8.50 | 8.15 | 8.25 | 4.00 |
| Point reads, µs | 5,677.70 | 5,214.40 | 4,802.30 | 4,444.40 |

Direct improved the primary totals and cycles against both Rust controls.
All 12 paired Mixed launches improved elapsed time (16–20%) and cycles
(12–14%) over the original. Width-one scan time increased in all 12.
Direct beat the original in 20 of 34 case totals, Adaptive in 28 and QuickJS-NG
in 34. Against QuickJS-NG it won zero scans and five point reads. The total
is dominated by repeated edits. The width-one scan regressed against the
original, and these short timings approach clock resolution.

For 32 receivers at width 4,096 and stride 7,919, the first restore took
554.95 µs originally and 0.80 µs with slot reuse. The original could grow
a full pair buffer even when a deletion had just freed a slot.

## Different names and growth

| Workload | Frozen Direct | New Direct | Adaptive | QuickJS-NG |
| --- | ---: | ---: | ---: | ---: |
| Wide, ms | 71.51 | 55.92 | 66.61 | 86.65 |
| Packed, ms | 72.91 | 58.71 | 66.10 | 86.65 |
| 32 scans, six phases, ms | 118.09 | 91.34 | 98.28 | 110.08 |
| 32 scans alone, µs | 47,110.20 | 33,430.40 | 33,820.15 | 23,688.35 |
| Sharing, ms | 13.05 | 12.52 | 12.35 | 12.60 |
| Sharing, million cycles | 54.07 | 57.01 | 54.59 | 53.84 |
| Replacement with new names, µs | 2,660.65 | 4,137.25 | 4,467.20 | 2,587.25 |
| Sharing, mean retained bytes | 797.33 | 710.23 | 578.94 | 894.67 |
| 33 steps, ms | 11.92 | 5.07 | 4.96 | 12.01 |
| Shuffled lengths, ms | 12.83 | 5.62 | 4.94 | 13.94 |
| 96 steps, ms | 30.03 | 12.07 | 9.60 | 36.50 |
| 96 steps, million cycles | 334.48 | 328.00 | 266.30 | 243.49 |
| Shuffled holdout, ms | 13.10 | 5.68 | 4.99 | 13.88 |
| Scattered misses, ms | 81.30 | 64.21 | 72.54 | 89.84 |
| Varied reads, ms | 78.27 | 59.93 | 67.12 | 89.08 |
| New names per receiver = 1, edits only, µs | 694.50 | 275.35 | 317.65 | 168.70 |
| New names per receiver = 16, edits only, µs | 1,968.50 | 3,860.50 | 4,158.50 | 2,414.00 |
| Median maximum step, µs | 1,854.60 | 950.10 | 912.05 | 3,923.30 |
| Step p99, µs | 1,699.70 | 830.70 | 818.90 | 3,452.60 |
| Worst observed step, µs | 2,075.90 | 1,057.10 | 1,147.30 | 4,080.00 |

The last three rows cover synchronized batches of 4,096 receivers over
96 steps, excluding setup. The p99 is the nearest rank across all 576
batches per arm. It does not estimate individual write latency.

Sharing covers 48 combinations of width, divergence and edits. Changing
names costs 55.5% more than before. A private suffix and its vacancy state
may be created on the first new key. The single replacement improved 60%,
but the 16-replacement group regressed 96%. The latter includes sustained
order maintenance and suffix updates. Faster construction offsets this in
elapsed time but process cycles rise 5.4%, above a 5% tolerance. The
extended growth test also uses more process cycles than QuickJS-NG despite
shorter timed writes. Process metrics include untimed work.

## Independent controls


Eight separate Mixed launches per variant used independent build directories.
The private-only control sets the shared key limit to zero. The second
control routes restored names through the private suffix. These controls
change the representation as well as the allocation pattern.

| Metric | Private only | Without direct restoration | New Direct |
| --- | ---: | ---: | ---: |
| Six phases, ms | 80.98 | 82.52 | 59.78 |
| First restore, µs | 157.15 | 447.70 | 77.55 |
| Remaining 511, µs | 54,381.30 | 63,683.45 | 46,047.55 |
| Mean retained bytes | 21,584.00 | 12,896.59 | 9,004.35 |
| New-name edits, µs | 2,068.95 | 4,229.90 | 4,151.45 |
| Shuffled lengths, ms | 20.91 | 5.98 | 5.81 |

Both sharing and direct restoration contribute to the overall reduction.
Private-only storage makes repeated new-name edits cheaper, but increases
retained memory and the cost of constructing rows with common prefixes.
The differences are not additive.

## Code scope and reproduction

| Code measure | Frozen Direct | New Direct | Adaptive | QuickJS-NG |
| --- | ---: | ---: | ---: | ---: |
| Nonblank production lines without comments | 423 | 600 | 1,066 | 277 |
| Control keywords | 35 | 53 | 90 | 39 |
| Linked probe code, bytes | 235,008 | 273,408 | 347,136 | 774,144 |

Counting if, for, while, loop, match and switch gives a rough complexity
indicator. The Rust scope covers direct.rs or flexible.rs plus adaptive.rs,
excluding shared utilities. The C scope covers find_own_property,
add_shape_property, resize_properties, compact_properties, delete_property
and js_shape_prepare_update. The scopes differ. PE code size includes the
whole probe, including the linked C engine for QuickJS-NG.

Use the [original protocol](DIRECT_OBJECT.md#reproduction) with Windows x64,
rustc 1.95.0 release, diagnostic-general, two inline cells for both Direct
versions, Balanced Adaptive with four cells and four branches, and
QuickJS-NG 0.18.0 built with MSVC /O2. No call-site IC, VM execution or
prepared scan. The C control reads stored atom tokens. Rust resolves the
registry identity. All four arms must match the ordered checksums.

Use one logical CPU on a shared host. Shuffle the processes, then reverse
their order for the paired launch. Start with seed 953130 and add 137132
per pair. Use ten launches for repeated scans, growth, shuffled growth and
sharing, six for extended growth, eight for held-out cases (seed 1771498)
and eight for the independent controls (seed 1262295). In total the main
comparison covers 820 launches and 37,600 case records, excluding controls.

Process cycles, CPU time and peak memory include initialization, digest
checks and teardown. CPU time has coarse resolution. Retention averages
post-edit capacities equally by case. Rust includes rows, cells, indexes
and order metadata. C counts shape buckets, descriptors and property arrays
without receiver headers. Both omit the atom registry. The process peaks
provide a second comparison with different accounting.
