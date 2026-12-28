# Borrowing slots and scanning live receivers

[Measurement options](MEASUREMENTS.md#separating-traversal-costs) · [Previous direct visitor](FIELD_REFS.md)

## Choose the lifetime first

| Request | Entry point | Work and constraints |
| --- | --- | --- |
| A single receiver, subset or arbitrary order | [scan(id)](../types/object/src/flexible.rs) | Check the receiver on entry. A held view can be reused until mutation. |
| All live receivers in physical order | [scans()](../types/object/src/flexible.rs) | Walk the arena once, including vacant slots. Yield the current identity and its borrowed scan together. No receiver list is built. |
| A named field | [Fields::get_ref](../types/object/src/lib.rs) or [dictionary lookup](../types/object/src/dictionary.rs) | Keep the matched key and slot together. Bind the atom only if its payload is needed. |
| An occupied position | [Column::get_ref](../types/value/src/column.rs) or [Array::get_ref](../types/array/src/lib.rs) | Project a number, test for null or undefined, or read the whole scalar. Array holes are distinct from explicit undefined. |

An arena walk has no insertion-order guarantee between receivers. It can
cost more than a list of live handles after extensive deletion. Field order
within each receiver is unchanged. A scan visits the shared prefix, the
ordered slot log and private additions. A bound check on the prefix skips
log tombstones and covers the matching cell. The short move list has a
fixed maximum size. Traversal takes linear time in the ranges visited and
constant auxiliary space. An early error stops the visit immediately.

[FieldRef](../types/object/src/lib.rs) borrows a [CellRef](../types/value/src/storage.rs).
Binding a name through `atom` or `table_atom` returns the checked payload
and cell without storing either in the descriptor. Name lifetimes remain
independent of the value owner. Reject stale, foreign and symbol identities.
Use the append-only table only when names live for the lifetime of the
registry. A packed number that needs an escape must resolve in its own
directory. No call-site cache, extra slot or persistent address is needed.

## Measurements

Windows x86-64 release, Rust 1.95.0, general paths, Balanced, four inline
cells and four shared continuations. QuickJS-NG 0.18.0 used MSVC /O2.
The baseline already used the direct field visitor. Both programs ran
serially on one logical CPU under shared background load, without bytecode
or a call-site inline cache. Rust checks live identities and the C adapter
reads the stored atom ID. Both check numeric values and fold identical
keys and bits. Prior correctness reads can warm data.

For the split deletion workload each launch sweeps 17 widths (1–4096)
and two key strides (1 and 7919). Each process pair reverses launch order
with a common seed, incrementing by 137132 per pair. The main, reverse,
alternate distribution and repeated suites start at 3184967, 7932617,
5310091 and 1714969. Times are medians of per-process sums. Small covers
widths 1–4 with 128 objects per width and stride. Each scan in the main
table starts from the requested handles. The repeated series performs
32 passes and checks the handles on each pass.

| Layout | Small once, µs | All once, µs | Small repeated, µs | All repeated, ms |
| --- | ---: | ---: | ---: | ---: |
| Baseline Mixed | 8.65 | 1177.85 | 241.05 | 35.79 |
| Mixed | 9.00 | 1141.40 | 229.15 | 33.55 |
| Baseline Packed | 8.30 | 1168.40 | 241.55 | 35.74 |
| Packed | 8.65 | 1142.30 | 228.10 | 33.61 |
| Baseline Wide | 8.10 | 1213.40 | 214.15 | 34.95 |
| Wide | 8.10 | 1079.40 | 220.95 | 32.76 |
| QuickJS-NG | 4.10 | 765.05 | 102.30 | 23.65 |

Across 16 launches, 18/34 Mixed, 19/34 Packed and 26/34 Wide cases
improved by paired median. QuickJS-NG led all 34 scan cases for every
layout. The paired Mixed small ratio was 1.058 with a descriptive
95% interval of 0.976–1.061 from 1600 resamples of complete launch
pairs. The Packed small interval was 1.006–1.052. With reversed widths
and strides (10 launches), small Mixed went from 8.45 to 8.35 µs and
Packed from 8.10 to 8.50 µs. The small-object gap remains open.

Ten separate launches with identical live sets compared handle order
against a physical scan. Small Mixed went from 8.70 to 7.95 µs,
Packed from 8.45 to 8.05 µs and Wide from 7.90 to 7.60 µs.
The fixture creates receivers in arena order and removes no receiver.
A second distribution used 2048 receivers per width with overlapping
17-key edit streams. Small Mixed by handle rose from 121.20 to 126.15 µs
versus 151.50 µs for QuickJS-NG. Width one alone remained slower at
25.35 versus 11.00 µs. A change in the distribution changes the ranking.

With append-only names the small Mixed aggregate fell from 7.75 to
7.35 µs and Wide from 7.50 to 7.05 µs. The all-width Wide result rose
from 843 to 899.2 µs. Registry choice must respect name lifetime.

In a separate Rust-only test, 2048 shuffled views of 0–7 properties held
numbers, null, undefined and booleans. Across 16 launches of 256 replays
the direct projection cost in ns per receiver fell from 18.95 to 10.74
for Wide, 12.01 to 11.25 for Mixed and 11.99 to 11.72 for Packed.
The view buffer stayed at 32768 bytes. Full scalar replay regressed for
Mixed (13.00 to 14.36 ns) and Packed (13.04 to 17.58 ns). These are
amortized replay costs, excluding setup.

## Process and storage costs

The six timed phases include build, first and second edit, later edits,
scan and lookup. CPU and peak memory cover the entire process including
setup and validation. CPU time has coarse resolution. Cycle counts come
from the process counter. Retained bytes are means of per-receiver
estimates across widths and strides, excluding registries and receiver
lists. The C estimate counts property and hash buffers without headers.

| Single-pass workload | Six phases, ms | CPU, ms | M cycles | Peak working set, MiB | Peak commit, MiB | Retained B |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Baseline Mixed | 66.37 | 93.75 | 214.46 | 7.65 | 5.37 | 9854 |
| Mixed | 67.31 | 93.75 | 215.33 | 7.66 | 5.37 | 9854 |
| Baseline Packed | 67.00 | 93.75 | 212.82 | 7.66 | 5.37 | 9854 |
| Packed | 67.34 | 93.75 | 222.42 | 7.66 | 5.37 | 9854 |
| Baseline Wide | 67.32 | 93.75 | 215.76 | 8.36 | 6.20 | 14328 |
| Wide | 67.76 | 93.75 | 214.65 | 8.36 | 6.19 | 14328 |
| QuickJS-NG | 87.83 | 109.38 | 251.49 | 12.18 | 10.02 | 18055 |

The edit-heavy aggregate rose slightly against the baseline in all three
layouts. Scan improvements alone do not establish a whole-process CPU win.
Across eight production files the nonblank line count excluding full-line
comments and trailing test modules rose from 4796 to 4856. Counts of if,
for, match, loop, while and switch stayed at 422. The flexible module fell
from 1078 to 1043 lines. The C digest alone has 14 lines and three control
keywords, excluding object storage and identity management. The one-pass
probe PE code section went from 350720 to 345088 bytes. The reference
image includes engine code (774144 bytes). These scopes differ.

A second 16-launch replay confirmed the full-scalar cost for Packed
(11.82 to 16.21 ns) and Mixed (11.59 to 12.87 ns). Moving handle
decoding into a separate function improved Packed but hurt Mixed.
The shared decoder stays in place. A separate helper for contiguous
runs between recent edits also lost time in all three layouts.

## Other consumers

A separate release probe used 256 mixed operands, 8192 warm-up reads
and 262144 measured reads per task in 12 process launches. A stride of
197 cycles through all positions. Inputs include strings, integers,
booleans, null, undefined and numbers including negative zero.
The result checksum agrees for full decoding and numeric projection.
The time below is the median in ns per operation for Mixed. This
Rust-only diagnostic has no corresponding C workload.

| Operation | Baseline | Current full API | Current projection |
| --- | ---: | ---: | ---: |
| [Truth](../ops/src/lib.rs) | 4.976 | 3.342 | — |
| Strict equality | 8.396 | 6.066 | — |
| Value column | 1.710 | 1.712 | 1.107 |
| Dense array | 1.778 | 1.783 | 1.221 |
| Shared shape | 2.710 | 2.653 | 2.492 |
| Private dictionary | 2.668 | 2.694 | 2.737 |

String length, string equality and integer resolution already check
ownership. These operations now do that work once. Mixed-type comparisons
still validate both operands. Operations that can reenter through a host
callback retain their validation boundaries. Keep full dictionary reads
when the caller needs a scalar. The projection alone showed no consistent
advantage for a Mixed dictionary.

- [Typed views](../types/typed/src/lib.rs) already lend checked lanes.
  Reuse a borrowed lane span across repeated reads of the same type.
- [String storage](../types/string/src/store.rs) and [integer magnitudes](../types/magnitude/src/lib.rs)
  already expose borrowed data. Keep the backing storage alive during a scan.
- [Maps and sets](../types/collection/src/lib.rs) need live identity and
  content checks on key matches. A borrowed value alone cannot prove that
  a referenced object or key is still live.
- [Number operations](../types/number/src/numeric.rs) already support
  projected operands. Inspect coercion requirements before choosing these
  helpers. A borrowed numeric projection cannot invoke user code.
