# Scanning small objects

[Borrowed views](BORROWED_FIELDS.md) · [Measurement options](MEASUREMENTS.md#separating-traversal-costs)

## Choosing a representation

Use the allocation-free visitor for a single enumeration or a mixture of
atoms and symbols. A batch is useful when several passes consume a fixed
group of receivers under one shared borrow.

| Interface | Per-field storage | Use |
| --- | --- | --- |
| `try_for_each_field` | None | Direct ordered visit |
| `bind_atoms` / `bind_table` | Two references | Non-copyable or large payloads and wide cells |
| `token_fields` / `table_token_fields` | Copyable atom payload and encoded cell | Compact fields read many times |

A token is the caller's payload. It is not a shortened handle and cannot
be used to bypass lookup. Distinct live names with equal payloads keep
their positions. The canonical key still preserves family, owner, generation
and slot. Binding rejects stale names, foreign names and symbols before
returning a batch. The store and registry stay borrowed, including roots for
escaped numeric payloads. A token view never releases an escape or treats
an encoded value as an independent root.

Both batch forms count the actual visible fields before reserving a
[Runtime projection](../runtime/storage/src/projection.rs). A budget bounds
this count even for repeated receivers. Equal widths need no row directory.
Mixed widths use a native length per row. With a 32-bit payload on x86-64,
a pair occupies 16 bytes for Mixed or Packed and 24 bytes for Wide.
A borrowed pair takes 16 bytes in all three layouts. These are temporary
bytes in addition to the object store. No layout or value survives the
view as a call-site cache.

## Construction

An append-only transition has no removal position. Its existing spare
word can store the destination path index. The [append path](../types/object/src/flexible.rs)
uses that index after a full key match on the source layout. This saves
a dependent lookup in the destination shape table. The [general shape
store](../types/object/src/lib.rs) continues to use the word for a removal
position or the append sentinel. No new receiver or transition bytes
are required.

Three construction measurements had previously exceeded the earlier
baseline by over 15%. An eight-run replay with new seeds and the original
binaries did not reproduce those ratios at the same stride. For example,
the Packed result at width 13 moved from a relative cost of 0.912 at
stride 7,919 to 1.261 at stride 1. The key sequence for a given width
and nonzero stride is deterministic. Seed changes affect edits, process
order and preceding work. A single timed batch cannot isolate the cause.

A separate driver repeated each construction 32 times on fresh receivers.
It checked the ordered digest after each timed build. Each trial retained
the first sample separately and summarized the following 31 by their
median. Twelve paired trials covered three builds, three configurations,
13 widths and two strides, totaling 89,856 batches. The edge column
isolates the transition change before the traversal changes.

| Profile and layout | Width | Stride | Earlier µs | Frozen µs | Edge µs | Edge / frozen, paired |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Throughput Packed | 13 | 7,919 | 16.60 | 15.95 | 15.55 | 0.966 |
| Balanced table Wide | 33 | 1 | 96.45 | 89.50 | 89.40 | 1.013 |
| Compact Wide | 5 | 1 | 14.70 | 15.05 | 14.85 | 0.993 |

The geometric means of paired warm ratios over all 26 cases in each
configuration were 0.959, 1.008 and 0.997 respectively. The edge change
helped Throughput most. These results do not establish a permanent fix
for every first-build spike.

## Layout experiments

A preliminary six-trial screen copied decoded Scalars next to u32 payloads.
For Mixed it improved the small scan by 25.3% relative to the frozen
bound scan, but increased all-width time by 12.4% and raised the largest
temporary buffer from about 2 MiB to 3 MiB. Keeping the original encoded
cell in a separate screen used 2 MiB for Mixed. Reordering the receiver
header did not consistently improve the direct visitor. Its original order
was retained.

## Final comparison

The frozen reference includes the previous borrowed batch. The direct
visitor and the prepared batch are separate controls. Native release
builds ran serially on one logical processor under shared background
load on Windows x86-64. Rust 1.95.0 used `diagnostic-general` with four
inline cells and four shared continuations. QuickJS-NG 0.18.0 used MSVC
/O2 with private ordinary shapes. The C driver reads the stored Atom and
float64 tag directly. Rust checks an identity on each direct visit or once
during binding. No bytecode, call-site IC or VM integration was involved.

Each process covered 17 widths from 1 to 4,096 and two strides. Each of
the eight small cases scanned 128 receivers with one to four fields.
Each case made 32 passes. A suffix gives passes per preparation, including
all preparation and destruction in the timed region. The six phases are
build, first edit, second edit, later edits, scan and lookup. Timings sum
the cases within a trial and take the median across trials. Ratios use
paired samples. Process CPU, cycles and peak memory also include untimed
setup, verification and teardown. CPU time has coarse resolution. The
working set includes the executable and runtime.

### Balanced Mixed

| Mode | Small µs | Scan ms | Six phases ms | CPU ms | Cycles M | Peak WS MiB | Peak commit MiB | Batch B |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Frozen direct | 249.95 | 39.15 | 109.14 | 140.62 | 324.22 | 7.58 | 5.22 | 0 |
| Direct | 249.35 | 38.21 | 107.40 | 140.62 | 311.86 | 7.58 | 5.22 | 0 |
| Frozen bound ×32 | 173.50 | 26.91 | 96.43 | 125.00 | 287.65 | 9.67 | 8.30 | 2097280 |
| Borrowed ×32 | 163.30 | 24.98 | 95.03 | 125.00 | 283.97 | 9.71 | 7.49 | 2097152 |
| Tokens ×1 | 1119.50 | 164.51 | 234.78 | 265.62 | 613.66 | 9.71 | 7.53 | 2097152 |
| Tokens ×4 | 384.15 | 57.28 | 126.20 | 156.25 | 358.55 | 9.71 | 7.52 | 2097152 |
| Tokens ×8 | 262.70 | 38.62 | 108.28 | 140.62 | 318.36 | 9.71 | 7.52 | 2097152 |
| Tokens ×16 | 195.25 | 29.08 | 98.30 | 125.00 | 293.62 | 9.70 | 7.51 | 2097152 |
| Tokens ×32 | 168.60 | 25.37 | 94.75 | 125.00 | 286.59 | 9.70 | 7.50 | 2097152 |
| Frozen table ×32 | 220.25 | 26.60 | 95.52 | 125.00 | 286.75 | 9.49 | 8.12 | 2097280 |
| Borrowed table ×32 | 167.30 | 24.89 | 95.10 | 125.00 | 283.67 | 9.51 | 7.34 | 2097152 |
| Table tokens ×32 | 160.80 | 25.39 | 97.53 | 125.00 | 290.12 | 9.51 | 7.36 | 2097152 |
| QuickJS-NG | 108.35 | 25.22 | 115.82 | 140.62 | 319.12 | 12.37 | 10.23 | 0 |

The first set used six seeds, each with shuffled and opposite process
order. The second used four additional seeds twice, reversed the stride
order for both Rust versions and left the native input order intact.
The comparisons below use 32 passes per binding. Old refers to the frozen
borrowed view, NG to QuickJS-NG. Wins count scan cases using their paired
median, with equal weight per width and stride.

### Paired batch ratios

| Trial and layout | Small / old | Scan / old | Small / NG | Scan / NG | Total / NG | Wins vs old | Wins vs NG |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Original Mixed atoms | 0.947 | 0.922 | 1.513 | 0.991 | 0.821 | 24/34 | 6/34 |
| Original Packed atoms | 0.951 | 0.918 | 1.467 | 1.006 | 0.821 | 26/34 | 6/34 |
| Original Wide atoms | 0.965 | 0.906 | 1.386 | 1.008 | 0.827 | 29/34 | 9/34 |
| Original Mixed tokens | 0.961 | 0.935 | 1.540 | 1.010 | 0.824 | 22/34 | 5/34 |
| Original Packed tokens | 0.977 | 0.944 | 1.543 | 1.014 | 0.820 | 20/34 | 6/34 |
| Original Wide tokens | 1.203 | 0.989 | 1.712 | 1.100 | 0.845 | 20/34 | 3/34 |
| Reversed Mixed atoms | 0.709 | 0.921 | 1.552 | 1.014 | 0.830 | 21/34 | 5/34 |
| Reversed Packed atoms | 0.671 | 0.940 | 1.531 | 1.012 | 0.830 | 25/34 | 3/34 |
| Reversed Wide atoms | 0.709 | 0.911 | 1.262 | 1.020 | 0.829 | 30/34 | 9/34 |
| Reversed Mixed tokens | 0.687 | 0.939 | 1.557 | 1.013 | 0.834 | 17/34 | 5/34 |
| Reversed Packed tokens | 0.710 | 0.945 | 1.587 | 1.018 | 0.834 | 20/34 | 3/34 |
| Reversed Wide tokens | 0.784 | 0.981 | 1.489 | 1.095 | 0.856 | 25/34 | 5/34 |

### Construction replay

| Profile, layout, width / stride | Frozen µs | New µs | NG µs | New / frozen | New / NG | Reversed / frozen |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| throughput packed 13 / 7919 | 21.60 | 20.35 | 42.35 | 0.941 | 0.491 | 0.944 |
| table-balanced wide 33 / 1 | 96.50 | 94.65 | 162.00 | 0.976 | 0.588 | 0.999 |
| compact wide 5 / 1 | 22.95 | 22.75 | 21.60 | 0.986 | 1.066 | 0.984 |

This direct-visitor matrix covers three capacity profiles plus Balanced
with an append-only atom table, across three layouts. Eight initial runs
and four held-out runs supplied the paired timings. Eight more runs
reversed the width and stride order for the Rust probes. A sustained
regression requires a ratio above 1.15 in all three groups. Each phase
and the total are checked separately.

No fixed profile, layout, width, stride and phase combination crossed
that threshold in all three groups. Ten of 2,856 phase and total ratios
exceeded it in both the initial and held-out groups. Grouping by execution
position instead of stride exposes a remaining cost.

### First single-property edit

The first delete and reinsert of a single property slowed down in Mixed
and Packed. When the stride order reversed, the spike followed the first
batch. All numbers below are medians in microseconds per batch of 128
receivers for Balanced Mixed. The two extra launch controls used eight
paired trials each under shared functional build load. Each trial started
a new process. The stable control started the original binary directly.
The copy control copied the binary before launching, as in the main
matrix. File copying was outside the measurement interval.

| Group | First stride | Frozen first | New first | Frozen next | New next |
| --- | ---: | ---: | ---: | ---: | ---: |
| Initial | 1 | 3.35 | 15.05 | 2.40 | 2.30 |
| Held out | 1 | 2.90 | 13.40 | 2.25 | 2.10 |
| Reversed | 7,919 | 2.55 | 14.80 | 2.10 | 2.10 |
| Stable | 1 | 2.90 | 6.55 | 2.20 | 2.20 |
| Copy | 1 | 3.05 | 14.60 | 3.10 | 2.20 |

The edit precedes any batch preparation. The first use is sensitive to
launch and code layout. These controls do not isolate the underlying
cause. This is a remaining regression even though steady edits and the
three construction cases did not show the same pattern.

## Interpretation and cost

For repeated Mixed scans, prefer borrowed pairs unless measurement on
the consumer favors a token copy. At 32 passes, the borrowed scan beat
the frozen borrowed total scan time in all 12 original and eight reversed
trials. Small inputs improved by 5.3% in the first group and by 29.1%
in the second. The two groups gave similar new timings and different
frozen timings. Do not extrapolate the larger improvement to every input.

The all-width sum was close to QuickJS-NG in both groups. Only 6 of 34
individual scans were faster in the first group. At one property the
borrowed scan still took 1.82 to 1.92 times the native time. The default
direct visitor changed little. Its paired Mixed small scan, all-width
scan and six-phase ratios against the frozen direct visitor were 0.985,
1.002 and 1.003. The extra batch memory is worthwhile only with reuse.
In the original group Wide token pairs required 3 MiB at peak and were
20.3% slower than frozen borrowed pairs for small scans.

The retained store estimate averaged 9,854 bytes per Mixed receiver for
both Rust builds and 18,055 for the native control. These averages give
each case equal weight. Temporary binding capacity is separate. A
4,096-receiver lifecycle control measured median frame P99 of 0.931 ms
for synchronized growth and 0.114 ms for staggered growth. Frozen values
were 0.950 and 0.116 ms. Native values were 3.882 and 0.316 ms.

The two production object modules grew from 1,832 to 1,888 nonblank
lines excluding full-line comments and trailing test modules. Counts
of control-flow keywords rose from 169 to 170. The native digest alone
had 14 lines and three keywords. It does not include native allocation,
lookup or shape maintenance and is not a comparable module count.
Whole-probe PE code sizes were 338,432 bytes frozen, 345,600 updated
and 774,144 for the native control with its engine dependencies.

The 21-operation regression control had ratios of 0.999 for both summed
operation time and process cycles in the initial group, then 0.999 and
1.000 on held-out seeds. These are geometric means of per-seed and
per-layout paired medians. No ECMAScript conformance or VM performance
claims follow from component measurements.
