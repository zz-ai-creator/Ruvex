# Ordered field traversal

[Measurement protocol](MEASUREMENTS.md#separating-traversal-costs) · [Adaptive storage](ADAPTIVE.md) · [Lifetime tests](LIFECYCLE.md)

## Contract

[Flexible and adaptive objects](../types/object/src/flexible.rs) expose
`try_for_each_field(id, visit)` on a shared borrow. It validates the receiver
once, borrows the shared name prefix and value cells, and visits live fields
in insertion order. Symbols keep their insertion positions. Use `own_keys`
when strings must precede symbols. Errors stop the visit immediately. The
caller decides whether to resolve each key in a registry.

The visitor does no allocation, preparation, sorting, value projection or
mutation. An untouched prefix uses adjacent key and value slices. A bounded
edit log splits the prefix into untouched runs and appends visible moves in
log order. An indexed log with incomplete ranks skips tombstones. Compact
ranks retain the existing paired loads. Private entries follow the shared
prefix, including when they reuse hidden slots. A prepared `LinearScan`
delegates to the same visitor. Keep `Fields::entries` for pull iteration
and `Fields::get` for repeated lookup.

Use the mutable heap for individually reclaimed names. Its checked lookup
compares the full live identity, including owner and generation. When all
names share one lifetime, the append-only table validates the entire tagged
identity against its occupied range and reads the stored payload. Both reject
symbols as atoms. The [lifetime probe](../benchmarks/types/lifecycle.rs)
uses a table because it creates the names once before any receivers and
keeps them through the last release. Neither path caches a call site.

## Unprepared comparison

Release builds on Windows x86-64 with Rust 1.95.0, four inline cells and
four shared continuations. The external QuickJS-NG 0.18.0 control uses
optimized native code and private ordinary shapes. It reads the stored
atom identifier and property directly. Rust resolves a checked handle
each time. Identical logical keys, operations and digests do not imply
identical representation costs. The control includes no JS bytecode
execution or call-site inline caches. The native comparisons ran serially
on one logical CPU under shared background load.

Use `--split-delete` with seeds 318347, 987641, 19183, 691117 and holdouts
73693, 45389. Run each seed twice in opposite process orders. Compare the
atom base, row identity and every digest. Each process runs 17 widths with
strides 1 and 7919. Each row has clamp(floor(32768 / width), 32, 128)
receivers, an initial build, 513 delete and restore operations per receiver,
32 ordered passes and 512 queries per receiver. The six-phase total sums
build, first edit, second edit, remaining edits, scan and queries. The
process also covers setup, checks and teardown.

Medians of 12 per-process measurements for Balanced. Times are milliseconds,
cycles are millions of process cycles, and peak working set and commit
are MiB. CPU time is coarsely quantized. Process counters cover all phases.

| Layout | Scan method and registry | Scan | Six phases | CPU | Cycles | Peak working set | Peak commit |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Mixed | Frozen iterator, heap | 60.60 | 132.90 | 171.88 | 386.3 | 7.77 | 5.48 |
| Mixed | Visitor, heap | 44.30 | 117.29 | 148.44 | 337.6 | 7.78 | 5.48 |
| Mixed | Visitor, table | 36.59 | 107.84 | 140.63 | 314.2 | 7.49 | 5.19 |
| Wide | Frozen iterator, heap | 51.55 | 128.75 | 156.25 | 369.6 | 8.72 | 6.31 |
| Wide | Visitor, heap | 40.06 | 114.38 | 140.63 | 339.7 | 8.73 | 6.31 |
| Wide | Visitor, table | 30.10 | 102.76 | 140.63 | 299.0 | 8.45 | 6.14 |
| Packed | Frozen iterator, heap | 60.93 | 135.66 | 156.25 | 381.7 | 7.77 | 5.48 |
| Packed | Visitor, heap | 45.67 | 119.33 | 156.25 | 342.5 | 7.79 | 5.48 |
| Packed | Visitor, table | 38.17 | 111.82 | 140.63 | 326.0 | 7.50 | 5.20 |
| QuickJS-NG | Native stored atom | 26.17 | 121.16 | 140.63 | 333.1 | 12.02 | 10.13 |

The heap visitor lowered the median paired scan time in all 306 combinations
of layout, width, stride and capacity profile. QuickJS-NG still won all 306
scans. The additional 102 Balanced table comparisons also trailed its scan.
For Mixed, the paired scan ratios to the frozen heap iterator were 0.744
with the heap and 0.601 with the table. The respective ratios to the native
control were 1.710 and 1.376. The complete six-phase ratios to that control
were 0.953 and 0.892. Ratios use paired samples, not ratios of table medians.

All before and after object capacity columns matched for each Rust layout
and profile. The separate 16,384-name registry used 262,144 bytes for heap
entries and 65,536 bytes for the table. The C object column counts property
and shape buffers. It omits other runtime state. Use process counters for a
broader comparison.

## Cost controls and regressions

In ten rotated Mixed diagnostics a one-property batch of 4,096 visits took
12.5 microseconds for a checked count and fold, 49.0 for ordered keys,
55.2 for resolved names, 41.5 for values, 48.5 for the combined iterator,
and 23.9 for the visitor with heap resolution. These paths share work and
the compiler can omit unused fields. Adding or subtracting the timings
does not isolate instruction costs. The one-property restore returns to
the original order. Moved-key filtering cannot explain that case.

For 4,096 properties, the corresponding Mixed visitor took 10.09 ms.
Compacting the order log once inside the timer and repeating 32 scans took
7.71 ms. At one property the same preparation took 28.2 microseconds
including scans. Keep preparation explicit for repeated scans.

Of the six phases, only build and first edit had paired regressions above
15% on both primary and holdout inputs. Reversing both width and stride
order with four fresh seeds (112589, 328687, 834719, 984563) removed all
12 such signals with the same heap registry. Of seven additional table
versus heap signals, two remained at width 33 and stride 7919. Mixed and
Packed builds took 1.23 and 1.31 times the old heap results, or 1.03
and 1.08 times the frozen table results. Build and first edit precede
the timed visit. Allocation history and code placement remain possible
contributors. No width-specific changes were made.

In the reversed matrix the Mixed scan took 61.17 to 45.06 ms with the
heap and 50.39 to 37.44 ms with the table. The native control took
25.74 ms. For the separate 4,096-owner lifetime check the Mixed scheduled
phase totals (frozen heap, visitor with table, native) were 9.56, 9.34,
30.97 ms synchronized and 6.74, 6.69, 16.79 ms staggered. Verification
visits precede release outside those clocks. The corresponding process
cycle counts were 46.0, 44.0, 92.6 million and 35.0, 34.3, 58.2 million.
Staggered median frame P99 rose from 128 to 133 microseconds.

## Implementation cost

Counting nonblank source lines excluding comment-only lines and the unit
test module, the flexible store grew from 757 to 792 lines. The count of
control keywords (`if`, `for`, `while`, `loop`, `match`, `switch`, including
trait implementations using `for`) grew from 81 to 85. The visitor has
73 lines including paired loads and checked dispatch. The control's C
digest is 14 lines and three control keywords with a fixed numeric payload
and no reusable iterator or callback interface. This measures the control
loop only. It cannot estimate total engine complexity. PE code size for
the whole probe was 310,272 bytes frozen, 322,560 with both visitor and
iterator, 320,512 with the table build, and 774,144 for the C control
including its runtime. These sizes include unrelated functionality.
