# Runtime consumers

[Components](../README.md) · [Dependency checks](MODULES.md) · [Storage controls](REUSE.md)

## Ownership

Runtime crates implement allocation, reusable storage, cache retention,
index maintenance and scratch lifetime. A caller chooses budgets and supplies
the owner or callback. A value can own its live data. The type library
defines the encoding, validity, publication and release of its logical roots.
No type or operator package defines a private allocator or a global pool.
Comparisons use native libraries only.

| Consumer | Runtime implementation | Contract retained by the consumer |
| --- | --- | --- |
| Signed words | [Independent storage](../runtime/memory/src/owned.rs), [scratch](../runtime/memory/src/scratch.rs) | Minimal two's complement, arithmetic, limits in units of 32 bits |
| Sign and magnitude | [Thin leases](../runtime/memory/src/compact.rs), [stack and workspace](../runtime/memory/src/stack.rs) | Sign, normalization, carry, destination ownership, power work accounting |
| Array, value columns, Map and Set | [Reservation and growth](../runtime/memory/src/allocation.rs), [ordered index](../runtime/table/src/lib.rs) | Hole promotion, NaN escapes, key equality, order and rollback |
| Shapes and dictionaries | [Positions](../runtime/table/src/positions.rs), [slots and vacancies](../runtime/storage/src/slots.rs) | Layout transitions, name identity and symbol ordering |
| Mutable overlays | [Edit table](../runtime/table/src/edits.rs), [rank log](../runtime/storage/src/order.rs), [cells](../runtime/storage/src/cells.rs) | Prefix visibility, identity and transactional publication |
| Text | [Exact output](../runtime/memory/src/output.rs), [scoped blocks](../runtime/sequence/src/lib.rs) | Width selection, UTF-16 semantics, validation of the second pass |
| Typed views | [Snapshot](../runtime/memory/src/output.rs) | Overlap detection, endian and numeric conversions |
| Cross-type operators | [Capacity API](../runtime/memory/src/allocation.rs) | Parsing, conversion limits, identity and error behavior |

The two word owners have different layout contracts. A compact lease stores
its callback and length in the allocation. Independent signed words use a
boxed slice and keep the callback in the owner. The public magnitude
`Buffers` adapter extracts only reusable owned digits. The text pool borrows
two Runtime pools. Neither adapter implements bin selection or recycling.

The [module check](../tools/modules.py) scans production sources for
direct reservations, private pool declarations and host callbacks in
addition to checking the dependency graph. It is a lexical guard. Review
aliases, macros and custom data structures separately.

## Evaluation

Use revision `6bcd730` as the control. Both sides use ordinary release
optimization, the diagnostic general feature and serial measurements.
Time ratios below one favor the candidate. The numbers below are descriptive
medians on a shared Windows x86-64 host. CPU cycles and peak working sets
cover each whole process. Elapsed kernel time excludes startup. The native exercises have different units. No VM, GC or script throughput is
measured.

### Independent integer results

The [signed cases](../tools/integer_pairs.py) cover 384 inputs. Each process
validates every result against integer arithmetic. The primary and secondary
seeds use scale 3, one live result, and 12 and 10 alternating rounds.
Stress uses scale 2, 64 live results and eight rounds. The secondary input
has been used in prior experiments. It is a regression set.

| Workload | Arm | ms | CPU Mcycles | Peak KiB | Maximum measured idle bytes |
| --- | --- | ---: | ---: | ---: | ---: |
| Primary | Frozen | 133.95 | 326.1 | 3736 | 256 |
| Primary | Runtime | 140.03 | 341.6 | 3740 | 256 |
| Primary | QuickJS-NG | 269.79 | 643.4 | 4468 | — |
| Secondary | Frozen | 132.25 | 322.8 | 3708 | 256 |
| Secondary | Runtime | 135.78 | 330.9 | 3712 | 256 |
| Secondary | QuickJS-NG | 264.83 | 631.7 | 4464 | — |
| Stress | Frozen | 216.12 | 542.0 | 3858 | 1024 |
| Stress | Runtime | 221.07 | 554.1 | 3822 | 1024 |
| Stress | Runtime window of 64 | 102.63 | 273.8 | 3842 | 16384 |
| Stress | QuickJS-NG | 156.25 | 414.6 | 4594 | — |

A single fallible scratch callback reduced the count above 1.15 times
the frozen cost from 12 to 2 in separate screening runs using ratios
of medians. Timing does not isolate a single instruction as the cause.
See the paired results below for the regression checks.

The default cache remains bounded to 3328 idle payload bytes. Explicit
`Window<64>` permits 30720. The wider configuration was already possible
with the frozen four-bin cache. A separate eight-round same-budget control
measured 85.89 ms frozen and 89.44 ms current, 229.6 and 237.3 million
cycles, 3878 and 3826 KiB peak. QuickJS-NG measured 137.34 ms, 362.9
million cycles and 4580 KiB. The paired migration cost for this window
was 4.3% in elapsed time and 3.5% in cycles. The current default measured
193.29 ms in the same run. The benefit of the larger cache comes from its
retention budget. Keep it opt-in for known overlapping lifetimes.

### Matched copy and lifetime controls

The [copy driver](../benchmarks/runtime/retention.rs) uses 56 combinations of
width, live count and release order, with 65536 results each and ten rounds.
The C [reference](../benchmarks/reference/retention.c) uses the QuickJS-NG
0.18.0 runtime allocator. There is no JS call boundary. Every arm copies
the same words and checks the same accumulated last word. Explicit returns
and independently dropped results have different lifetime guarantees.

| Arm | ns/result | cycles/result | Peak KiB | Build ms | Executable code bytes |
| --- | ---: | ---: | ---: | ---: | ---: |
| Frozen Direct | 17.53 | 43.3 | 3828 | 2230 | 108032 |
| Runtime Direct | 17.36 | 42.9 | 3808 | 1822 | 108032 |
| Runtime independent window | 43.38 | 102.8 | 3776 | 1182 | 101376 |
| Standard Vec | 71.39 | 167.3 | 3682 | 588 | 97280 |
| SmallVec 1.16.7 | 78.34 | 183.5 | 3732 | 1346 | 99328 |
| ThinVec 0.2.21 | 103.75 | 242.3 | 3816 | 1446 | 99840 |
| QuickJS-NG | 29.52 | 71.3 | 4432 | 11568 | 565248 |

Background build processes were present during the final copy comparison.
An earlier series in the same table order measured 16.41, 16.19, 40.06,
66.32, 72.34, 92.41 and 27.06 ns per result. Treat small differences as
inconclusive. The earlier Rust build medians were 912, 1068, 714, 323,
583 and 594 ms. The relative order of the two Direct builds changed.

Rust build times include the required libraries and driver, with a
prebuilt standard library. Medians use three builds. The single C build
includes the engine translation unit and three support units. These scopes
differ. Standalone code size is the PE code field. Direct was already used
by scoped text in the frozen build. Independent blocks retain only the
eligible size classes and cost more than the C allocator on this mix.

### Consumer checks

The [group driver](../benchmarks/runtime/consumers.rs) covers 16, 256 and
4096 items per group. Each group runs in a fresh process. Executable names
have identical lengths. In a combined process, the large Map build initially
appeared 15% slower. Isolating groups reduced the observed difference to
2.3% or less at each size in the initial screen. Final paired Map
ratios ranged from 1.024 to 1.039. A separate fresh-cell write experiment gave no
consistent benefit and was removed. Changing binary names also moved large
outliers in allocation-heavy groups. Keep the process envelope fixed.

| Workload at 256 items | Frozen ns/item | Runtime ns/item | Optional path ns/item |
| --- | ---: | ---: | ---: |
| Map construction | 22.78 | 23.21 | — |
| Sparse insertion | 17.69 | 18.93 | — |
| Flat UTF-16 copy | 0.59 | 0.61 | — |
| Overlapping conversion | 0.97 | 0.94 | 0.43 with retained snapshot |
| Sparse traversal | 5.99 | 6.06 | 1.60 with a maintained bitmap |
| Repeated Map reads | 12.08 | 11.66 | 1.39 with an epoch cache |
| Sequential Map reads | 11.51 | 11.21 | 12.16 with an epoch cache |
| Column export | 5.01 | 5.01 | 8.55 with 64-element pages |

Map, array and flat payload capacities were unchanged at all three widths.
A reusable snapshot retained an additional 16, 256 or 4096 bytes for these
overlaps. Call `trim` to release it. The bitmap exercise charges clearing
and marking known insertions at a density of one in seven. It assumes
membership is known at write time. The cache checks the full key and a
per-pass epoch. Keep both optional. Prefer contiguous export when growth
does not require stable pages. Page payload counts exclude the directory.
The mixed four-component scalar exercise measured 68.46 to 67.83 ms,
169.1 to 168.3 million cycles and an unchanged 4040 KiB peak. The bulk
control moved from 61.99 to 61.58 ms. Its text component increased from
1.87 to 2.14 ms. In the separate flat text group, copying 4096 units via
an identity conversion had a paired ratio of 1.192. Direct slice copy
with the same length checks reduced it to 1.057 on a repeat. At 16 units
the ratio was 1.109. The bounded writer rejects overruns and incomplete
output, and allows a retry after interrupted conversion.

### Paired regression checks

The absolute tables give each arm's median. For regression checks, divide
the candidate by its control in the same round, then take the median. For
operator families, take the median over those per-case ratios. Mixed totals
preserve the repetition counts. Results can differ from dividing two
independent medians.

| Set vs frozen | Elapsed | Cycles | Multiply | Divide | Remainder |
| --- | ---: | ---: | ---: | ---: | ---: |
| Primary | 1.030 | 1.027 | 1.006 | 1.024 | 1.030 |
| Secondary | 1.012 | 1.011 | 0.999 | 1.015 | 1.019 |
| Stress | 1.017 | 1.018 | 1.001 | 1.008 | 1.015 |

Primary ratios to QuickJS-NG were 0.512 for elapsed, 0.522 for cycles and
0.623, 0.312 and 0.252 for multiply, divide and remainder. Only 241 of
384 cases had a lower paired time. Mixed 64-word left shift reached 2.045.
With 64 live results, default total elapsed reached 1.403 and multiply
reached 1.122. Default retention cannot preserve the same advantage across
lifetimes.

The primary cases over 1.15 against frozen were `rem-1-equal` (1.181)
and `rem-3-equal` (1.174). The first repeated on the secondary seed
(1.168). The stress outlier was `neg-128-equal` (1.179).
The four-component group used 24 rounds. The paired elapsed ratios were
0.997 for objects, 1.008 for arrays, 0.989 for columns and 1.069 for text.
Bulk text measured 1.141. The 8-unit scalar text case reached 1.158. Both text arms use the same pooled source and
the same copy loop. The mixed group cannot attribute the difference to
the text allocator. The isolated groups used ten rounds, with a summed
time ratio of 1.010 and a cycle ratio of 1.007.

### Implementation size

Counts include inline tests under library source directories. Lines omit
blank lines and comments. Control tokens count occurrences of `if`,
`match`, `for`, `while`, `loop` and `switch` as a lexical proxy.
They do not measure cyclomatic complexity.

| Scope | Frozen lines | Current lines | Frozen tokens | Current tokens |
| --- | ---: | ---: | ---: | ---: |
| Types and operators | 14072 | 12825 | 1441 | 1296 |
| Runtime | 3609 | 5115 | 306 | 467 |
| Combined | 17681 | 17940 | 1747 | 1763 |

Consumer fallible reserve sites dropped from 48 to 3, all three in test
diagnostics. Total source grew by 259 lines. The signed integer driver
code field decreased from 147968 to 146944 bytes. The same line and token
counts were 3040 / 196 for SmallVec, 2797 / 215 for ThinVec and
63707 / 9934 for the four C translation units, which include unrelated
engine functions. The common Rust copy driver measured 285 / 19, and
the C driver 66 / 19. Standard library sources were outside the build.
Compare the driver code sizes for a fixed exercise. Full library counts
describe maintenance scope only.

### Build behavior

Three alternating pairs of clean development builds used separate source
and build directories with one job and a populated offline dependency
cache. Select the kernel, operators, text, table, identity, memory and
signed integer libraries. The first build compiled 19 targets. Repeat
unchanged, then add a public function to one leaf at a time. For the
last two steps, request only the edited leaf. Times in milliseconds are
medians. The last column uses paired times.

| Step | Frozen | Runtime | Rebuilt targets | Paired ratio |
| --- | ---: | ---: | ---: | ---: |
| Clean | 9636 | 8312 | 19 | 0.900 |
| No change | 126 | 104 | 0 | 0.972 |
| Object edit | 719 | 717 | 3 | 0.997 |
| Array edit | 277 | 283 | 2 | 1.010 |
| Object alone | 410 | 403 | 1 | 0.976 |
| Array alone | 209 | 187 | 1 | 0.925 |

The build study preceded the last direct slice copy change. Dependency
edges were unchanged. A separate series included a 59 s clean sample
and a 1.1 s no-change sample under contention. The short repeated
series supports the rebuild scope. A stable clean-build speedup
would require more measurements under controlled load.

### Reproduction

* Use separate source and target directories for the two revisions.
  Start from the [module builds](MODULES.md). Select release library
  targets for kernel, text, table and sequence with `diagnostic-general`,
  locked dependencies, offline mode and one Cargo job.
* Compile the same [group driver](../benchmarks/runtime/consumers.rs) with
  `rustc -O --edition=2024`, the corresponding release dependency directory
  and explicit `--extern` arguments for the four libraries. Name the frozen
  executable `consumer_a` and the new one `consumer_b`. Add `--cfg snapshot`
  on the new build for `consumer_c`. Apply the platform executable suffix.
  Pass their directory to [consumer_pairs.py](../tools/consumer_pairs.py).
* For the [copy driver](../benchmarks/runtime/retention.rs), name binaries
  by configuration and compile each with the corresponding `--cfg` value.
  Use `previous` and `direct` with the two sequence libraries, `owned` with
  Runtime memory, `standard` with Rust, `small` with SmallVec and `thin`
  with ThinVec. Build `reference` from the C driver. Use
  [retention_pairs.py](../tools/retention_pairs.py) with the directory,
  `--consumers` and `--rounds 10`.
* For signed results, use [the integer procedure](../types/bigint/README.md)
  with seeds 74461 and 391889. Compare the same external version and
  native word width. Enable `batch-cache` on both comparison drivers
  for the wider retention control.
