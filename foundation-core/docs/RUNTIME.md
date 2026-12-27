# Runtime foundations

[Components](../README.md) · [Measurement protocol](MEASUREMENTS.md) · [Optimization policy](../../docs/evaluation.md#core-optimization-policy)

The libraries operate on native values. No compiler, interpreter, garbage collector
or system API is needed. They use safe Rust with `core` and `alloc`. Only the
measurement programs require an operating system.

For [substitution contracts and measurements](REUSE.md), compare fixed bins
with a shared idle budget, and pooled construction with standalone containers.

## Selecting storage

| Lifetime or operation | API | Contract |
| --- | --- | --- |
| A result can outlive its owner | [Block, Bin](../runtime/memory/src/lib.rs) | A block owns its initialized slice. Returning a block of the wrong width or returning to a full bin drops it. No callback belongs to the arithmetic kernel. |
| Several simultaneous results share a scope | [with_pages](../runtime/memory/src/pages.rs) | A move-only slot borrows a unique domain. Return it explicitly. Losing a token keeps its slot charged through scope exit. |
| An operation needs one growable scratch vector | [Buffers](../runtime/memory/src/lib.rs), [PooledVec](../runtime/sequence/src/pooled.rs) | Keep at most one spare per capacity class. Dropping a builder returns it. Transfer to a plain vector with `into_vec`. |
| Length known or incrementally discovered | [Inline, Direct, Compact](../runtime/sequence/src/lib.rs), [Builder](../runtime/sequence/src/builder.rs) | Use `join` for known lengths and `Builder` for streams. Use `PooledVec::finish` when a vector already exists. |
| A checked reference can go stale | [Domain, Heap, Pages](../runtime/identity/src/identity.rs) | A local includes owner, generation and index. Use domain-bound tickets across an API boundary. Stale references cannot access a recycled slot. |
| Insertion order must survive churn | [OrderedIndex](../runtime/table/src/lib.rs) | Supply precomputed hashes and equality. Store values in owner columns. The slot returned to a callback is valid only under the owner's mutation rules. |

### Resource limits

* The page directory is bounded up front. A page holds at most 4 KiB of typed
  payload plus a pre-reserved stack of returned offsets. Round a positive length
  to a power of two **in elements**. Reject zero-sized types and requests whose
  rounded size exceeds one page. Budget actual directory, data and free stack
  capacities, excluding stack headers and allocator metadata.
* An available page accepts a slot in constant time. Positions never returned
  come from a bump cursor. Release the last slot to return a page immediately,
  or opt into `retain_empty(true)` for recurring bursts. Idle pages remain
  charged. Under directory or byte pressure the pool scans the directory and
  discards empty pages before growing. Call `trim` to do this explicitly.
  No operation moves a live slot. Recycled cells may contain previous values.
  Initialize the entire requested range before exposing it to another client.
* Vector limits count logical elements. A separate idle byte budget covers
  retained capacities and the lazily allocated directory, excluding checked-out
  vectors. A bit mask chooses the smallest available sufficient class.
  A pool may return oversized storage. Short finishes copy into inline storage.
  Long finishes adopt the payload if its entire capacity fits the destination,
  padding the unused suffix privately. Otherwise copy just the written prefix
  under the destination limits. A compact descriptor can still allocate.
  Both overflow types use the same commit path and charging rules.
* The [signed integer owner](../types/bigint/src/storage.rs) selects the bin counts
  and release policy. Independent results have no borrow of a page owner.
  The default bins retain at most 3,328 payload bytes in total (24, 12, 8 and
  3 blocks of 32, 64, 128 and 256 bytes). The optional batch policy retains
  up to 30,720 bytes. Both exclude fixed headers and live allocations.
* The standalone identity facade and the [kernel codec](../runtime/identity/src/identity.rs)
  compile the same source with distinct nominal types. This keeps payload
  recovery private. Do not mix handles from these two boundaries. The paged
  identity directory checks liveness. A scratch slot instead enforces unique
  ownership by construction.
* The ordered index uses multiply-high reduction on the low 32 hash bits and
  checks the full hash before owner equality. Insertion and removal are
  expected constant time, linear under collisions. Growth requires a full
  index. A failed store cannot publish a link. Growth failure can leave spare
  capacity in a value column. The [collection owner](../types/collection/src/lib.rs)
  retains key normalization, reference validation, equality and escape handling.

## Reproduction

Run the following commands from this guide's directory with isolated build, cache and
temporary directories. Use the same release toolchain for both source trees.
Keep the frozen snapshot and hashes separately from the candidate.

```sh
cargo test --locked --offline --release --features diagnostic-general --workspace --exclude foundation-probe --lib --tests
cargo test --locked --offline --release --features diagnostic-general -p foundation-probe --lib
cargo test --locked --offline --features diagnostic-general --workspace --doc
cargo test --locked --offline --release --manifest-path ../types/bigint/Cargo.toml --features diagnostic-general
cargo test --locked --offline --release --manifest-path ../types/bigint/Cargo.toml --features diagnostic-general --no-default-features
```

Build [retention.rs](../benchmarks/runtime/retention.rs) separately for each configuration
with `rustc -O --edition=2024 --cfg NAME`. Name each executable after its
configuration. Use explicit `--extern` paths and separate library directories.
Compile libraries from their `src/lib.rs` with the same flags,
`--crate-type lib --crate-name NAME --cfg 'feature="diagnostic-general"'`.
Use `-L` to locate transitive dependencies.

| Configuration | Required library |
| --- | --- |
| standard, growing | Prebuilt Rust standard library |
| previous, previous_builder | Frozen `ruvex_sequence` from sequence |
| pages, retained, buffers | `ruvex_memory` from memory |
| direct, builder, handoff | Current `ruvex_sequence` linked with `ruvex_memory` |
| reference | [Native C control](../benchmarks/reference/retention.c) with QuickJS-NG 0.18.0 |

The Windows C control includes quickjs.c once. Compile with MSVC C11,
`/O2 /MD /experimental:c11atomics /DNDEBUG /DWIN32_LEAN_AND_MEAN`, the
QuickJS-NG include directory, dtoa.c, libregexp.c and libunicode.c. Link
ws2_32, bcrypt, advapi32 and user32. Use `/OPT:REF /OPT:ICF /INCREMENTAL:NO`.
The probe calls the normal runtime allocator. The 512-byte payload plus
header exceeds the small-block ceiling and takes the large allocation path.

```sh
python -B ../tools/retention_pairs.py "$BIN" --rounds 12
python -B ../tools/retention_pairs.py "$BIN" --rounds 12 --push
```

The two groups measure different input contracts. The copy group knows each
length before allocation. The push group accepts consecutive elements without
a length hint. Each has 56 cases, three warm-up groups and 65,536 operations
per case. Lengths are 8, 16, 32, 64, 96, 128 u32 elements and a mixed schedule
restarting at each group. Simultaneous counts are 1, 8, 64 and 128. Batch
release reads all last elements before returning all buffers. Rolling
replacement creates each new result before returning the old one. Timers
exclude owner setup and final rolling teardown. Verify the last-element sum
and report every row. Reverse the randomized order on alternate rounds.

For signed integers use [integer_pairs.py](../tools/integer_pairs.py) and the
[native driver](../benchmarks/reference/integers.c) with the [signed build](../types/bigint/README.md).
Use the same 384 cases for each process, check exact signed results and
separate the main seed 74461 (12 rounds, scale 3), holdout 391889 (10 rounds,
scale 3) and 64 live results (8 rounds, scale 2, seed 74461). Compare
`blocks` against `blocks` and the reference's `owned`. Measure the optional
`batch-cache` in separate builds. Record the sum of timed intervals, whole
process cycles, CPU time, peak working set and peak commit. Compare paired
ratios before aggregating operators. No Rust standard library BigInt exists.

## Observations

Windows x64, Rust 1.95.0 release, MSVC optimized C, QuickJS-NG 0.18.0.
One process at a time with fixed affinity, on a shared host with other
compilation activity. The table reports medians across processes. CPU cycles
cover the entire process, including setup and validation. Working set and
commit are process peaks in KiB, including runtime and executable overhead.
These are native storage measurements. They do not measure JavaScript execution.

### Known-length copies

| Implementation | ns/op | Batch | Rolling | Cycles/op | Peak WS | Peak commit |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Frozen Direct | 16.14 | 16.46 | 15.87 | 39.92 | 3800 | 924 |
| Direct | 16.12 | 16.40 | 15.83 | 39.76 | 3800 | 924 |
| Standard Vec | 62.41 | 79.41 | 45.68 | 146.43 | 3704 | 836 |
| QuickJS-NG runtime allocator | 27.13 | 34.72 | 19.35 | 65.28 | 4436 | 1214 |
| Eager pages | 41.32 | 62.76 | 19.76 | 97.52 | 3812 | 924 |
| Retained pages | 16.23 | 15.20 | 17.30 | 39.74 | 3804 | 964 |
| One spare per vector class | 45.19 | 74.90 | 14.26 | 106.69 | 3764 | 902 |

Direct won 29 of 56 cases by per-case median against the native allocator.
For fixed payloads up to 384 bytes the means across cases were 15.32 ns
for Direct and 19.48 ns for QuickJS-NG. At 512 bytes these were 19.20
and 70.87 ns. The threshold affects the overall mean substantially.

Keep Direct for the established path. Paired elapsed and cycle ratios to
frozen Direct were 0.997 and 0.997. Retained pages reached 0.601 of
QuickJS-NG time but exceeded the frozen per-case tolerance in 10 of 56 cases.
Eager release avoids retained pages but repeatedly allocates after a pool
drains. Single-spare buffers favor rolling replacement. Neither policy replaces
Direct. The standard Vec control creates a fresh owned copy for every request.

### Unknown-length input

| Implementation | ns/op | Cycles/op | Peak WS | Peak commit |
| --- | ---: | ---: | ---: | ---: |
| Frozen Builder | 48.34 | 114.91 | 3720 | 906 |
| Builder | 48.64 | 115.22 | 3756 | 860 |
| Standard Vec push | 283.84 | 657.84 | 3724 | 848 |
| Fresh PooledVec then handoff | 397.62 | 921.17 | 4276 | 1476 |

Builder remains the stream constructor. Its paired elapsed and cycle ratios
were 1.001 and 0.998. No Direct or Builder case exceeded the 15% limit.
Moving a vector out of scratch on every iteration deprives the next writer
of that spare. Reject this as a default construction strategy. Use handoff
only to consume an existing vector. The C control accepts a known allocation
size and therefore has no entry in the push group.

### Signed integers

| Live | Storage | Timed ms | CPU ms | Million cycles | Peak WS | Peak commit |
| ---: | --- | ---: | ---: | ---: | ---: | ---: |
| 1 | Frozen | 121.41 | 125.00 | 295.82 | 3716 | 780 |
| 1 | Shared bins | 120.53 | 125.00 | 294.10 | 3740 | 808 |
| 1 | QuickJS-NG | 235.94 | 250.00 | 563.21 | 4452 | 1576 |
| 64 | Frozen | 194.10 | 218.75 | 486.63 | 3812 | 882 |
| 64 | Shared bins | 197.76 | 218.75 | 495.75 | 3810 | 934 |
| 64 | Frozen batch | 89.44 | 109.38 | 240.53 | 3862 | 968 |
| 64 | Shared batch | 88.64 | 109.38 | 237.66 | 3876 | 978 |
| 64 | QuickJS-NG | 142.05 | 164.06 | 375.93 | 4588 | 1734 |

Use ratios within each live count. The workloads have different repetition
counts. A median of paired ratios can differ from a ratio of medians.
For single results the paired ratios to frozen were 1.004 elapsed and 1.003
cycles, with 0.998 and 0.998 on the holdout. Neither group had a case above
1.15. The main mix took 0.508 of QuickJS-NG time. The median case ratio was
0.818, with 248 of 384 faster. Operator medians for multiply, divide and
remainder were 0.628, 0.305 and 0.253. AND, NOT, XOR and both shifts remained
slower at 1.042, 1.245, 1.083, 1.127 and 1.132.

At 64 live results the default policy took 1.388 of reference time. The batch
policy reached 0.618 and retained at most 16 KiB of observed idle payload per
case versus 1 KiB by default. The frozen batch control showed the same effect.
Capacity policy explains the large difference. The extracted implementation
alone showed no material speedup. Keep the larger budget opt-in.

In the first stress run the ratios against the frozen default reached
1.452 for rem-128-equal, 1.173 for shl-128-equal and 1.165 for neg-128-mixed.
A fresh 12-round run with scale 3 and a different process order measured
1.004, 0.992 and 0.971 respectively. No case exceeded 1.15 on repeat.
The large width shifts remain worth tracking. At one live result the
128-word mixed right shift reached 1.075 in the main group and 1.066 in
the holdout.

### Ordered collections

At seed 271828183 the independent order model verified all 312 cases,
1,248 digests and seven invalid invocations. A separate six-round comparison
against frozen Map and Set matched all four digests and retained bytes across
eight modes, three layouts and thirteen widths. The sum of nine lifecycle
clocks rose 1.22% and process cycles rose 1.03%. Reversing the order for
12 rounds gave +1.37% and +1.11%. Three wide cases initially exceeded
1.15 (mode/width 4/31, 7/257 and 6/31). Their repeat ratios were 1.029,
1.028 and 1.121. Keep the shared index within the measured tolerance.
This comparison isolates extraction cost and uses the frozen implementation
as its reference.

### Build and maintenance costs

| Native probe | Full build ms | Driver rebuild ms | Executable .text bytes |
| --- | ---: | ---: | ---: |
| Frozen Direct | 815 | 503 | 107625 |
| Direct including memory | 884 | 477 | 107561 |
| Retained pages | 605 | 435 | 102216 |
| Prebuilt std plus Vec driver | 468 | 327 | 96917 |
| QuickJS-NG including runtime | 14752 | 10690 | 565132 |

Rust times are medians of three alternating full builds and three driver rebuilds.
The C times are single observations. Shared load adds noise. Full Rust builds
include compilation of the required application libraries. The C driver
includes quickjs.c even on rebuild. Its rebuild reuses three supporting
objects. Source coverage and linkage differ. Do not infer compiler rankings.
For the separate signed integer executable, three alternating single-job
builds per version gave frozen/current medians of 2908/3009 ms cold,
81/91 ms unchanged and 2605/2951 ms after editing storage. Both executable
code sections contained 147704 bytes. The extraction increased rebuild cost
in this sample.

| Source scope | Frozen lines / control keywords | Current lines / control keywords |
| --- | ---: | ---: |
| Sequence including builder and reuse | 1174 / 102 | 1274 / 112 |
| Collection including ordered index | 498 / 41 | 596 / 43 |
| Identity including pages and facades | 578 / 41 | 588 / 41 |
| Signed storage owner | 182 / 20 | 152 / 19 |
| Shared memory library | 0 / 0 | 393 / 36 |

These proxies count nonblank noncomment lines and occurrences of `if`,
`for`, `while`, `loop`, `match` and `switch` before trailing test modules.
Including the shared block and bin definitions brings signed storage to
212 lines and 23 keywords. The QuickJS-NG arena and allocator excerpts
(quickjs.c lines 266–322 and 1735–2072) contain 330 lines and 44 keywords.
The prebuilt standard library contributes no maintained container source
to this workspace. Its internal complexity was not measured. These counts
describe maintenance scope, not cyclomatic complexity.
