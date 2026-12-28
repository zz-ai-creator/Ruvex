# Capacity, order and reuse

[Runtime snapshot](FROZEN.md) · [Adaptive objects and driver protocol](ADAPTIVE.md)

For current owner policies and results see [Capacity profiles](PROFILES.md).
This page records the preceding implementation as a comparison point.

## Decisions

- [Allocation](../runtime/memory/src/allocation.rs) treats a growth floor as
  a preference. A sufficient reservation stays unchanged. The logical limit
  and addressable allocation size bound every growth. Invalid requests fail.
- [Tail](../runtime/table/src/edits.rs) keeps three names in the private
  overlay. The fourth spills to an ordered log. When the index grows, the
  log reserves space for the index's two-thirds load ceiling. Growth also
  compacts holes. Removing the last name trims the dead suffix, leaving
  interior ordinals stable until compaction. A reinserted key joins the end
  even when it gets a recycled value slot.
- [Cells](../runtime/storage/src/cells.rs) prefers 16 cells for dynamic
  growth, with the preference capped at 256 bytes. Explicit reservations
  retain their requested size. Parallel collection rows start at two
  where budget permits. Arrays keep their existing dense growth rule.

Choose capacity for a population of owners. A throughput-oriented policy
can afford more spare space, a compact policy should minimize live and idle
bytes, and a balanced choice should account for both along with tail latency.
These are selection criteria. There is no per-method mode switch. Keep
semantics, failure atomicity and budgets identical across policies.

## Reproduction and controls

Run from the Foundations workspace. The [capacity probe](../benchmarks/runtime/capacity.rs)
reports nanoseconds for batches of 1,024 owners.

```sh
cargo run --offline --locked --release -p foundation-probe --features diagnostic-general --bin capacity
FIELD_INLINE=4 FIELD_BRANCHES=4 cargo build --offline --locked --release -p foundation-probe --features diagnostic-general --bin flexible --bin array_group --bin ordered_storage
```

- `layers` gives width, allocation, isolated copy, resize, number of
  addresses changed and isolated reindex. The last operation rebuilds a
  preallocated linear-probe table. These measurements overlap in what they
  exercise and cannot be added to derive allocator overhead.
- `suffix` gives initial width, construction, one append, 32 last-entry
  swaps, one FIFO rotation of the original names, then retained dynamic
  bytes per owner after each phase. Timing includes probe and validation
  inside the helper. Check order and slot identities after the timed phases.
- `pool` gives width, byte budget, elapsed time, hits and retained bytes
  after eight waves. Zero bypasses the pool. Every checkout gets a full write.

Use the object protocol above plus `--extended-growth` (96 writes).
Run `array_group SEED --boundary LAYOUT` and `ordered_storage SEED MODE LAYOUT`
for modes 0 through 7. Freeze the old sources before building either arm.
Use the same capacity probe to measure the old Runtime. Keep instrumentation
out of the timing binaries.

### Cache boundary

Compare like-for-like access sites. For the no-IC series, neither arm
may reuse an offset from a previous instruction or access site. Audit the
actual entry points and build flags each time the reference changes.
Separate results that use feedback slots or patched instructions. Report
layout reuse, table indexing, pre-created names and allocation reuse separately.

This series uses native storage drivers. Ruvex can reuse append transitions
on a shared prefix. The QuickJS-NG object control calls `js_shape_prepare_update`
after creation to obtain a private shape, probes with `find_own_property`
and adds with `add_shape_property`. Each name lookup hashes the atom and
walks the bucket chain. The array control calls `add_fast_array_element`
and indexes dense values. The collection control uses the native
`js_map_*` operations. No timed access enters a bytecode dispatcher.
The external C controls require matching drivers and QuickJS-NG source.

## Results

Reference 0f0cd2b, Rust release with `diagnostic-general` and QuickJS-NG
0.18.0 with MSVC /O2, x64. The Rust probe used four inline values and a
four-branch sharing limit. Seeds 271828183, 391889, 77393 and 113777 were
each run in both orders on a fixed logical processor under shared load.
All three layouts matched the C digests for all 480 rows per pass.
The native controls measure storage operations. They do not establish
JavaScript performance or conformance.

### Capacity screening

Doubling with a 16-element floor helped heterogeneous object builds.
A 1.5× schedule rounded to eight cells with that floor reduced the Wide
96-step median maximum batch from 1.79 to 1.28 ms in screening, but
increased mixed build time from 7.54 to 8.04 ms. Applying a 16-element
floor to arrays increased aggregate boundary retention by 61%. Starting
collections at four rows improved throughput but increased Wide peak batch
time from 2.64 to 3.04 ms. Two rows limited that trade-off.

Over 12 paired capacity runs, growing 32 to 64 sixteen-byte cells moved
1,024 of 1,024 buffers. Median allocation, copy, growth and reindex times
were 111, 40, 417 and 48 µs per batch. With 32 cells, eight waves took
1.45 ms without pooling, 1.23 ms with a 256 KiB ceiling and 0.41 ms
with a 4 MiB ceiling. The latter kept 540,816 bytes for 7,168 reuse hits.
Simultaneously live object buffers cannot use that reuse window. No extra
pool is attached to them.

### Object edits

One replacement per receiver in a batch of 256 distinct layouts.
Times are medians in µs. Bytes are the driver estimate per receiver
after the swap. Each triple gives frozen / current / QuickJS-NG.

| Width | Wide time | Packed time | Mixed time | Wide bytes |
| ---: | --- | --- | --- | --- |
| 4 | 50.95 / 7.20 / 19.15 | 51.90 / 7.80 / 19.15 | 59.90 / 7.90 / 19.15 | 316 / 230 / 176 |
| 16 | 57.25 / 9.00 / 5.00 | 85.40 / 9.95 / 5.00 | 83.70 / 9.70 / 5.00 | 805 / 718 / 584 |
| 64 | 74.60 / 8.85 / 5.90 | 189.70 / 9.75 / 5.90 | 189.95 / 10.30 / 5.90 | 2,566 / 2,227 / 2,768 |

The index-aligned reservation shifts some cost into construction. For
width 64, Wide retention **before** editing rose from 2,061 to 2,226 bytes.
The private overlay itself grew by eight bytes. At suffix length 32 the
isolated append fell from 324.8 to 7.2 µs and last-entry replacements
from 488.1 to 376.0 µs. FIFO rotation after those replacements rose
from 424.4 to 613.8 µs and retained 1,600 instead of 1,280 bytes.
Reclaiming suffix slots changes when a later interior deletion must grow
the order log. Report the complete sequence and individual phases together.

Across 15 widths, median total suffix time was 45.92 → 43.08 ms.
Repeated last-name swaps fell from 10.27 to 6.40 ms and rotation rose
from 13.18 to 16.72 ms. A separate run without preceding swaps reproduced
the FIFO cost at width 32 (424 → 602 µs). The append leaves a different
amount of spare capacity. Account for it when sizing rotating collections.

### Shared shape control

The ordinary QuickJS-NG `add_property` path can search the runtime shape
table. It hashes the previous shape, atom and flags and verifies the
prototype and ordered property descriptors. Shared shapes require a
private copy before a destructive edit. This is layout reuse across
receivers, distinct from caching a slot at an instruction site.

A separate instrumented build counted calls and hits at
`find_hashed_shape_prop` during construction (seed 271828183).
The private driver made zero calls across all 48 rows. Enabling shared
shapes made 264,192 calls with 21,372 hits. With 64 names and 256
receivers, hits were 510, 509, 507 and 255 out of 16,384 calls at 1, 2,
4 and 256 layouts. For the shared control, retain the initial hashed
shape and call `add_property` after the same absence check. Keep the
private control unchanged. Both lack call-site feedback.

Removing counters and alternating the two drivers over eight runs
gave these medians for 256 receivers with 64 fields and one fresh edit.
The shared control changes both initialization and insertion. It measures
the entire choice of path, including copy-on-write.

| Layouts | Construction µs, private / shared | Swap µs, private / shared | All phases µs, private / shared |
| ---: | ---: | ---: | ---: |
| 1 | 614 / 586 | 5.85 / 139.2 | 691 / 782 |
| 256 | 609 / 952 | 5.85 / 9.65 | 685 / 1,019 |

Keep bounded prefix sharing and local edits. Global lookup at every append
has no demonstrated benefit for this edit mix.

### Consumer results

The following triples use frozen / current / QuickJS-NG. Each value is
the median sum of timed phases in a Wide pass. Cycles cover the entire
process including startup, digest checks and teardown. CPU time is coarse
(15.625 ms ticks). Working set is the largest observed process peak in MiB.
P99 and maximum use batch intervals in ms, excluding setup for growth
sweeps and empty swaps. The maximum can reflect scheduling noise.
They are not per-operation percentiles. Each family has its own batch sizes.

| Family | Elapsed ms | Million cycles | CPU ms | Peak working set MiB | Batch P99 ms | Max ms |
| --- | --- | --- | --- | --- | --- | --- |
| Sharing | 14.45 / 14.39 / 14.29 | 62.4 / 63.2 / 61.7 | 31.2 / 31.2 / 31.2 | 4.97 / 5.12 / 6.44 | 0.601 / 0.632 / 0.655 | 0.726 / 0.744 / 0.782 |
| 33 writes | 7.97 / 7.23 / 13.92 | 67.9 / 66.8 / 78.1 | 31.2 / 15.6 / 31.2 | 9.20 / 8.96 / 13.33 | 1.129 / 1.156 / 1.653 | 1.431 / 1.353 / 1.899 |
| 96 writes | 15.94 / 15.32 / 46.73 | 304.9 / 301.7 / 305.0 | 132.8 / 125.0 / 140.6 | 13.65 / 13.51 / 28.22 | 1.524 / 1.715 / 4.219 | 2.171 / 2.111 / 5.896 |
| Mixed lengths | 7.70 / 6.99 / 16.15 | 34.4 / 32.5 / 70.5 | 15.6 / 15.6 / 31.2 | 7.19 / 7.04 / 11.49 | 2.523 / 2.276 / 5.611 | 2.523 / 2.276 / 5.611 |
| Mixed alternate order | 7.54 / 6.78 / 16.21 | 34.4 / 32.6 / 70.1 | 15.6 / 15.6 / 31.2 | 7.11 / 7.13 / 11.55 | 2.409 / 2.228 / 5.584 | 2.733 / 2.261 / 5.585 |
| Delete, reinsert, scan and read | 124.76 / 121.29 / 128.33 | 358.0 / 345.1 / 354.0 | 156.2 / 156.2 / 156.2 | 8.74 / 8.74 / 12.34 | 9.043 / 8.837 / 4.423 | 12.293 / 11.931 / 5.902 |
| Arrays | 72.60 / 70.51 / 95.52 | 238.5 / 234.5 / 241.4 | 109.4 / 101.6 / 101.6 | 19.02 / 19.04 / 23.84 | 7.713 / 7.725 / 11.818 | 8.584 / 8.928 / 14.328 |
| Map and Set | 260.72 / 249.11 / 382.87 | 731.8 / 704.6 / 1028.6 | 304.7 / 289.1 / 437.5 | 6.58 / 7.69 / 8.81 | 1.958 / 1.816 / 1.394 | 2.713 / 2.549 / 3.394 |

In the 96-write sweep, checksums scan every intermediate state. The
timed writes improved substantially over QuickJS-NG while the full process
used similar cycles in Wide. Scan and random reads have different validation
costs across drivers. The object byte counters include Rust arena and
metadata allocations versus C property and shape buffers. Neither counter
measures process memory.

Across the three layouts, take the geometric mean of family time ratios.
The holdout uses two additional seeds (45379 and 37759), each in both
orders. Retained ratios sum reported bytes within each family, using
the last step per stride for sequential growth. They are storage estimates,
not concurrent allocation peaks.

| Family | Current / frozen | Repeat / frozen | Current / NG | Cycles / frozen | Retained / frozen |
| --- | ---: | ---: | ---: | ---: | ---: |
| Sharing | 0.975 | 0.987 | 0.977 | 0.996 | 1.036 |
| 33 writes | 0.881 | 0.902 | 0.413 | 0.977 | 1.000 |
| 96 writes | 0.944 | 0.953 | 0.271 | 0.994 | 1.000 |
| Mixed lengths | 0.886 | 0.886 | 0.357 | 0.932 | 1.034 |
| Mixed alternate order | 0.891 | 0.887 | 0.354 | 0.943 | 1.034 |
| Delete, reinsert, scan and read | 0.985 | 0.998 | 1.017 | 0.984 | 1.002 |
| Arrays | 0.977 | 0.997 | 0.691 | 0.982 | 1.000 |
| Map and Set | 0.961 | 0.965 | 0.623 | 0.970 | 1.016 |

Of 1,440 family, layout and input rows, 1,282 had a median paired
elapsed ratio below one against QuickJS-NG. Growth rows include individual
steps and setup. The count weights long sweeps heavily. Thirty rows were
over 15% slower than frozen. Twenty-seven repeated across the additional
seeds. These include nine sharing rows, ten fifth-write spills, one setup
row, five mixed builds with at most eight names and two single-entry maps.
The growth floor trades earlier allocation for fewer resizes. The array
policy is unchanged and the small observed timing difference did not repeat.
For Wide collections, peak process memory increased even though total time
decreased. For Wide growth, the P99 batch did not improve. No universal
latency or memory reduction is implied.

### Validation and complexity

The independent 21-component gate at 2,048 items measured 1.001× elapsed
and 1.002× cycles, with 1.005× and 1.007× on repeat seeds. Independent
multiply, divide and remainder were 1.004×, 1.007× and 0.998× frozen,
or 0.615×, 0.345× and 0.286× QuickJS-NG. The external differential run
checked 4,434 records. The collection model checked 1,248 rows, 4,992
digests and seven invalid invocations. The standalone modules passed
Debug, Release, lint and a Wasm compile check. No Wasm execution was measured.

Production source in the three changed Runtime files grew from 480 to
500 nonblank, noncomment lines before test modules. Control keywords
(`if`, `for`, `while`, `loop`, `match`, `switch`) grew from 58 to 61.
The growth, reservation, publication, deletion and spill functions alone
went from 182 lines / 25 keywords to 202 / 28. As a reference,
QuickJS-NG's `resize_properties`, `compact_properties`, `add_shape_property`,
`delete_property`, `expand_fast_array` and `map_hash_resize` have 279 lines
and 38 keywords by the same textual count. Their responsibilities differ.
These are source counts, not cyclomatic complexity or machine code size.
