# Borrowed object views

[Object layout](FIELD_LOCALITY.md) · [Visitor semantics](ORDERED_VISIT.md) · [Benchmark options](MEASUREMENTS.md#separating-traversal-costs)

## Choosing an operation

The [flexible and adaptive stores](../types/object/src/flexible.rs) accept a
checked local identity. Holding a reference to the store alone does not
establish that a given identity is live. Resolve it once per borrow.

| Work | API | Lifetime and costs |
| --- | --- | --- |
| One ordered pass | `try_for_each_field` | No allocation or preprocessing. Visits symbols in place. |
| Repeated ordered passes | `scan(id)?.try_for_each(...)` | Save the scan view across passes. Its references borrow the store. |
| Lookups or pull iteration | `fields(id)?` | Reuse the index, order metadata and checked value slice. |
| Repeated overwrites | `edit(id)?.replace(key, value)` | No structural changes. A missing field returns false. Drop the view before insertion. |
| Repeated atom-only batches | `bind_atoms` or `bind_table` | Borrows the receiver and registry. Allocates a row directory and ordered pairs of references. |
| Repeated scans with small immutable payloads | `token_fields` or `table_token_fields` | Stores a checked copy of each payload with the encoded cell. |
| Named keys then symbols | `own_keys` | The first symbol saves a cursor. An atom-only object needs one pass. |

Keep the returned view in a variable to amortize the lookup. For example,
a read-only pass can reuse the same allocation-free view.

```rust
let view = objects.scan(id)?;
view.try_for_each(visit_names)?;
view.try_for_each(visit_values)?;
```

Binding validates every visible name before any callback runs. Use the
streaming scan if callbacks must run before a later invalid name is seen.
A bound batch preserves receiver order, repeated receivers and empty rows.
It rejects symbol keys and stale or foreign identities. Heap names can be
reclaimed individually outside the borrow. Table names share one lifetime.
Borrowed pairs read the original cells. Token pairs decode copies of the
encoded cells under the same immutable borrow, preserving NaN payloads.
An error stops the current traversal immediately. An edit commits each
successful replacement separately.

The batch limits receiver entries to the store's object quota. The sum of
visible fields including repeated receivers must fit both the property
quota and the caller's maximum. The store counts actual fields before
allocating the shared projection. Borrowed pairs use two references.
Token pairs use the payload type and the layout's cell type, including
alignment. Only mixed widths need a length directory, with one usize per
row. Count spare capacity when budgeting. All buffers drop with the batch.
No pointers or cached offsets survive into a later edit or call site.

See [small-object scans](SMALL_SCANS.md) for the current measurements.
The experiments below used the earlier four-byte row end directory and
growing pair buffer.

## Structural changes

A shared append tree interns each successor by its parent and full key.
Every nonempty ordered sequence in this tree has exactly one possible
parent. A tail removal follows the existing reverse edge. Other edits
change the local permutation or private suffix. The tree no longer builds
a global sequence index. The independent [shape store](../types/object/src/lib.rs)
can create deletion forks and keeps full interning, including collision
checks. Both retain the same reservation and commit sequence.

Private rows can reuse every slot of a hidden shared prefix. A completely
hidden prefix contributes no names and skips its indexed log. The free
slot count alone cannot establish prefix visibility.

## Cost attribution

A separate build of the frozen visitor ran five rotated consumers on the
same receiver order. The first consumes the checked row length. The others
walk the live fields and consume a symbol flag, numeric bits, resolved atom
payloads, or payloads plus numeric bits. The split digests recombine to
the complete digest. Compiler dead-code elimination can vary by consumer.
The times are independent measurements and do not add up.

| Mixed, 1–4 properties | Checked length | Order | Value bits | Atom payload | Combined |
| --- | ---: | ---: | ---: | ---: | ---: |
| Mutable heap, µs | 37.20 | 217.30 | 211.50 | 261.15 | 294.00 |
| Append-only table, µs | 37.45 | 215.55 | 205.55 | 226.95 | 251.25 |

These medians cover six runs of the eight small cases. The mutable heap
checks live identity and generation. The table checks membership in an
append-only identity range. Choose the registry by the lifetime guarantee.

## Alternatives evaluated

* In a four-run screen, a separate early branch for pristine rows reduced
  Mixed small scan time from 225.85 to 221.25 µs before edits. After edits
  the same change increased all-width scan time from 36.30 to 39.42 ms.
  The existing original-order case already zips adjacent key and cell slices.
* Initializing a full inline permutation at the first internal deletion
  helped some small rows. Mixed all-width scans rose from 38.44 to
  39.40 ms in a separate paired screen. The bounded move log remains.
* In an isolated order-only test, extending the inline edit log from four
  to eight entries increased the order header from 40 to 48 bytes.
  At width 4,096 it avoided 36,864 heap bytes on the fifth distinct move
  but incurred that allocation on the ninth. This shifts the promotion
  boundary and taxes every row. Runtime keeps its current layout.
* An isolated overwrite driver replaced the per-key set loop with one
  checked edit view per row. Across 48 sharing cases in six runs, Mixed
  overwrite time was 2.460 ms frozen, 2.464 ms with ordinary set, 1.009 ms
  with the edit view and 0.679 ms with QuickJS-NG. The edit view only
  applies when missing keys can be reported to the caller.

## No-IC comparison

The frozen version already includes the shared path header and direct
visitor. The [split-delete protocol](ORDERED_VISIT.md#unprepared-comparison)
uses optimized native Windows x86-64 builds, Rust 1.95.0 with
`diagnostic-general`, four inline cells, four shared continuations and
QuickJS-NG 0.18.0 with MSVC /O2. Neither path runs bytecode or uses a
call-site inline cache. The C driver reads a stored atom identifier from
a private shape. Rust either resolves a complete identity on each visit
or borrows a checked payload during binding. These are native component
comparisons with equal logical operations and verified digests.

Processes ran serially on one logical processor with other background
activity. Implementations ran in shuffled and opposite orders on each
of six seeds. Medians cover 12 trials. Ratios use paired measurements.
One trial covers two strides and 17 widths from 1 through 4,096 fields.
Small time sums the eight cases with up to four fields. Each small case
has 128 objects. The six phases cover construction, three edit periods,
scanning and lookup. CPU and peak memory cover the entire process,
including setup, verification and teardown. CPU time is coarsely quantized.

### Reuse matrix

A batch always scans the same input 32 times. The number after the view
kind is the passes per preparation. All preparation and destruction time
is included. Extra bytes are the maximum capacity of the temporary view
buffers in any case, accounted separately from the object store.

| Balanced Mixed | Small µs | Scan ms | Six phases ms | CPU ms | Cycles M | Peak WS MiB | Peak commit MiB | Extra B |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Frozen | 252.05 | 38.75 | 110.12 | 140.62 | 322.78 | 7.72 | 5.50 | 0 |
| Direct | 259.65 | 39.61 | 110.40 | 140.62 | 321.48 | 7.59 | 5.24 | 0 |
| Rows ×1 | 370.05 | 43.59 | 114.81 | 140.62 | 334.20 | 7.69 | 5.41 | 7,168 |
| Rows ×32 | 239.60 | 42.82 | 114.10 | 140.62 | 329.20 | 7.69 | 5.41 | 7,168 |
| Atoms ×1 | 936.00 | 171.05 | 240.73 | 265.62 | 622.36 | 10.21 | 9.25 | 2,097,280 |
| Atoms ×4 | 438.95 | 67.05 | 138.26 | 171.88 | 384.99 | 10.39 | 9.23 | 2,097,280 |
| Atoms ×8 | 317.30 | 42.94 | 113.15 | 140.62 | 332.87 | 10.15 | 9.20 | 2,097,280 |
| Atoms ×16 | 260.80 | 33.41 | 103.69 | 140.62 | 307.84 | 10.16 | 9.20 | 2,097,280 |
| Atoms ×32 | 224.35 | 27.23 | 97.69 | 125.00 | 292.95 | 9.60 | 8.24 | 2,097,280 |
| Frozen table | 240.30 | 32.34 | 104.15 | 132.81 | 308.95 | 7.53 | 5.30 | 0 |
| Direct table | 236.75 | 35.35 | 105.40 | 140.62 | 311.18 | 7.50 | 5.30 | 0 |
| Table atoms ×32 | 219.55 | 27.18 | 97.35 | 125.00 | 292.58 | 9.41 | 8.06 | 2,097,280 |
| QuickJS-NG | 108.05 | 25.46 | 117.85 | 140.62 | 325.81 | 12.39 | 10.18 | 0 |

### Direct visitor sensitivity

The separate profile matrix keeps preparation off for both Rust builds.
The Rust probes reversed both stride and width order in eight additional
trials using four different seeds. C retained its original input order. Each ratio is updated time
divided by frozen time. Lower is better.

| Profile | Layout | Small scan | Small reversed | All scans | All six phases | CPU cycles |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Balanced | Mixed | 1.023 | 1.012 | 1.010 | 1.000 | 0.988 |
| Balanced | Packed | 1.029 | 1.021 | 1.020 | 0.999 | 0.996 |
| Balanced | Wide | 1.014 | 1.018 | 1.058 | 1.011 | 1.004 |
| Compact | Mixed | 1.025 | 0.993 | 0.999 | 0.998 | 0.991 |
| Compact | Packed | 1.009 | 1.014 | 0.991 | 0.987 | 0.984 |
| Compact | Wide | 1.031 | 1.032 | 1.031 | 1.009 | 0.975 |
| Throughput | Mixed | 1.001 | 1.007 | 1.000 | 0.987 | 0.987 |
| Throughput | Packed | 1.013 | 1.003 | 1.005 | 1.000 | 0.988 |
| Throughput | Wide | 1.025 | 0.991 | 1.040 | 1.010 | 1.011 |

Of 306 mutable-heap scans, 81 had a lower paired median than
frozen and 0 beat the native control. Including the optional table,
3 individual phase or total ratios exceeded 1.15 in the initial eight,
the four held-out and the eight reversed trials. A change in timing order
can influence near ties.

### Where binding pays off

Use direct traversal for a single pass. Rebuilding the binding for every
pass increased the median Mixed scan time to 4.41 times the frozen median. The first
tested reuse count to improve the full scan was 16. Small objects improved only at
32 passes in the initial sweep. These thresholds depend on the input and the
available memory. They are not automatic dispatch rules.

With 32 passes per binding, Mixed reduced paired scan time by 29.8%
and total time by 11.2% versus frozen. It reduced cycle count by 8.8%.
The scan improved in 33 of 34 width and stride combinations. It beat
QuickJS-NG in only one. The paired sum across widths was 1.077 times
QuickJS-NG scan time, while the eight small cases cost 2.124 times
as much. Setup and mutation performance contributed to a six-phase
ratio of 0.828. This ratio cannot predict interpreter performance.

The bound view consumed up to 8,704 additional bytes for small inputs
and 2,097,280 bytes across all widths. Peak working set increased by
24.2% versus frozen in the paired trials. The direct store retained
9,854 bytes per receiver on average across widths, compared with 9,926
before and 18,055 for the native control. These are estimates of owned
capacity after edits. They exclude temporary views and process overhead.

### Small-object sensitivity

An additional eight paired trials used four new seeds with the stride
order reversed during concurrent functional builds. The native reference
kept its original case order. Results were matched by width, stride and
digest. This check changes both seeds and load, so it does not isolate
the effect of stride alone.

| Binding reused 32 times | Initial small | Check small | Initial all | Check all |
| --- | ---: | ---: | ---: | ---: |
| Mixed | 0.911 | 1.006 | 0.702 | 0.703 |
| Packed | 0.903 | 1.011 | 0.727 | 0.709 |
| Wide | 0.774 | 0.713 | 0.757 | 0.747 |

Ratios compare with the frozen direct scan. In the initial Mixed run,
four properties with stride 7,919 cost 1.837 times the frozen scan.
In the additional check, both strides cost about 1.5 times the frozen
scan at that width. The small-object saving for Mixed and Packed did
not reproduce. Keep the one-pass API as the default and budget explicitly
for binding when a workload will reuse the result.

### Remaining construction costs

| Profile | Layout | Width | Stride | Initial | Held out | Reversed | Paired vs QuickJS-NG |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Throughput | Packed | 13 | 7,919 | 1.417 | 1.281 | 1.260 | 0.636 |
| Balanced, table | Wide | 33 | 1 | 1.252 | 1.247 | 1.283 | 0.719 |
| Compact | Wide | 5 | 1 | 1.262 | 1.176 | 1.156 | 1.358 |

The first three ratios compare against the corresponding frozen profile.
Changing stride at the same width removed the sustained regressions in
all three cases. Initial receiver storage fell by one or two bytes on
average in those cases. Construction runs before binding, so preparation
cost cannot explain these results. The cause remains unresolved.

### Code and regression checks

The two object modules grew from 1,634 to 1,832 nonblank source lines
excluding full-line comments and trailing test modules. Counts of control
flow keywords grew from 154 to 169. The native numeric digest has 14 such
lines and three keywords. It omits identity resolution and most object
logic, so this count covers only the comparison loop. The PE code size of
the Balanced probe grew from 326,656 to 338,432 bytes. The native probe
contains 774,144 bytes of code including engine routines. These sizes
measure complete probe binaries with different link dependencies.

A separate lifecycle test of 4,096 receivers measured synchronized and
staggered growth. With Mixed, the median of the per-run frame P99s for
synchronized growth rose from 1.006 ms to 1.060 ms, against 4.154 ms for
QuickJS-NG. For staggered growth it fell from 0.124 to 0.120 ms, against
0.326 ms for QuickJS-NG. These measurements cover direct operations.

In a separate 21-operation control, the geometric means of paired summed
operation times and process cycles relative to frozen were 1.006 and 1.004 in the first
eight trials, then 1.013 and 1.007 in the four held-out trials.
Multiplication, division and remainder took 1.005, 1.008 and 1.002 times
the frozen time and 0.616, 0.343 and 0.286 times the native time.
