# Borrowed receiver layout

[Direct access baseline](DIRECT_ACCESS.md) · [Measurement options](MEASUREMENTS.md#separating-traversal-costs)

## What the view owns

The [visitor](../types/object/src/flexible.rs) checks the handle once at
view creation and borrows both the current row and the store. The shared
borrow prevents removal, growth and index reassignment while a view is
live. It also keeps escape roots alive. A saved view no longer stores a
second cell span alongside the first, a separate order pointer, name
slice, private record or escape directory. The two references occupy
16 B on x86-64, down from 72 B. Holding 128 views costs 2 KiB instead of
9 KiB, excluding the outer vector. Ordinary direct visits allocate no
view array.

The inline capacity, branch bound and profile now appear in the public
`Scan` type. Use inference for `store.scan(id)?`. An explicit type for
four inline cells, four shared branches and the default profile is
`Scan<'_, '_, Mixed, 4, 4>`. Annotations on nondefault stores must
match their configuration.

Each visit borrows the descriptor using the row's path index. The same
prefix resolver serves scans and read and edit views. A private entry can
refer to a hole in the prefix or to a later slot, so the full value slice
remains available. Empty, hidden and reordered prefixes preserve insertion
order. Read and edit views reuse the private record for their live count.
The receiver's physical cell storage, atom ownership and layout budgets
are unchanged. Moving the order log ahead of the cells in the row raised
Wide small-scan time in a screening run and was discarded.

## Work per operation

Construction takes constant time. A complete scan still visits the key
and value streams, the bounded move list or indexed order log and any
private suffix. Its cost is linear in the scanned ranges, including
tombstones. The local move list has a fixed bound. Each atom lookup
checks identity in constant time. No validation is elided. Returning
early does not mutate the view. Replaying a saved view repeats prefix
resolution, so measure replay separately from construction.

A release assembly probe compiled the same checked Mixed constructor and
a visitor reading live atom payloads and numeric values. The constructor
went from 107 to 20 static instructions and 11 to 3 conditional jumps.
The five removed call sites were exceptional bounds failures. They were
never five calls per successful construction. The full visitor had
1,042 and 1,071 static instructions, respectively, with 25 call sites
in each. Both probes showed zero integer divide instructions before and
after. The unsigned quarter-full deletion threshold stays a constant
division. These counts cover compiled functions, including error handling,
and do not measure retired instructions.

## Measurements

Release builds ran serially on one logical CPU under shared background
load on Windows x86-64. Rust 1.95.0 used `diagnostic-general`, four inline
cells and four shared continuations. The primary comparison uses Balanced
and the mutable atom registry. QuickJS-NG 0.18.0 used MSVC /O2. Neither
side executed bytecode or used a call-site inline cache. The native
adapter reads stored atom IDs and double tags from private ordinary shapes.
Rust resolves live atom identities and checks receivers.

The [one-pass protocol](DIRECT_ACCESS.md#method) uses the same adapter
on both Rust revisions. It checks digests over matching inputs and reverses
process order between paired runs. One pass follows correctness checks and
does not imply a cold cache. The table uses medians of within-process sums
over both strides. Small includes widths 1 through 4. Each width and stride
uses 128 receivers for those cases. All includes all 34 cases. Each cell
is in microseconds.

| One pass, 16 launches | Width one | Small | All |
| --- | ---: | ---: | ---: |
| Frozen Mixed | 2.05 | 10.85 | 1528.60 |
| Updated Mixed | 2.05 | 10.45 | 1473.95 |
| Frozen Packed | 2.10 | 11.00 | 1551.70 |
| Updated Packed | 2.00 | 10.75 | 1471.70 |
| Frozen Wide | 1.50 | 8.80 | 1346.10 |
| Updated Wide | 1.60 | 9.05 | 1325.65 |
| QuickJS-NG | 0.70 | 4.35 | 868.55 |

The median of paired Mixed small-scan ratios was 0.950. The ten-launch
reverse test gave 0.967. Descriptive 95% intervals from 1,600 resamples
of complete launch pairs were 0.936–0.981 and 0.945–1.042. The latter
includes parity. The 2,048-receiver workload with overlapping
edit histories gave 0.937. These are paired ratios, which can differ
from ratios of the table medians. Wide small-scan ratios were 1.042,
1.047 and 1.082. Wide regressed on small scans even though the aggregate
forward scan time declined.

A separate twelve-launch replay added the revision preceding the
72 B view. Seeds started at 1920513 and advanced by 137132 per pair.
Small Mixed scans took 10.35 µs on that earlier build, 12.00 frozen,
10.40 updated and 4.30 native. This largely recovers the previous loss
without establishing a lead over the earlier layout or the native scan.

For 2,048 receivers, Mixed small scans took 156.60 µs frozen, 141.15
updated and 164.85 native. Width one alone took 32.80, 31.05 and
11.80 µs. The six-phase Mixed time on the same workload rose by 4.1%
on paired medians. Faster small scans did not imply a faster workload.

## Whole-process costs

The one-pass total covers building, the first two edits, later edits,
scanning and reading. CPU time, cycles and peak working set cover the
entire process, including setup and correctness checks. CPU time has
coarse accounting granularity. Retained bytes per receiver are equally
weighted across cases. They exclude the name registry and outer list.
The native estimate excludes object headers.

| Configuration | Total ms | CPU ms | Million cycles | Peak MiB | Retained B |
| --- | ---: | ---: | ---: | ---: | ---: |
| Frozen Mixed | 73.46 | 109.38 | 237.49 | 7.66 | 9854 |
| Updated Mixed | 74.19 | 109.38 | 239.16 | 7.65 | 9854 |
| Frozen Packed | 74.23 | 109.38 | 239.30 | 7.66 | 9854 |
| Updated Packed | 74.94 | 109.38 | 242.61 | 7.66 | 9854 |
| Frozen Wide | 74.05 | 93.75 | 238.14 | 8.62 | 14328 |
| Updated Wide | 74.44 | 109.38 | 238.70 | 8.62 | 14328 |
| QuickJS-NG | 98.30 | 125.00 | 281.88 | 12.39 | 18055 |

The paired forward Mixed total and cycle ratios were 0.998 and 1.005.
There is little evidence of a change to total process cost. With an
append-only atom table, Mixed small scans held at 10.25 µs on both
builds and the full scan changed from 1200.90 to 1221.20 µs. That
lifetime policy cannot release individual names.

## Saving and replaying views

A ten-launch control performed 32 traversals in total. It rebuilt a
fresh vector of checked views at intervals of one, four or 32 passes
and charged setup and destruction to the scan. All test arms used
identical input sequences. The native row is the cost of scanning the
same objects directly. It has no Rust view construction step.

| Mixed, passes per setup | Small frozen µs | Small updated µs | Paired change | All frozen ms | All updated ms | Paired change |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 334.90 | 301.75 | −10.0% | 41.752 | 37.780 | −9.3% |
| 4 | 244.00 | 255.60 | +5.9% | 40.715 | 37.352 | −8.7% |
| 32 | 215.40 | 243.30 | +12.1% | 40.839 | 37.633 | −7.2% |

QuickJS-NG took 104.65 µs for small scans and 24.143 ms for all widths.
When the same small objects are scanned frequently, the extra work
of resolving cell and name slices on every pass can outweigh the
lower setup cost. Ordinary one-pass visits need no materialized list.

An independent control shuffled 2,048 receivers with widths zero through
seven, including inline cells, spills and private edits. It preallocated
the view list, warmed up for eight passes, then measured 256 passes of
construction and 256 passes of replay separately. Replay includes checked
atom resolution and an order-sensitive checksum. Medians over 16 launches
are in ns per receiver. The last column sums the two phases within each
launch before taking the median.

| Layout | Construction | Replay | Construction plus replay |
| --- | ---: | ---: | ---: |
| Frozen Mixed | 3.18 | 9.52 | 12.71 |
| Updated Mixed | 1.10 | 12.91 | 14.01 |
| Frozen Packed | 3.20 | 9.24 | 12.43 |
| Updated Packed | 1.14 | 13.13 | 14.29 |
| Frozen Wide | 3.28 | 8.85 | 12.14 |
| Updated Wide | 0.99 | 10.63 | 11.62 |

The view array fell from 144 to 32 KiB. On this shuffled workload
the combined cost increased for Mixed and Packed. Direct visits can
consume the row immediately and avoid storing the intermediate view.

## Repeated traversal and guards

With 32 direct traversals, Mixed small scans had a paired time ratio
of 0.995 to frozen in the 12-launch forward test and 1.001 in the
eight-launch reverse test. Full forward Mixed scans took 35.95 ms
frozen, 36.56 updated and 23.58 native. The paired time ratio was
1.014. Total six-phase medians were 100.90, 100.91 and 108.73 ms.
The reverse 32-pass control reverses case order in Rust only.

Two results exceeded the 15% investigation threshold in both the first
eight launches and the next four. Wide with the append-only table took
1.43 times the frozen first edit at width eight, stride one. Compact
Wide took 1.20 times the frozen second edit at width 4,096, stride one.
The same operations were 1.03 and 1.06 in the reverse control. Neither
persisted above the threshold. Smaller regressions are still possible.

A separate launch-order test started with width eight, stride one.
Across 32 launches of freshly copied executables,
median first-edit time for Wide was 7.8 µs
frozen and 8.2 µs updated, with P95 at 9.6 and 11.6 µs. Native took
7.4 µs with P95 at 9.2 µs. In 20 new processes per arm launched directly
from unchanged executables, the medians were 5.1, 5.3 and 4.4 µs. The first-edit tail remains
a concern. These are batch times, not per-object percentiles.

In the independent lifecycle control the median frame P99 with synchronized
growth was 0.907 ms frozen, 0.894 updated and 3.352 native for Mixed.
With staggered growth the corresponding times were 0.105, 0.111 and
0.305 ms. Across 21 mixed operations the geometric mean time and CPU
cycle ratios were 1.001 and 1.001, then 1.000 and 1.001 on separate
holdout seeds. Multiplication, division and remainder stayed within 0.3%
of frozen.

## Code size and scope

The two production object modules decreased from 1,913 to 1,903 nonblank
lines excluding full-line comments and trailing test modules. Counts
of control-flow keywords decreased from 172 to 171. The C digest alone
has 14 lines and three such keywords. It excludes native shape, object,
memory and lookup implementations. Whole-probe PE code sizes for the
32-pass comparison were 352,256 B frozen, 351,232 B updated and
774,144 B native. These counts cover different program scopes. No VM
integration or ECMAScript conformance result follows from this test.
