# First edits and repeated object scans

[Scan representations](SMALL_SCANS.md) · [Measurement options](MEASUREMENTS.md#separating-traversal-costs)

## Choosing a traversal

Use `try_for_each_field` for isolated visits. For repeated passes over
an immutable set of receivers, `FieldBatch::for_each_row` delegates to
the [projection](../runtime/storage/src/projection.rs) that owns the row
boundaries. Uniform nonempty rows use contiguous slices. Mixed widths
and empty rows retain their original order. Keep `rows()` for pull-based
access or early exit between receivers. Both interfaces use the same
fallible cell decoding, atom validation at binding and lifetime rules.

The [last-property deletion](../types/object/src/flexible.rs) still clears
the live root before changing metadata. It truncates any spilled cells,
resets both shape and descriptor indices and releases private edits only
when present. An original order already represents an empty edit log.
There is no change to the inline capacity, shared transitions or budgets.

## Isolating costs

The one-field case removes the only live property and restores the same
name. This bypasses growth of a private suffix. Width one occurs after
width 3,001 in the normal sweep. It is the first empty-row reset but is
not the first edit in the process. The first overall case has width eight.
The C and Rust adapters both delete and restore the same key in this test.

A diagnostic build separated deletion and replacement across 128 Mixed
receivers. Across ten fresh launches, the first deletion took 2.55 µs,
or 1.90 µs after one untimed edit. The write took 0.70 µs in either case.
Process memory counters at barriers detected no faults during these two
sections. Instrumentation changed code layout and execution order and did
not reproduce the full spike. No specific fault or cache miss is established.

Each row below compares a separate change with a matched frozen control.
The six-run screen used fresh executable copies. Later is the paired median
ratio for the next 511 edits per receiver on the first width-one batch.

| Change | Frozen first µs | Candidate first µs | Later / frozen |
| --- | ---: | ---: | ---: |
| Use the normal parent-edge lookup | 15.80 | 3.75 | 1.175 |
| Keep inline cells and always reset order | 17.40 | 18.15 | 1.027 |
| Skip redundant order and private directory cleanup | 15.60 | 2.80 | 0.883 |

Returning through the parent lookup cost more during repeated edits.
Simply avoiding the row copy did not remove the initial delay. The third
change was selected. The magnitude of cold costs also depends on the
executable and launch conditions.

A second probe compiled both row loops in one binary and selected one
per process. In 16 observations per loop (eight trials, two strides),
the median for a 128-receiver, one-field Mixed batch was as follows.
Setup and 32 traversals were timed separately before printing diagnostics.

| Batch | Setup µs | Traversal µs |
| --- | ---: | ---: |
| Borrowed, iterator | 4.05 | 9.75 |
| Borrowed, internal | 3.80 | 7.40 |
| Copied, iterator | 3.75 | 8.70 |
| Copied, internal | 3.80 | 6.75 |

This isolates row traversal overhead while keeping the payload and decode
logic fixed. The comparison below includes preparation and destruction,
with the extra diagnostic output removed.

## Native comparison

Windows x86-64 release builds ran serially on one logical CPU under shared
background load. Rust 1.95.0 used `diagnostic-general`, four inline cells
and four shared continuations. QuickJS-NG 0.18.0 used MSVC /O2. Neither
adapter runs bytecode or uses a call-site inline cache. The C adapter reads
stored atom IDs and checks float64 tags on private ordinary shapes.
Rust resolves names on each direct visit or during batch preparation.
This is a component comparison. The adapters have different ownership
and validation costs.

The [driver](../benchmarks/types/field_driver.rs) uses `--split-delete`
with strides 1 and 7,919. Match seeds, output digests and 17 widths from
1 to 4,096. The normal run uses six seeds in shuffled and reversed process
order. The reverse series uses four additional seeds twice. Reversing
the Rust case order does not change the native adapter's order.

### First edit latency

An independent replay used 64 paired launches from fresh binary copies
and 32 from stable executable paths, with a new process each time.
Each seed is run twice with opposite process order. Seeds start at
349813 with a step of 100018 between pairs. P95 uses the nearest rank.
The table reports microseconds per batch and uses Balanced storage.

The first three timings cover the first width-one delete and reinsert
across 128 receivers. Again measures the same operation on a new store
with the other stride. Later covers 511 edits per receiver at width one.
Sum covers the first edit across all 34 cases. Launch measures the first
edit of the first case in the process (width eight). Columns other than
P95 and Max use medians.

| Launch mode | Revision | P50 | P95 | Max | Again | Later | Sum | Launch |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| New copy | Frozen Mixed | 15.25 | 28.00 | 32.00 | 2.30 | 1049.45 | 130.90 | 6.70 |
| New copy | Mixed | 2.40 | 2.80 | 7.80 | 2.00 | 913.85 | 114.45 | 6.60 |
| New copy | Frozen Packed | 15.35 | 25.20 | 28.00 | 2.30 | 1054.45 | 131.60 | 6.65 |
| New copy | Packed | 2.40 | 3.20 | 7.50 | 2.00 | 906.80 | 116.00 | 6.70 |
| New copy | Frozen Wide | 3.00 | 8.10 | 11.80 | 2.60 | 1239.45 | 116.75 | 6.45 |
| New copy | Wide | 2.40 | 6.80 | 8.30 | 2.00 | 912.20 | 117.80 | 9.10 |
| New copy | QuickJS-NG | 2.30 | 2.60 | 2.80 | 2.10 | 2033.40 | 219.05 | 8.50 |
| Stable path | Frozen Mixed | 6.95 | 15.80 | 16.90 | 2.10 | 975.30 | 118.50 | 4.90 |
| Stable path | Mixed | 2.25 | 6.30 | 6.80 | 1.90 | 863.40 | 111.35 | 4.90 |
| Stable path | Frozen Packed | 7.00 | 18.60 | 21.60 | 2.10 | 978.90 | 115.10 | 4.90 |
| Stable path | Packed | 2.30 | 2.90 | 7.00 | 1.90 | 859.25 | 108.50 | 4.90 |
| Stable path | Frozen Wide | 2.80 | 7.60 | 7.80 | 2.40 | 1159.25 | 106.65 | 4.50 |
| Stable path | Wide | 2.20 | 7.40 | 8.00 | 1.90 | 876.40 | 108.95 | 5.50 |
| Stable path | QuickJS-NG | 2.20 | 2.40 | 5.70 | 2.10 | 1927.70 | 207.35 | 4.60 |

The Mixed width-one case improved in all 64 copy pairs and all 32
stable-path pairs. Its first edit is sensitive to image reuse even
with identical input. The stable-path sample still has a 6.30 µs P95.
This is a process-level distribution of batch durations, not an
individual property latency or a guaranteed tail bound.

The width-one improvement survives reversing execution order. Mixed
went from 12.90 to 2.20 µs on the first width-one case with stride
7,919. Wide has a separate first-case cost. In the reverse sweep
the opening width changed to 33 and the first edit rose from 6.35 to
9.20 µs. The next stride took 3.25 and 3.30 µs respectively. Retain
both the order-specific and per-width comparisons.

### Repeated reads

All values below are medians of 12 process totals for Balanced Mixed.
Single sums the two width-one cases. Small sums eight cases of widths
one through four. Each case scans 128 receivers 32 times. All scan sums
34 cases, and total also includes build, first edit, second edit, the
remaining edits and lookup. CPU time, cycles and peak working set cover
the full process, including setup outside those six timers. The timer
resolution for CPU time is coarse.

| Method | Single µs | Small µs | All scan ms | Total ms | CPU ms | M cycles | Peak working set MiB | Peak commit MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Frozen direct | 39.40 | 243.95 | 37.39 | 105.91 | 140.62 | 306.46 | 7.52 | 5.21 |
| Direct | 39.90 | 244.95 | 37.25 | 104.77 | 140.62 | 305.50 | 7.52 | 5.21 |
| Frozen borrowed | 28.55 | 160.55 | 24.11 | 92.73 | 125.00 | 279.13 | 9.63 | 7.34 |
| Borrowed | 24.05 | 145.95 | 24.31 | 91.81 | 125.00 | 277.75 | 9.63 | 7.35 |
| Frozen copied | 28.50 | 173.25 | 24.32 | 93.66 | 125.00 | 279.91 | 9.56 | 7.35 |
| Copied | 23.95 | 150.50 | 24.11 | 91.92 | 125.00 | 276.83 | 9.59 | 7.34 |
| QuickJS-NG | 13.80 | 104.50 | 23.98 | 111.91 | 140.62 | 308.30 | 12.37 | 10.23 |

Both batch forms above bind once per 32 passes. A copied batch rebuilt
every eight passes took 36.85 ms of scan time. Preparing it every pass
took 151.58 ms. The direct visitor avoids this cost and needs no temporary
projection. Neither the direct visitor nor the prepared views close the
gap to native scanning at width one.

With reversed strides, the single-field copied scan fell from 25.70 to
21.00 µs. The native control took 14.50 µs. For the eight small cases the
same comparison was 160.10, 137.25 and 110.75 µs. The all-width copied
scan won 32 of 34 paired case medians against its frozen equivalent and
9 against the native control, then 33 and 13 in the reversed series.
The larger cases carry more weight in the sum.

In the original order the median paired ratio for copied width-one
scans was 0.830 across the twelve runs. A descriptive percentile
interval from 4,000 resamples of the six seed pairs was 0.809–0.840.
The equivalent interval for process cycles was 0.962–1.006. The
timing evidence for faster small scans is stronger than the evidence
for lower overall CPU cost.

The object store estimate was unchanged at 9,854 B per receiver, averaging
the 34 cases equally. The native estimate of 18,055 B counts property and
shape buffers under different accounting rules. Mixed batch capacity
peaked at 8 KiB in the small cases and 2 MiB over all widths for both
revisions. These capacities are separate from retained store bytes.

### Regression checks

The direct sweep covered Balanced, Compact, Throughput and Balanced with
an append-only atom table, each with Wide, Mixed and Packed cells. Four
build cases and three first-edit cases exceeded a 15% slowdown in both
forward seed groups. None exceeded it again at the same width and stride
when both orders were reversed. This check alone obscures the launch
effect in Wide. The default direct Mixed scan showed no reliable speedup.

In the 4,096-receiver lifecycle control, median frame P99 for synchronized
growth was 0.944 ms frozen, 0.929 ms updated and 3.884 ms native. Staggered
growth measured 0.116, 0.120 and 0.323 ms respectively. Across 21 mixed
operations the geometric mean paired time and cycle ratios were 0.994 and
0.997, then 1.000 and 1.000 on held-out seeds. Multiplication, division and
remainder times were within 0.3% of frozen in the separate control.

The two production object modules grew from 1,888 to 1,904 nonblank lines
excluding full-line comments and trailing test modules. The count of
control-flow keywords rose from 170 to 172. The C digest has 14 lines and
three keywords, excluding storage and engine dependencies. Whole-probe PE
code sizes were 345,600 B frozen, 351,744 B updated and 774,144 B native.
These are different program scopes. No VM or conformance result follows
from these measurements.
