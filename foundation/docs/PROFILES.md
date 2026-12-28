# Capacity profiles

[Runtime snapshot](FROZEN.md) · [Earlier capacity measurements](CAPACITY.md) · [Object layouts](ADAPTIVE.md)

Choose a policy when creating a population of owners. The type parameter
defaults to `Balanced`. It adds no per-instance mode field. Length, value
encoding, ordered iteration, quota checks and publication rules are shared.
A profile changes physical reservations and when an edit log is repacked.
It cannot predict which workload will be fastest or guarantee a memory cap.

```rust
use ruvex_kernel::{array, collection, object::adaptive, value::Packed};

type Batch<'d> = adaptive::Objects<'d, Packed, 4, 4, adaptive::Throughput>;
type Elements<'d> = array::Array<'d, Packed>;
type SmallMaps<'d> = collection::Map<'d, Packed, collection::Compact>;
```

## Selection

| Owner or operation | Compact | Balanced | Throughput |
| --- | --- | --- | --- |
| Adaptive or flexible receiver arena, initial slots | 1 | 16 | 32 |
| Four inline object cells, first spill with 8 or 16 byte cells | 6 | 8 | 16 |
| Private suffix log on index growth | Live requirement | Two-thirds load ceiling | Bucket count |
| Dead fraction eligible for packing at refill | 1/4 | 1/2 | 1/2 |
| Dense append reservation floor | One slot for a singleton, then the Balanced minimum | At least 4 cells and 48 bytes | 8 cells |
| Map and Set initial rows | 1 | 1 | 4 |
| Map and Set preferred payload floor | 0 B | 32 B | 64 B |

- Use **Throughput** for long runs of appends. It can move work to the
  first spill. Test small owners separately before using it for a whole store.
- Use **Balanced** for mixed lifetimes, occasional edits and unknown lengths.
  A small object store can retain more arena slots than the earlier four-slot
  minimum. Consider Compact for many independent stores with few objects each.
- Use **Compact** for retained populations where idle capacity matters. The
  general growth rule takes at most a half step and stops at the next power
  of two unless a larger request is mandatory. More copying and index rebuilds
  are possible. A smaller reservation can increase peak allocator use.

[Growth](../runtime/memory/src/profile.rs) clips soft preferences to the
logical limit and addressable size. Object spill preferences cap the extra
floor at 256 bytes. [Tail](../runtime/table/src/edits.rs) keeps three names
inline and packs holes whenever the index grows. Deletion and value slot
recycling preserve insertion order. [Arrays](../types/array/src/lib.rs)
keep their logical dense extent independent of capacity, including sparse
admission under a tight quota. Sparse key/value pairs grow together.
[Collections](../types/collection/src/lib.rs) keep payload and index
reservations separate. Shape and dictionary stores remain independent.

## Reproduction

Use a locked release build from the Foundations workspace. Set
`FIELD_INLINE=4` and `FIELD_BRANCHES=4` for the object probe. Build once
with `diagnostic-general`, then separately with `diagnostic-general,bench-compact`
and `diagnostic-general,bench-throughput`. The flags select only probe types.
Enabling both selects the default for all-features correctness checks.

```sh
FIELD_INLINE=4 FIELD_BRANCHES=4 cargo build --offline --locked --release -p foundation-probe --features diagnostic-general --bin flexible --bin array_group --bin ordered_storage
```

Run `flexible SEED 589 MODE LAYOUT` with `--sharing`, `--growth`,
`--extended-growth`, `--mixed-growth`, `--mixed-holdout` and `--split-delete`.
Use `array_group SEED --boundary LAYOUT` and `ordered_storage SEED MODE LAYOUT`
with modes 0 through 7. Layouts are wide, packed and mixed. Keep reference
binaries separate. The [native control protocol](CAPACITY.md#cache-boundary)
requires matching external drivers. QuickJS-NG 0.18.0 used MSVC /O2 on x64.
The object driver uses private shapes and pre-created atoms. Ruvex shares
prefix transitions. Neither side caches a property offset at the access site.
No VM or JavaScript execution is measured.

The original control is 0f0cd2b. Frozen is the immediately preceding
[capacity implementation](CAPACITY.md). Compare all three profiles
against both controls and QuickJS-NG. Each seed runs in randomized and
reversed order on one logical processor under shared load. Main seeds are
271828183, 391889, 77393 and 113777. Repeat seeds are 45379 and 37759.
The selection column uses Throughput for both sustained append sweeps
and Balanced elsewhere. It is a deployment example with fixed choices
per workload family. It never switches by width, layout, or observed timing.

## Measurements before the [lifecycle changes](LIFECYCLE.md)

Elapsed ratios use the median sum of timed phases per pass, excluding
zero-edit churn. For each family, divide like layouts and take the
geometric mean. The summary gives each of the eight families equal weight.
Lower is better. One C control serves all three layouts. Each of the
480 inputs per pass matched across all arms. There were 12 passes and
86,400 Rust-to-C row checks, including the two controls.

### Profile ratios relative to frozen


| Choice | Time | Repeat time | Cycles | Retained | Peak working set | P99 | Max |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Compact | 1.406 | 1.406 | 1.221 | 0.873 | 0.908 | 1.357 | 1.544 |
| Balanced | 1.023 | 1.030 | 1.011 | 0.989 | 0.986 | 1.007 | 1.054 |
| Throughput | 0.960 | 0.963 | 0.981 | 1.027 | 1.053 | 1.010 | 1.139 |
| By use | 1.000 | 1.009 | 1.004 | 0.989 | 0.985 | 1.016 | 1.086 |


The next table uses QuickJS-NG as denominator. Peak and percentile
ratios compare batch durations within each family. Growth latency excludes
setup. Retained bytes sum the reported storage within each family, using
only the last step of each sequential sweep. The two engines count
different metadata. These estimates do not represent simultaneous live
allocations.

| Choice | Time | Repeat time | Cycles | Retained | Peak working set | P99 | Max |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Original | 0.569 | 0.574 | 0.762 | 0.547 | 0.600 | 0.632 | 0.613 |
| Frozen | 0.538 | 0.542 | 0.745 | 0.555 | 0.613 | 0.619 | 0.606 |
| Compact | 0.757 | 0.762 | 0.910 | 0.485 | 0.557 | 0.840 | 0.935 |
| Balanced | 0.551 | 0.558 | 0.753 | 0.549 | 0.605 | 0.623 | 0.638 |
| Throughput | 0.517 | 0.521 | 0.731 | 0.570 | 0.645 | 0.626 | 0.690 |
| By use | 0.538 | 0.547 | 0.749 | 0.549 | 0.604 | 0.629 | 0.658 |


### Family detail

The first three columns are elapsed ratios against frozen. The remaining
columns describe the fixed selection by use.

| Family | Compact | Balanced | Throughput | By use | Repeat | By use vs NG | Cycles vs frozen | Bytes vs frozen | P99 vs frozen |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Sharing and churn | 1.145 | 0.990 | 0.971 | 0.990 | 1.012 | 0.989 | 0.998 | 1.000 | 0.963 |
| 33 appends | 1.392 | 1.073 | 0.961 | 0.961 | 0.980 | 0.396 | 0.996 | 1.000 | 1.023 |
| 96 appends | 1.238 | 1.006 | 0.936 | 0.936 | 0.954 | 0.245 | 0.984 | 1.000 | 1.031 |
| Mixed lengths | 1.511 | 1.045 | 0.951 | 1.045 | 1.044 | 0.393 | 1.024 | 0.967 | 1.071 |
| Mixed alternate order | 1.569 | 1.061 | 0.970 | 1.061 | 1.076 | 0.391 | 1.038 | 0.967 | 1.074 |
| Edits, scan and read | 1.035 | 0.987 | 1.030 | 0.987 | 1.009 | 1.033 | 0.975 | 0.998 | 0.944 |
| Arrays | 2.320 | 0.994 | 0.932 | 0.994 | 0.981 | 0.711 | 0.996 | 1.000 | 0.962 |
| Map and Set | 1.358 | 1.033 | 0.933 | 1.033 | 1.022 | 0.649 | 1.026 | 0.984 | 1.069 |


### Process and phase peaks

Main pass only. CPU time and cycles are medians of sums across the 15
processes per layout and trial. They include initialization, validation
and output. CPU accounting is coarse. Peak working set and the longest
individual timed phase are absolute maxima across the main series,
including setup. Measurements are sensitive to other activity.

| Choice | CPU ms | Million cycles | Max working set MiB | Longest phase ms |
| --- | ---: | ---: | ---: | ---: |
| Original | 726.6 | 1662.1 | 19.02 | 14.015 |
| Frozen | 718.8 | 1643.0 | 19.04 | 14.082 |
| Compact | 890.6 | 2040.6 | 13.02 | 32.062 |
| Balanced | 718.8 | 1663.4 | 19.02 | 14.036 |
| Throughput | 695.3 | 1605.7 | 27.09 | 15.053 |
| QuickJS-NG | 906.2 | 2030.8 | 27.86 | 12.99 |
| By use | 718.8 | 1652.7 | 19.02 | 14.036 |


### Regression review

Each case uses paired elapsed ratios. A persistent loss exceeds 1.15
in both the eight main trials and the four repeat trials. The historical
27 use the original denominator. The full set contains 1,440 rows
including individual steps, so long sweeps have more weight here than in
the family summary. Raw wins are main-series ratios below one.

| Choice | Persistent of 27 | All vs original | All vs frozen | Wins vs NG |
| --- | ---: | ---: | ---: | ---: |
| Frozen | 19 | 33 | 0 | 1278 |
| Compact | 4 | 330 | 354 | 1129 |
| Balanced | 1 | 18 | 41 | 1257 |
| Throughput | 12 | 43 | 13 | 1282 |
| By use | 11 | 28 | 25 | 1263 |

### Interpreting the differences

The old list is a fixed cohort. Eight historical regressions did not
reproduce on the frozen build. Of the 19 that persisted, 18 fell below
the review threshold with Balanced. The remaining Wide row has four names,
four sharing groups and one exchange. Its paired ratios against original
were 1.200 and 1.182. The main exchange phase took 38.7 microseconds
versus 27.7 originally and 38.3 frozen for a batch of 256 receivers.
Throughput measured 0.966 and 0.930 for the entire row versus original.
That observation alone does not justify a width-dependent policy.

For 4,096 receivers in the 33-append sweep, the median fifth write across
strides, layouts and main trials took 215 microseconds with Balanced
and 324 frozen. The ninth took 450 and 24 respectively because Balanced
spills to eight cells. Throughput took 322 and 21. Its ten historical
fifth-write losses explain the cost of choosing it for sustained growth.
Use a complete append sweep and a peak budget together. Reducing an
individual spike can move it to another step.

Across the full matrix the 18 persistent Balanced losses versus original
were all sharing rows. Relative to frozen the 41 losses include 16 growth
rows, seven sharing rows, eight mixed builds and ten collection cases.
The ninth append is the largest ratio. One-row index growth saves storage
for singleton maps and can add a resize to later inserts. The regular
append path keeps allocation and policy arithmetic in an out-of-line
growth function. An experimental shared-path length hint did not give
a consistent benefit for short mixed owners and was omitted.

Compact is a memory option for idle populations. Its array sweep cost
2.32 times frozen, with the largest append delays at widths seven to
nine. The same executable code had a smaller gap in an earlier screening,
so the measured magnitude may depend on allocator state or system load.
A six-trial follow-up compared the one-cell start to a two-cell minimum.
Elapsed ratios fell from 2.276 to 2.140, but peak working set ratios rose
from 0.657 to 0.771. The extra slot did not remove the delay. Compact
keeps the smaller start. Prefer Balanced or Throughput for repeated growth.

### Independent checks

The 21-component gate at 2,048 items measured 0.990 times frozen for both
elapsed time and cycles in the main and repeat runs. Independent multiply,
divide and remainder measured 0.993, 0.998 and 0.998 times frozen, and
0.614, 0.343 and 0.287 times QuickJS-NG. These controls check for incidental
losses outside the targeted owners. They do not exercise a VM.

The ten affected production files grew from 1,903 to 2,035 nonblank,
noncomment lines before test modules. The count of control keywords
(`if`, `for`, `while`, `loop`, `match`, `switch`) grew from 168 to 177.
All owners share one capacity policy interface and one set of algorithms.
The profile types are sealed. No call-site caches were added.

Debug and Release each passed 147 targeted tests. The collection model
checked 1,248 records, 4,992 digests and seven rejection cases. Differential
checks covered 4,434 rows across object and array implementations. The
workspace graph, 30 tooling tests, Clippy and a wasm32-unknown-unknown
compile check passed. No Wasm execution or ECMAScript coverage change
is claimed.
