# Reading a field directly

[Receiver layout](RECEIVER_LAYOUT.md) · [Protocol](DIRECT_ACCESS.md#method) · [Options](MEASUREMENTS.md#separating-traversal-costs)

## Which access to use

Use [Scan::try_for_each_ref](../types/object/src/flexible.rs) for a single
ordered pass. The checked receiver borrows the store. Each callback
gets a key from the descriptor or private suffix and a reference to its
matching cell and escape table. No preparation, scratch array, cached
offset or value copy is required. Use `Fields::get_ref` for a point
lookup. Use `value()` for the decoded scalar, `number()` for a checked
numeric projection without coercion, or `nullish()` for a tag query.
A missing key differs from a present undefined value.

The row starts with the shared path index and cell count. The descriptor
starts with its contiguous column of atom and symbol handles. The lookup
index follows the column. Both use C field order within Rust. The backing
arrays remain separate. Each key already contains the full identity.
Resolve it with `field.key().atom_value(atoms)` or `table_value` against
the current owner. Symbols and stale or foreign handles fail that check.
Equal payloads do not imply equal keys. A field view does not extend the
lifetime of the registry, persist an atom payload or bypass generation
checks. Read the payload again after an owner change.

The complete scalar visitor delegates to the same walk. The walk streams
unchanged spans, skips gaps and visits private names in insertion order.
A short move list and a compact indexed log share the dense slot loop.
The first callback error stops the walk. Per-field projection and atom
lookup take constant time. Traversal remains linear in the ranges
visited, including tombstones, with constant extra space.

## Single pass

The [driver](../benchmarks/types/flexible.rs) still checks each receiver,
looks up each live atom and requires a numeric field before folding the
same bits. It uses the existing slot projection, avoiding a full scalar
round trip. The C adapter reads the stored atom ID and checks the numeric
tag. The operations have matching digests, with additional live identity
checks on the Rust side. Neither side runs bytecode or uses a call-site
inline cache. These component measurements do not predict VM throughput.

Windows x86-64 release runs used one logical CPU under shared background
load, Rust 1.95.0 with `diagnostic-general`, Balanced, four inline cells
and four shared continuations. QuickJS-NG 0.18.0 used MSVC /O2.
The frozen control includes all changes present before this comparison.
Each launch pair uses one seed and opposite process order, advancing
the seed by 137132 per pair. The main series starts at 3916829, reverse
at 1737629 and the independent edit distribution at 6138749.

Times below are medians of within-process sums in microseconds over both
strides. Small covers widths 1 through 4, with 128 objects per width and
stride. All covers 34 combinations up to width 4096. Earlier correctness
checks may have warmed data.

| 16 launches per configuration | Width one | Small | All |
| --- | ---: | ---: | ---: |
| Frozen Mixed | 1.95 | 10.40 | 1434.50 |
| Direct Mixed | 1.55 | 10.20 | 1256.35 |
| Frozen Packed | 1.90 | 10.10 | 1438.65 |
| Direct Packed | 1.60 | 8.90 | 1264.40 |
| Frozen Wide | 1.50 | 8.60 | 1307.65 |
| Direct Wide | 1.40 | 8.20 | 1317.50 |
| QuickJS-NG | 0.70 | 4.35 | 845.50 |

For Mixed the median of paired direct/frozen ratios was 0.817 at width
one, 0.872 for small and 0.876 overall. The respective descriptive 95%
intervals from 1600 resamples of complete launch pairs were 0.789–0.900,
0.857–1.214 and 0.857–0.900. The small aggregate is noisy. The ratio of
the two table medians and the median of paired ratios measure different
things. The ten-launch reverse series gave 0.882, 0.760 and 0.860.
All 34 Mixed scan cases had lower paired medians than the frozen control
in both directions. QuickJS-NG remained faster on each. The largest
ratio moved from width 8 to width 33 on reversal, so the individual
maximum is a poor guide to layout decisions.

The independent 2048-receiver series used 17 overlapping edits and 20
width/stride combinations over ten launches. Small Mixed took 134.10,
127.55 and 155.20 microseconds for frozen, direct and QuickJS-NG.
At width one the corresponding sums were 29.05, 28.25 and 11.05.
Across all widths direct Mixed improved on 18 of 20 frozen medians and
beat the reference on 12. Receiver count and edit distribution both
changed. Compare within a series.

## Attribution and limits

A ten-launch control beginning at 4323891 used the same updated store
with `FIELD_SCALAR_SCAN=1` set at build time. All three Rust configurations
used mutable atom owners.

| Mixed | Width one (µs) | Small (µs) | All (µs) |
| --- | ---: | ---: | ---: |
| Frozen | 1.90 | 9.85 | 1350 |
| Updated full scalar | 1.80 | 9.80 | 1440 |
| Updated direct projection | 1.50 | 8.50 | 1236 |
| QuickJS-NG | 0.65 | 4.10 | 786 |

The projection accounted for most of the improvement in this control.
Reordering metadata alone cannot explain it. Full scalar traversal
regressed over all widths. The separate append-only registry reduced
the main direct Mixed sum to 946.10 µs from its own 1243.10 µs baseline.
It cannot replace a registry that needs deletion and slot reuse.

An exploratory alternative copied validated tokens into a flat column
per shared path. Including its construction and destruction, the small
Mixed sum was 9.50 µs in both arms. It also depended on the history of
unvisited descriptors. The direct design retains no extra token column.
Separating names and lookup indices into independent directories did
not improve small scans in a paired screen.

Ten 32-pass launches starting at 4323891 repeated the checked direct
operation. Mixed totals went from 38.785 to 37.362 ms, compared with
24.491 ms for QuickJS-NG. Small sums went from 252.20 to 247.05 µs.
Width one went from 39.80 to 42.65 µs against 13.80 µs for QuickJS-NG.
This is a remaining regression. Reusing resolved views across passes
is a separate [lifetime decision](FIELD_ACCESS.md).

## Heterogeneous receivers

A separate Rust-only test shuffled 2048 receivers with zero to seven
fields, including private replacements, null, undefined, booleans and
numbers. It saved checked views in a preallocated 32 KiB array. After
eight warmup rounds it timed 256 replays apart from view construction.
The direct consumer checked nullish first and then projected a number.
All consumers assigned the same digest categories. The table gives median
nanoseconds per receiver across 16 launches.

| Replay | Frozen scalar | Updated scalar | Direct |
| --- | ---: | ---: | ---: |
| Mixed | 15.13 | 13.50 | 13.01 |
| Packed | 15.04 | 13.67 | 12.94 |
| Wide | 12.69 | 17.16 | 20.59 |

Wide regressed in both updated modes. A ten-launch sensitivity test
compared the two predicate orders in the same run. Number first took
11.60 ns against 17.92 ns for nullish first on Wide. Mixed showed
13.56 and 11.20 ns respectively. Restoring the earlier paired slot
loop in a separate diagnostic improved Wide direct replay but hurt
Mixed scalar replay. No order or loop was selected by receiver width,
benchmark input or value type. A single projection is useful when the
consumer needs that specific result. Repeated tag queries on heterogeneous
values require separate measurement.

## Whole process and maintenance

The elapsed column sums build, first and second edits, subsequent edits,
scan and point reads. Process counters also include setup and digest
checks. The CPU timer is coarse. Peak working set and private commit
refer to the whole process.

| Main series | Elapsed ms | CPU ms | Cycles (M) | Working MiB | Commit MiB | Retained B/row |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Frozen Mixed | 69.148 | 101.56 | 230.15 | 7.62 | 5.27 | 9854 |
| Direct Mixed | 68.711 | 101.56 | 225.80 | 7.62 | 5.28 | 9854 |
| Frozen Packed | 69.673 | 93.75 | 228.18 | 7.63 | 5.27 | 9854 |
| Direct Packed | 70.759 | 109.38 | 231.77 | 7.63 | 5.27 | 9854 |
| Frozen Wide | 69.604 | 109.38 | 230.89 | 8.36 | 6.20 | 14328 |
| Direct Wide | 70.437 | 101.56 | 227.67 | 8.36 | 6.19 | 14328 |
| QuickJS-NG | 92.746 | 117.19 | 266.03 | 12.18 | 10.02 | 18055 |

Retained bytes are equally weighted means across cases. Both estimates
exclude the registry and receiver list. The C estimate excludes object
headers. No per-row capacity increase was observed. The paired Mixed
cycle interval of 0.975–1.033 includes parity. Mutation dominates this
process, so the scan gain did not establish a general CPU reduction.

Across the object library root and flexible module, nonblank lines
excluding full-line comments and trailing test modules rose from 1911
to 1945. Counts of if, for, while, loop, match and switch fell from
171 to 169. The C digest alone has 14 lines and three control keywords,
excluding object storage and identity management. The one-pass probe
PE code size was 356352 B before and 350720 B after. The native adapter
includes the engine and reports 774144 B. These figures describe executable scope
and lexical counts. They do not isolate individual algorithms.
