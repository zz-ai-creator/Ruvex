# Adaptive own-property storage

[Object API](../types/object/src/adaptive.rs) · [Shared implementation](../types/object/src/flexible.rs) · [Probe](../benchmarks/types/field_driver.rs)

Use `adaptive::Objects::<Wide>::new(domain, limits)` for canonical non-index names
with unknown layout diversity. This independent storage experiment covers own data
properties. It does not execute JS, model descriptors or handle prototype lookup.

| Store | Suitable workload | Contract |
| --- | --- | --- |
| `object::Objects` | Stable layout identities | Immutable historical shapes |
| `flexible::Objects` | Common construction order and local edits | All shareable continuations within quotas, zero inline cells by default |
| `dictionary::Dictionary` | Independent tables and frequent edits | Per-receiver lookup tables and shared value capacity |
| `adaptive::Objects` | Shared prefixes followed by divergent names | Bounded sharing, local order and private suffixes |

## Transitions

The adaptive alias configures the flexible store. It uses four inline cells
and admits the first four distinct forward edges at each prefix. The two
const parameters are independent. The parent edge is excluded. Existing
transitions remain usable at the cap. A new branch beyond it takes the
private path before any descriptor fork. A zero branch budget disables
admission. The cap bounds local diversity only. Global shape and key budgets
still apply, including to deep single paths. Encounter order matters and an
already-private receiver does not automatically relearn popular prefixes.

`mode(id)` reports shared, reordered or private storage. A nonterminal
deletion can change the order locally. A new name after reordering can
reuse the released value slot. The private index stores names and slot
numbers over the same receiver. There is no second receiver arena or
whole-object transfer to the standalone dictionary. Value growth and
compaction can still relocate a buffer. Empty receivers reset to shared.
Failed operations preserve visible keys, order and roots.

Private edit records share a dense directory. A record carries the live
receiver handle to repair its index when a removal moves the last record.
The directory releases its buffer once empty. See [lifecycle costs](LIFECYCLE.md)
for first exchanges, sustained edits and the memory trade-off.

For the subsequent capacity comparison and cache controls, see [Capacity and reuse](CAPACITY.md).

## Method

The reference is revision `ed162bd`. QuickJS-NG 0.18.0 uses an external C
driver with private ordinary shapes, internal own-property helpers and
floating-point values. The Rust arms use optimized general builds with
specializations disabled. Identical plans and atom IDs drive each arm.
The object drivers use Rust `-O` and MSVC `/O2`. Eight rounds pair forward
and reverse execution for seeds 271828183, 391889, 77393 and 113777.
The last two seeds provide a separate regression check. Each process runs
on the same logical processor. Other functional workloads can introduce
noise. Small differences are inconclusive.

Run the Rust side from the Foundations workspace with the atom base
reported by the matching reference. The example uses 589. The two
environment variables are compile-time probe inputs.

```sh
FIELD_INLINE=4 FIELD_BRANCHES=4 cargo run --offline --locked --release \
  -p foundation-probe --features diagnostic-general --bin flexible -- \
  271828183 589 --sharing wide
```

Omit `FIELD_BRANCHES` for unrestricted Flexible. Compare `FIELD_INLINE`
values 0, 1, 2 and 4. The standalone `field_mutation` and `dictionary`
drivers accept the same command arguments. Use `wide`, `packed` or `mixed`.
The external reference driver needs the same sharing workload for the new
flag. The ordinary differential suite retains its original input protocol.

- `--growth` measures setup and each of 33 successive writes to 4,096 rows.
- `--mixed-growth` and `--mixed-holdout` build 2,048 receivers per case
  with shuffled lengths up to 2, 8, 32 or 128. The holdout changes key order.
- `--split-delete` uses 32 to 128 receivers per case at 17 widths and two
  strides. Each deletion reinserts the same name. The six phases are build,
  first, second, later, scan and read. Setup is outside these phases.
- `--sharing` varies width (2, 4, 16, 64), distinct layouts (1, 2, 4, 256)
  and fresh-name swaps per receiver (0, 1, 16) over 256 receivers.
  Key plans differ at the midpoint. Columns after width, groups and edits
  give setup, first write, remaining writes, overwrite and edit nanoseconds,
  bytes per receiver before and after edits, and three ordered checksums.
  The driver also verifies every final key, value and lookup against the plan.
  Zero-edit timings are excluded.

## Capacity and dispatch

Median nanoseconds per receiver in the frozen Wide growth sweep, six rounds.
Setup includes creation. Each write measures a separate pass.

| Inline cells | Setup | First | Second | Third | Fourth | Fifth | Retained B after first |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 55.69 | 49.44 | 78.65 | 83.12 | 9.25 | 110.41 | 105 |
| 1 | 49.11 | 10.25 | 49.51 | 79.74 | 8.92 | 101.55 | 89 |
| 2 | 62.39 | 10.31 | 8.28 | 64.84 | 8.95 | 110.17 | 97 |
| 4 | 77.97 | 11.02 | 8.26 | 7.97 | 7.74 | 75.88 | 129 |

An isolated Wide cell pass measured 43.01 ns to reserve the first heap
slot and 1.46 ns for a prepared write. Four inline slots measured 0.51
and 0.79 ns. At four slots, using distinct first keys instead of one shared
key raised the frozen first assignment from 8.79 to 254.77 ns. This last
contrast includes root index growth, insertion and creation of 4,096
layouts. Independent passes are not additive. Inline storage increases
empty receiver costs and merely moves the first spill.

With four inline cells throughout, separating general writes from a cached
append measured 0.801× frozen mixed build time across layouts. A direct
inline-slot variant measured 0.740× but first reinsertion was 1.081× in
a shorter screen. Marking the general path cold measured 0.849× build
time. The selected implementation keeps one checked append routine and
outlines general writes without a cold hint. The sharing sweep measured
16.42, 15.27 and 14.59 ms at branch limits 1, 2 and 4 respectively in Wide.

## Results

Medians of per-run phase sums in milliseconds. Separate process measurements
include initialization, validation and teardown. Cycles are in millions.
CPU time is quantized and particularly coarse in short processes. Peak WS
and commit are in KiB. Retained bytes are the mean of the per-case values
after the workload. Rust includes arena capacity and layout metadata. C
counts property and shape buffers without object headers. Use process
memory as a second measure. Neither measure isolates allocator overhead.

| Suite | Wide store or C reference | ms | M cycles | CPU ms | Peak WS | Peak commit | Retained B/row |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Mixed lengths | Frozen Flexible N=0 | 12.160 | 45.46 | 15.62 | 6976 | 4550 | 544 |
| Mixed lengths | Frozen Flexible N=4 | 8.736 | 37.18 | 15.62 | 7106 | 4692 | 570 |
| Mixed lengths | Shape | 11.357 | 43.03 | 15.62 | 9726 | 9906 | 1002 |
| Mixed lengths | Dictionary | 14.461 | 51.57 | 31.25 | 11994 | 13894 | 1601 |
| Mixed lengths | Flexible N=4 | 7.631 | 34.41 | 15.62 | 7118 | 4692 | 570 |
| Mixed lengths | Adaptive | 7.474 | 34.50 | 15.62 | 7118 | 4688 | 570 |
| Mixed lengths | QuickJS-NG | 15.770 | 70.24 | 31.25 | 11696 | 9474 | 796 |
| Holdout | Frozen Flexible N=0 | 11.997 | 46.19 | 15.62 | 7008 | 4620 | 544 |
| Holdout | Frozen Flexible N=4 | 8.790 | 37.61 | 15.62 | 7120 | 4768 | 570 |
| Holdout | Adaptive | 7.553 | 35.18 | 15.62 | 7132 | 4766 | 570 |
| Holdout | QuickJS-NG | 16.397 | 72.45 | 31.25 | 11762 | 9470 | 796 |
| Sharing | Frozen Flexible N=0 | 22.043 | 83.43 | 31.25 | 5956 | 4132 | 996 |
| Sharing | Frozen Flexible N=4 | 18.509 | 73.58 | 31.25 | 5936 | 3952 | 1012 |
| Sharing | Shape | 22.476 | 83.00 | 31.25 | 10354 | 9252 | 1361 |
| Sharing | Dictionary | 10.595 | 50.45 | 15.62 | 5378 | 3134 | 904 |
| Sharing | Flexible N=4 | 18.323 | 73.28 | 31.25 | 6110 | 4104 | 1012 |
| Sharing | Adaptive | 14.314 | 62.67 | 15.62 | 5090 | 2716 | 745 |
| Sharing | QuickJS-NG | 14.345 | 61.80 | 31.25 | 6596 | 4292 | 895 |
| Split | Frozen Flexible N=0 | 131.364 | 378.28 | 171.88 | 9224 | 6716 | 14371 |
| Split | Frozen Flexible N=4 | 120.123 | 349.14 | 156.25 | 8910 | 6544 | 14401 |
| Split | Shape | 161.095 | 460.92 | 203.12 | 33148 | 31626 | 101887 |
| Split | Dictionary | 100.384 | 290.87 | 125.00 | 10208 | 8846 | 19478 |
| Split | Flexible N=4 | 122.355 | 353.26 | 156.25 | 8932 | 6544 | 14401 |
| Split | Adaptive | 121.254 | 348.20 | 148.44 | 8928 | 6546 | 14401 |
| Split | QuickJS-NG | 125.803 | 345.75 | 156.25 | 12686 | 10426 | 18055 |

The highly divergent group alone fell from 8.63 ms and 2,070 B per
receiver at frozen N=4 to 4.76 ms and 1,001 B. QuickJS-NG used 3.56 ms
and 895 B. The standalone dictionary remains a strong option for known
edit-heavy workloads. For the split workload, Packed and Mixed took
135.17 and 135.08 ms with 9,926 retained bytes per receiver. Both lost
time relative to Wide while reducing memory.

### Remaining costs

Of 1,584 phase comparisons across all three layouts, 861 had a paired
median time ratio below one against QuickJS-NG. None of 102 scans or
144 overwrites led. Median ratios across those cases were 2.71× and
3.22×. Rust resolves live atom handles while scanning. The C probe reads
the stored token. C overwrites a known numeric property after lookup,
while Rust uses checked general assignment. The ratios include these
differences. They do not establish a language-level speed ratio.

Against frozen N=0, 71 phase comparisons exceeded 1.15× on both seed
pairs. Against frozen N=4 there were 61. These counts overlap. Setup
dominates both lists. Empty rows pay for local storage and allocation
history can affect subsequent setup even with identical row types.
One fresh swap at width 64 with 256 distinct layouts reached 21.00×
the C time in Packed. The private suffix fills 32 entries before the
first prefix deletion. A reusable value cell does not provide space
for a new name in a full ordered index. In Wide the retained increase
for that swap was 505 B per row. At widths 63, 64 and 65, the batch
took 86.05, 75.55 and 9.35 microseconds. At 65 the suffix had already
grown during construction. The adjacent-width check used six rounds.
The result supports reviewing growth in the ordered suffix separately.
No width-specific rule was added.

### Independent controls and source cost

The 2,048-item system check retained all 21 rows per layout. Geometric
means of paired medians with equal layout and seed weights were 1.0003×
elapsed and 1.0006× cycles. The second seed pair gave 1.0004× and 1.0046×.
The independent one-live-result multiplication, division and remainder
controls measured 0.995×, 0.999× and 1.000× frozen time, respectively,
and 0.610×, 0.335× and 0.281× QuickJS-NG time.

Object implementation files rose from 2,328 to 2,394 nonblank,
noncomment lines before test modules. Counts of `if`, `for`, `match`,
`loop`, `while` and `switch` rose from 221 to 226. The seven sampled
C helpers for shape preparation, cloning, resizing, compaction, addition,
lookup and deletion total 303 lines and 42 such tokens. The C sample
excludes its surrounding engine. The source counts depend on scope and do not measure cyclomatic complexity.
