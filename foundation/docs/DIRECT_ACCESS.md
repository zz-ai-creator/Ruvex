# Direct object access

[Measurement options](MEASUREMENTS.md#separating-traversal-costs) · [Earlier edit measurements](FIRST_EDIT.md)

## What changes

The [direct visitor](../types/object/src/flexible.rs) borrows a matched
prefix of names and cells. With no private changes the live cell slice
determines the prefix length. A private suffix may own both recycled
slots and slots past the shared layout. Its borrow therefore spans all
cells. Even an entirely hidden shared prefix can have live private keys.
No values are copied into a batch. Callback order, early exit, and
ownership of escaped values are unchanged.

A general write or deletion uses the descriptor index already stored
on the receiver. The index is refreshed together with the shape on
append, fork, parent return and reset. Deletion borrows the private
edit record once for lookup, counting holes and updating vacancies.
There is no per-name offset cache, persistent row growth or new quota.

Use the append-only table for names that live as long as their owner.
It checks an identity interval before indexing. Keep the generational
heap for names that can be removed or reused. Both reject symbol and
foreign identities. The driver obtains the payload from its actual
registry on each visit. Neither registry was changed for this comparison.

## Method

Release builds ran serially on one logical CPU under shared background
load on Windows x86-64. Rust 1.95.0 used `diagnostic-general`, four inline
cells, four shared continuations and the Balanced profile unless specified.
QuickJS-NG 0.18.0 used MSVC /O2. The native adapter reads atom IDs and
checks double tags in private ordinary shapes. Rust also validates
receivers and resolves live names. Neither side uses a call-site inline
cache or executes bytecode.

Each process builds, deletes and reinserts the first name, repeats with
a generated name, makes 511 further edits, visits fields in insertion
order and performs 512 lookups per receiver. Untimed digests separate
the edit phases. The scan timer excludes preparation and covers one
or 32 direct passes. All phase digests must match. Sum widths and strides
within a process before taking medians. Process CPU time, cycles and
memory peaks include setup and verification. Retained bytes per receiver
are equal-weight means across cases, excluding the name registry and
receiver list. The C estimate covers shape buckets, descriptors and
property storage, excluding object headers.

The [driver](../benchmarks/types/field_driver.rs) covers 17 widths from
1 to 4,096 with strides 1 and 7,919. Widths 1 through 4 have 128 receivers
each. The one-pass comparison overlays the same loop count on the frozen
probe and adjusts the C loop. It uses 16 launches per configuration and
10 more reversing both widths and strides on both sides. Each pair of
launches uses one seed with opposite process order. The first seeds are
2100731 and 4103953, respectively, advancing by 137132 per pair.

The independent workload uses 2,048 receivers at widths 1, 2, 3, 4, 6,
8, 11, 15, 23 and 32, with both strides. After restoring the first key,
receiver i uses generated entries i through i + 16 for its 17 edits.
The edit sequences overlap and narrow rows can have identical orders. Ten launches
begin at seed 7127357 with the same step. Compare implementations within
this workload. It changes both batch size and edit history.

## One direct pass

Times in microseconds sum both strides. Small sums widths one through
four, including width one. The final column sums all 34 cases.

| Configuration | Width one | Small | All |
| --- | ---: | ---: | ---: |
| Frozen Mixed | 2.05 | 11.00 | 1575.70 |
| Updated Mixed | 2.15 | 11.85 | 1605.70 |
| Frozen Packed | 2.15 | 12.15 | 1553.40 |
| Updated Packed | 2.10 | 12.25 | 1620.00 |
| Frozen Wide | 1.70 | 9.70 | 1432.45 |
| Updated Wide | 1.50 | 9.25 | 1406.90 |
| Frozen Mixed, append only | 1.90 | 11.00 | 1338.05 |
| Updated Mixed, append only | 1.90 | 10.95 | 1253.95 |
| Frozen Wide, append only | 1.55 | 8.55 | 1041.30 |
| Updated Wide, append only | 1.50 | 8.60 | 1032.95 |
| QuickJS-NG | 0.70 | 4.60 | 915.20 |

For the mutable registry, the small-batch median of paired updated
to frozen ratios was 1.041 Mixed, 1.049 Packed and 0.966 Wide.
The reverse run gave 1.082, 1.113 and 1.029. Medians of paired ratios
can differ from ratios of medians. The small Mixed penalty warrants
attention even though the six phases together took less time.

A twelve-launch ablation starting at seed 8436313 used the same one-pass
protocol. Mixed small scans took 9.35 µs frozen, 9.60 with edit changes
alone and 10.20 with both changes. For all widths the corresponding
times were 1.34, 1.54 and 1.39 ms. Wide small scans took 8.25, 8.25 and
7.95 µs. Recompilation can also change machine code placement. This
does not isolate a specific instruction or hardware event.

The independent workload shows how much the key history matters.

| Configuration | Width one µs | Small µs | All 20 cases µs |
| --- | ---: | ---: | ---: |
| Frozen Mixed | 31.30 | 151.85 | 1550.20 |
| Updated Mixed | 31.00 | 150.15 | 1605.45 |
| Updated Mixed, append only | 25.50 | 132.25 | 1393.25 |
| Frozen Wide | 24.25 | 121.70 | 1466.90 |
| Updated Wide | 24.25 | 126.95 | 1533.60 |
| Updated Wide, append only | 25.30 | 115.05 | 1434.30 |
| QuickJS-NG | 11.60 | 162.55 | 1876.95 |

Switching the updated Mixed registry from heap to table yielded paired
small-scan ratios of 0.923 forward, 0.887 reverse and 0.888 with varied
histories. This comparison includes representation and code generation.
Changing the lifetime contract is a separate choice from changing the
visitor. Even with the table the single-field gap persists.

## Wide first edits

First delete and reinsert of the same name, microseconds per batch of
128 receivers at width eight. Each run uses a new process. The first two
rows use a fresh executable copy for each launch. The last uses a stable
path. P95 is the nearest rank.

| Launches | Frozen P50 / P95 | Updated P50 / P95 | QuickJS-NG P50 / P95 |
| --- | ---: | ---: | ---: |
| 32 | 8.10 / 9.50 | 7.90 / 15.80 | 7.50 / 10.00 |
| 64 additional | 8.20 / 9.20 | 8.10 / 8.90 | 7.65 / 8.60 |
| 20 stable | 5.15 / 5.70 | 5.10 / 5.50 | 4.45 / 5.00 |

The initial and stable series start at seed 349813 and advance by
100018 per pair. The additional series starts at 6245893 and advances
by 213113. On those 64 launches the next width-eight case took
3.10 µs on both Rust revisions and 2.10 on the reference. Across all
34 first edits medians were 98.35, 97.45 and 201.55 µs. The initial P95
regression did not recur consistently. The first nonterminal deletion
uses the local move log and restores the same shared slot. It requires
neither a new private name nor a new value buffer. The result is
sensitive to launch conditions. No hardware fault mechanism is proven.

## Process and storage cost

Medians from the 16 forward one-pass launches. Total covers all six
timed phases. CPU time has coarse process accounting granularity.
Cycles are in millions. WS is peak working set in MiB.

| Configuration | Total ms | CPU ms | Cycles | WS | Retained B |
| --- | ---: | ---: | ---: | ---: | ---: |
| Frozen Mixed | 77.44 | 109.38 | 245.83 | 7.64 | 9854 |
| Updated Mixed | 76.38 | 109.38 | 242.19 | 7.63 | 9854 |
| Frozen Wide | 78.22 | 109.38 | 245.52 | 8.37 | 14328 |
| Updated Wide | 77.06 | 109.38 | 243.52 | 8.36 | 14328 |
| Updated Mixed, append only | 76.03 | 109.38 | 238.08 | 7.46 | 9854 |
| QuickJS-NG | 102.32 | 125.00 | 291.53 | 12.37 | 18055 |

The 16,384-name registry still retains 256 KiB on the heap or 64 KiB
in the append-only table. A materialized borrowed scan view grew from
56 to 72 bytes on this target. No view is stored per receiver. The
visitor makes no per-query heap allocation.

An alternative kept the 56-byte view by slicing cells during each visit.
In six 32-pass screening trials it lowered the first Wide edit from
8.35 to 5.95 µs, but raised the aggregate Mixed scan time from 37.09
to 41.73 ms. Its eight single-pass trials also raised Mixed small scans
from 9.55 to 10.40 µs. The retained implementation favors the overall
workload and keeps the wider representation confined to borrowed views.

## Regression controls

With 32 passes the 12-launch Mixed scan total was 36.72 ms frozen,
37.18 updated and 23.95 native. The complete workload took 103.29,
103.05 and 111.89 ms. Five operation and case pairs exceeded the
15% investigation threshold in both the first eight launches and the
next four across the profile and registry matrix. None also exceeded
it in the eight-run reverse control, which changes Rust case order only.
This threshold does not establish equivalence.

With synchronized growth the median per-run frame P99 was 0.896 ms
frozen, 0.918 updated and 3.871 native for the Mixed lifecycle test.
Staggered growth gave 0.110, 0.110 and 0.336 ms. The 21-operation
time and cycle geometric mean ratios to frozen were 0.996 and 0.996,
then 0.995 and 0.992 on holdout seeds. Multiplication, division and
remainder stayed within 0.4% of the frozen control.

The two production object modules grew from 1,904 to 1,913 nonblank
lines excluding full-line comments and trailing tests. Control-flow
keyword counts stayed at 172. The reference digest alone has 14 lines
and three keywords, excluding its engine dependencies. Whole-probe
PE code sizes for 32 passes were 351,744 B frozen, 352,256 B updated
and 774,144 B native. These program scopes differ. Results do not
measure VM performance or ECMAScript conformance.
