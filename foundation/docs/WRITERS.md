# Scoped sequence writers

[Sequence contracts](SEQUENCES.md) · [Owner selection](COLLECTIONS.md)

A storage owner holds initialized elements. A policy decides whether an append
is admissible and how much idle capacity to retain. A writer borrows a
preflighted range. No borrowed writer can transfer or grow the allocation.

| Operation | Entry | Behavior |
| --- | --- | --- |
| Unknown length | `Growable::try_push` | Check the limit as values arrive |
| Existing slice | `BulkWrite::try_extend_from_slice` | One reservation and a copy |
| Generated prefix | `Writable::try_writer` then `try_push` | Check only the unused quota for each item |
| Generated batch | `BatchWriter::fill_with` | Select local or heap storage once and generate the remaining items |
| Shared budget | `ReuseLimits::try_writer` and `reset` | Check the current length on entry and the allocation size on return |
| Ownership transfer | `StdVec::into_vec` | Move the original allocation, preserving length and capacity |
| Page reuse | `PagedVec::clear_retain` | Drop all items and keep a prefix of empty pages within the payload budget |

```rust
use ruvex_sequence::{Error, ReusableVec, Writable};

fn append_samples(output: &mut ReusableVec<u32>, count: usize) -> Result<(), Error> {
    let mut sample = 0_u32;
    output.try_writer(count)?.fill_with(|| {
        sample = sample.wrapping_add(1);
        sample
    });
    Ok(())
}
```

## Lifetime and failure

- A rejected request preserves the live prefix. A partially consumed writer
  keeps completed writes. The same rule applies if a generator unwinds.
  No destructor is required to make the published prefix valid. A writer
  protects its unused capacity even if the owner has room beyond its quota.
- [Standard storage](../runtime/memory/src/standard.rs) owns the sole raw
  vector boundary. Heap writers can hold non-Copy items. Local writers
  borrow initialized slots for Copy items and a separate length. Moving a
  fixed or inline owner still moves the local array.
- [Owned policies](../runtime/sequence/src/owned.rs) travel with BoundedVec
  and ReusableVec. The latter stores the two policy words before the storage
  header. On a 64-bit target the headers occupy 32 and 40 bytes respectively.
  A shared ReuseLimits leaves each StdVec at 24 bytes. Use the owned form
  when every mutation needs to enforce the limit. Direct mutations outside
  the shared policy do not enforce it.
- [Inline storage](../runtime/sequence/src/vector.rs) can spill once during
  admission. Never request a speculative maximum when that would force a
  needless spill. [Pooled storage](../runtime/sequence/src/pooled.rs) stays
  checked out during writing, then returns on drop unless transferred.
- The page budget counts retained payload capacity, excluding the directory.
  Empty pages are invisible to chunk iteration. Ordinary clear releases
  pages. Previous page addresses stay stable across directory growth.
- The [numeric parser](../ops/src/parse.rs) counts every input unit before
  appending at most one byte. Its long-input scratch uses StdVec. The
  independently supplied scratch in `number_with` keeps its own ceiling.
  Neither a size hint nor a rejected suffix can relax input accounting.

## Measurement protocol

The [native driver](../benchmarks/runtime/retention.rs) uses seven width
patterns, four live counts and two release orders. Each process warms up
three groups, then times 65,536 constructions per case. Grouped release
drains the live set. Rolling replacement constructs a new value before
releasing its predecessor. The varying widths are 5, 17, 8, 13, 32, 63, 96
and 128 words. All inputs exceed the four-word inline threshold. No result
here predicts short inline-only performance.

Build the optimized drivers following [the sequence guide](SEQUENCES.md).
Use the same `rustc --edition=2024 -O` settings for each additional
`--cfg` name. The frozen arms use the source at `e5be55c`.
From the repository root, `python -B foundation/tools/retention_pairs.py DIRECTORY --writers --rounds 10`
runs all 17 arms in shuffled and reversed order, validates the complete
case inventory and checksums, and emits raw timing rows. The separate
`transferred` control returns a standard vector after constructing StdVec.
Use the [persistent-owner driver](../benchmarks/runtime/writers.rs)
for repeated clear and fill with a single owner. Build both revisions
with `--cfg baseline` for the identical mode set, then build the new
driver without that flag to exercise the additional operations.

The controls distinguish ordinary push from fallible growth, dedicated
retention from shared limits, and generated batches from streaming.
`checked` and `checked_batch` keep a 128-word ceiling and a 512-byte
idle cap with each standard vector. `shared_std` enforces the same limits
externally. These are the corresponding controls for `reusable`,
`written` and `shared_batch`. Cross-library results compare the same
inputs and live schedule. Allocation and error semantics vary. The
[QuickJS-NG control](../benchmarks/reference/retention.c) grows a native
buffer through `js_realloc_rt` in STREAM mode. It executes no JavaScript.

## Native results

Windows x86-64, Rust 1.95 optimized drivers, SmallVec 1.16.7,
ThinVec 0.2.21 and QuickJS-NG 0.18.0. Ten rounds, each using 18 independent
processes including the transfer control. A compiler or linker was present
at launch for 180 of the 180 processes. One process per probe ran at a
time. Treat small differences as uncertain.

Each time is the median of the ten process means in ns per construction.
CPU cycles per construction and CPU milliseconds include startup and warmup.
WS and commit are process peaks in KiB, not live payload sizes. Build is
the median of three optimized driver builds in ms, including source
dependencies. Vec ships precompiled. The C build includes the engine.
Code reports the linked PE SizeOfCode in bytes. A dash marks a control
without a separate build audit.

| Driver | ns | Cycles | CPU ms | WS | Commit | Build | Code |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Vec | 273.48 | 634.12 | 1016 | 3680 | 808 | 338 | 97792 |
| Vec fallible | 263.8 | 611.49 | 977 | 3684 | 806 | - | - |
| StdVec frozen | 267.73 | 620.68 | 984 | 3680 | 804 | 1222 | 97792 |
| StdVec | 266.43 | 617.72 | 984 | 3680 | 808 | 1445 | 97792 |
| StdVec transferred | 267.83 | 620.85 | 984 | 3680 | 808 | 1893 | 97792 |
| InlineVec frozen | 263.67 | 611.32 | 969 | 3736 | 860 | 1203 | 98816 |
| InlineVec | 257.81 | 597.72 | 953 | 3720 | 864 | 1549 | 98816 |
| SmallVec | 246.84 | 572.4 | 914 | 3718 | 840 | 545 | 99328 |
| ThinVec | 262.11 | 607.6 | 969 | 3724 | 848 | 678 | 99328 |
| QuickJS-NG allocator | 300.19 | 696.12 | 1102 | 4280 | 994 | 12273 | 566784 |
| Vec reused | 38.31 | 91.43 | 141 | 3672 | 794 | 356 | 99328 |
| Vec checked | 55.05 | 130.17 | 203 | 3680 | 818 | - | - |
| ReusableVec frozen | 58.62 | 138.31 | 219 | 3688 | 808 | 1140 | 99840 |
| ReusableVec | 33.28 | 79.74 | 125 | 3688 | 804 | 1460 | 99840 |
| Vec checked batch | 15.71 | 39.09 | 62 | 3686 | 812 | - | - |
| Owned writer | 15.1 | 37.54 | 62 | 3674 | 812 | 1652 | 100864 |
| Vec shared batch | 14.03 | 35.12 | 62 | 3706 | 818 | - | - |
| Shared policy writer | 14.18 | 35.37 | 62 | 3688 | 816 | 1519 | 100864 |

Ratios below use the median of paired process ratios, so dividing the
rounded medians above can give a slightly different answer. Lower is
better. The last two columns count per-case median time ratios over
1.05 and show the maximum. The 5% target applies to comparable contracts.
The unguarded reuse and SmallVec rows show additional context.

| Candidate / reference | Time | Cycles | Over 1.05 of 56 | Worst |
| --- | ---: | ---: | ---: | ---: |
| StdVec / frozen | 0.989 | 0.990 | 0 | 1.016 |
| StdVec / Vec fallible | 1.005 | 1.005 | 0 | 1.042 |
| Transferred / StdVec | 1.011 | 1.011 | 0 | 1.026 |
| InlineVec / frozen | 0.980 | 0.980 | 3 | 1.097 |
| InlineVec / SmallVec | 1.041 | 1.042 | 14 | 1.155 |
| ReusableVec / frozen | 0.571 | 0.580 | 0 | 0.756 |
| ReusableVec / Vec checked | 0.610 | 0.619 | 0 | 0.828 |
| ReusableVec / Vec reused | 0.863 | 0.866 | 5 | 1.131 |
| Owned writer / Vec checked batch | 0.965 | 0.970 | 6 | 1.096 |
| Shared policy writer / Vec shared batch | 1.015 | 1.013 | 3 | 1.080 |

Individual cases exceeding the target remain visible even when the
aggregate is within budget. Time and cycles should be evaluated separately.

The standard owner kept its original growth and transfer implementation.
Isolating growth behind an extra call failed to improve persistent writes.
Checking for a full or exceeded capacity before reserving removed a second
comparison in the tested x86-64 loop. For owned batches, reordering budget
checks alone left time near 19.5 ns. Ordering the policy before storage
reduced this to about 15 ns in a separate layout trial without increasing
header size. These observations are specific to the compiler and target.

### Repeatability and exceptions

The four matched controls (fallible push, owned checked push, owned batch
and shared batch) stayed within 5% for aggregate time and cycles. Of the
224 paired case medians, 215 were within the time target. The three reuse
controls ran for another twelve rounds. Their time ratios in the same order
as the table, excluding the frozen and unguarded comparisons, were 0.631,
0.979 and 1.004. Six individual comparisons exceeded 1.05 in both runs.

| Batch | Words | Live | Release | First | Repeat |
| --- | ---: | ---: | --- | ---: | ---: |
| Owned | variable | 128 | rolling | 1.082 | 1.097 |
| Owned | 128 | 128 | rolling | 1.090 | 1.100 |
| Owned | 128 | 64 | rolling | 1.067 | 1.066 |
| Owned | 96 | 128 | rolling | 1.074 | 1.064 |
| Shared | 64 | 128 | grouped | 1.080 | 1.072 |
| Shared | 64 | 64 | grouped | 1.058 | 1.078 |

Against unguarded Vec reuse, rolling 32 words with one live result
cost 1.131 and 1.099 times as much. Against the matched owner the same
repeat measured 0.647. The largest gap to SmallVec was 1.155 at 96 words
with one rolling result. These cases include moving owners and managing
live results. They do not isolate the cost of the wrapper.

## Persistent owners

Here one owner is cleared before each append, with no move through a
live set. Each process tests 1, 4, 8, 16, 32, 64 and 128 words, warming up
and measuring 131,072 sequences per width. Time and cycle columns are
medians of ten paired ratios for the seven widths combined. The two
rightmost columns show the 128-word medians in ns. The first seven rows
use the same driver source and modes compiled against each revision.
The remaining rows compare current modes in a separate build. The manual
owner controls keep their limits alongside the vector. Retained pages
use an explicit 512-byte payload allowance. The ordinary mode releases
pages on clear.

| Mode | Reference | Time | Cycles | Reference ns | Current ns |
| --- | --- | ---: | ---: | ---: | ---: |
| standard | frozen | 1.043 | 1.040 | 66.48 | 66.94 |
| bounded | frozen | 0.998 | 1.006 | 78.28 | 78.70 |
| reusable | frozen | 1.018 | 1.015 | 73.90 | 75.19 |
| inline | frozen | 0.943 | 0.946 | 120.03 | 104.88 |
| fixed | frozen | 0.344 | 0.365 | 213.82 | 65.48 |
| pages | frozen | 0.990 | 0.987 | 401.27 | 397.65 |
| pooled | frozen | 0.996 | 0.995 | 98.39 | 98.60 |
| bounded | bounded_checked | 0.911 | 0.917 | 84.67 | 78.01 |
| reusable | owned_checked | 0.872 | 0.899 | 85.27 | 73.77 |
| bounded_batch | checked_batch | 1.026 | 1.023 | 13.57 | 13.39 |
| retained | pages | 0.478 | 0.486 | 387.89 | 225.99 |

### Page allocation and short writes

Keeping allocation in the per-item path gave a time ratio of 1.121
against the frozen page driver in a twenty-round recheck. The expanded
driver measured 1.004 with the same library. In six exploratory rounds,
changing only the index comparison or using a conditional page borrow
without separating allocation increased time by more than 50%. The final
implementation borrows the indexed page and keeps allocation and directory
growth in a separate function. Twenty additional rounds measured 0.989
and 1.001 for the two driver builds, with cycle ratios of 0.990 and 1.001.
The six non-paged native drivers rebuilt after this change had identical
executable code section hashes to those used in the native matrix.

Short persistent writes are sensitive to loop layout. Compared with the
frozen implementation, inline storage at 8 and 16 words took 1.331 and
1.534 times as long. The 16-word median rose from 14.10 to 21.45 ns,
while a preflighted batch took 9.00 ns in the expanded driver. The batch
requires knowing the length. These persistent owners had already spilled
during warmup. Initial allocation cannot explain the steady-state gap.
Standard storage also regressed at 8 and 32 words (1.163 and 1.193)
despite unchanged push code. Single-word reuse took 1.186 times as long
(2.35 to 2.76 ns). No width-specific dispatch was added.

## Downstream checks

Three input seeds with twelve rounds each covered 21 operator cases.
Paired time and cycle ratios were 0.979
and 0.980. Decimal parsing at 128 and 1024 input units
measured 0.9219 and 0.9817 respectively.
Another 66 storage cases ran for ten rounds. Checksums and reported
payloads matched. Their process time and cycle ratios were 1.008 and
1.008. These measurements cover independent components only.

## Build and maintenance costs

Four alternating pairs of single-job offline dev builds used separate
output directories. The selected libraries were Memory's consumers
Sequence, Ops, Text, BigInt and Kernel. Each change added a public
identity function to an isolated source copy. Values are median ms,
including Cargo startup. Shared host load limits the precision.

| Step | Frozen | Current |
| --- | ---: | ---: |
| Cold build | 10123 | 10704 |
| Warm build | 122 | 159 |
| Sequence change with consumers | 676 | 696 |
| Ops change with consumers | 369 | 367 |
| Sequence alone after edit | 291 | 298 |
| Ops alone after edit | 669 | 773 |
| Memory change with consumers | 2623 | 2989 |

The source proxy below counts nonblank lines after stripping comments,
then occurrences of `if`, `match`, `for`, `while`, `loop` and `switch`.
Counts include trait declarations and in-source tests. The third-party
scopes differ substantially. They indicate maintenance surface only.

| Source scope | Lines | Control tokens |
| --- | ---: | ---: |
| Runtime before / after | 5912 / 6077 | 540 / 551 |
| Sequence before / after | 1949 / 2039 | 183 / 188 |
| Memory before / after | 1670 / 1745 | 148 / 154 |
| Rust 1.95 vector and raw vector | 3231 | 251 |
| SmallVec | 3040 | 196 |
| ThinVec | 2797 | 215 |
| QuickJS-NG engine, RegExp, Unicode and conversion C sources | 63707 | 9934 |
