# Object layout and scan locality

[Ordered field traversal](ORDERED_VISIT.md) · [Adaptive storage](ADAPTIVE.md) · [Lifecycle measurements](LIFECYCLE.md)

## Receiver layout

The [flexible store](../types/object/src/flexible.rs) keeps the shape,
shared key path, physical length and private edit index in a four-word
header. Value cells follow the header, then the insertion order metadata.
The path is a stable index into the existing shared key storage. Every
shape change updates both indices together, including returns to a parent.
This adds work to transitions and removes a dependent shape lookup when
scanning a shared row. No keys or values are cached at a call site.

A row without a private suffix has as many physical cells as prefix names,
including hidden slots. With a private suffix the shared width comes from
the shape. The visitor reads untouched runs in order, visits short move
logs sequentially and pairs independent loads only for dense indexed logs.
Private entries can reuse holes. Atom checks and early error propagation
are unchanged. The scan requires no preparation or allocation.

With four inline cells on x86-64, a layout probe using the same field types
measured the following byte offsets. These describe the row inside the
arena and exclude allocator and identity overhead. They are compiler and
target specific.

| Cell | Row bytes before / after | Shape | Cells | Order |
| --- | ---: | ---: | ---: | ---: |
| Mixed or Packed, 8 B | 88 / 88 | 72 → 0 | 40 → 16 | 0 → 48 |
| Wide, 16 B | 120 / 120 | 104 → 0 | 40 → 16 | 0 → 80 |

An exploratory variant copied four names into each receiver. It reduced
small scan time about 12% but increased small retained capacity about 32%
and aggregate build time about 35%. The shared path preserves key sharing.

## Unprepared scans

The frozen control already used the internal visitor. Both builds ran
the [split-delete workload](../benchmarks/types/field_driver.rs) in
release mode with Rust 1.95.0, diagnostic-general, four inline cells
and four shared continuations. The native QuickJS-NG 0.18.0 control used
MSVC /O2 and private ordinary shapes. Neither side used call-site ICs
or executed bytecode. The C digest reads a stored atom identifier and
numeric property directly. Rust resolves the checked identity and decodes
the value. Matching digests establish equivalent outputs for this workload.
These measurements do not isolate cache misses or predict VM throughput.

Windows x86-64, serial processes pinned to one logical processor under
shared background load. Each of six seeds ran twice with shuffled then
reversed implementation order. Four more seeds ran twice with the 34 cases
in reverse order. The main medians below include the first 12 runs. Each
run covers 17 widths, two strides and the six phases described in
[the protocol](ORDERED_VISIT.md#unprepared-comparison). All digests matched.
Ratios are medians of paired ratios. They can differ from ratios of medians.

### Small objects

Scan times in microseconds for Balanced with the mutable atom heap.
Each width pools both strides. The last row sums all eight cases per run.
Each case scans 128 objects 32 times after repeated edits.

| Properties | Frozen | Updated | QuickJS-NG |
| --- | ---: | ---: | ---: |
| 1, Mixed | 23.5 | 19.8 | 7.2 |
| 2, Mixed | 33.1 | 29.1 | 10.6 |
| 3, Mixed | 39.2 | 35.8 | 14.8 |
| 4, Mixed | 47.5 | 43.9 | 21.4 |
| 1–4, Mixed | 291.10 | 256.05 | 108.80 |

The Mixed small scan ratio to frozen was 0.881 overall, 0.903 in the
four held-out runs and 0.880 in reverse case order. Updated Mixed still
took 2.37 times the native scan time. Across three profiles and three
layouts with the mutable heap, 70 of 72 small cases and 258 of 306 total
scans improved over frozen. All 306 remained behind QuickJS-NG.
The optional append-only table has a different lifetime contract.
Its Balanced Mixed small scan time increased 1.9% against its own control.

### All widths

Times in milliseconds, process cycles in millions and peak memory in MiB.
Process metrics include setup, checks and teardown. CPU time has coarse
resolution. Retained row capacity before and after editing was unchanged
for every matched Rust case. Native buffer totals have a different scope.

| Balanced | Scan | Six phases | CPU | Cycles | Working set | Commit |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Frozen Mixed | 44.647 | 116.567 | 140.625 | 335.129 | 7.680 | 5.406 |
| Updated Mixed | 39.590 | 112.367 | 140.625 | 332.002 | 7.682 | 5.408 |
| Frozen Packed | 44.242 | 115.764 | 140.625 | 337.034 | 7.691 | 5.410 |
| Updated Packed | 40.609 | 113.281 | 148.438 | 341.437 | 7.680 | 5.408 |
| Frozen Wide | 36.649 | 104.386 | 140.625 | 304.489 | 8.770 | 6.363 |
| Updated Wide | 37.423 | 109.876 | 140.625 | 316.060 | 8.777 | 6.363 |
| QuickJS-NG | 25.687 | 117.058 | 140.625 | 322.839 | 12.211 | 10.176 |

Balanced Mixed saved 9.8% on scans and 2.6% across six phases by paired
median. Balanced Wide cost 1.4% more on scans and 3.9% more across six
phases. Nine individual measurements exceeded a 15% regression threshold
in both initial and held-out runs, seven builds and two edits. None
repeated at that threshold in reverse case order. Timing sensitivity
remains a limitation.

## Mutation and maintenance costs

Six shared-branch runs gave Mixed totals of 12.52, 12.28 and 12.48 ms
for frozen, updated and QuickJS-NG. In eight lifecycle runs with 4,096
objects the four timed phases exclude the digest. The extra path update
is a plausible cost on this write-heavy workload. Growth counts and
relocated bytes did not change between Rust builds.

| Balanced Mixed | Frozen | Updated | QuickJS-NG |
| --- | ---: | ---: | ---: |
| Synchronized total, ms | 8.648 | 9.059 | 26.710 |
| Synchronized frame p99, ms | 0.961 | 0.987 | 3.962 |
| Staggered total, ms | 6.021 | 6.239 | 15.120 |
| Staggered frame p99, ms | 0.118 | 0.122 | 0.326 |

Production nonblank lines excluding full-line comments in flexible.rs
grew from 792 to 807. Counts of if, for, while, loop, match and switch
rose from 85 to 87. The visitor alone grew from 73 lines and 13 tokens
to 79 and 15. These are source proxies. The numeric C digest has 14
lines and three such tokens, excluding the storage implementation.
The Balanced probe PE code size rose from 322,560 to 326,656 bytes.
The native control includes the QuickJS-NG runtime at 774,144 bytes.
The images cover different functionality.
