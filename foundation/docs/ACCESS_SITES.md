# Access site selection

[Foundations](../README.md) · [Storage](DIRECT_ORDER.md) · [Measurements](MEASUREMENTS.md)

## Decision

Keep ordinary storage and lookup available without feedback. Use an explicit
caller-owned site for repeated operations over a stable mapping. No object
header, array, value, string, integer or Map gains a permanent cache field.
The native experiments cover own data only. They do not change any VM entry,
bytecode, compiler or JavaScript policy.

| Stage | Evaluation and outcome |
| --- | --- |
| P0 | Freeze sources before adding either probe. Keep the original APIs as controls. |
| P1 | Bound position feedback by a const way count. Store no value, receiver pointer or heap root. |
| P2 | Use a one-way Shape site first for stable own-property writes. Revalidate receiver identity on hits. |
| P3 | Compare the existing Sequence cell store with 0, 2 and 4 inline cells. Choose by width distribution and retained bytes. |
| P4 | Compare four ways, shape churn, rotating keys, explicit clears and real delete/reinsert. Keep polymorphism opt-in. |
| P5 | Compare sparse and dense arrays. Profile string width and primitive tags without assuming a useful offset exists. |
| P6 | Test an immutable Map session and profile signed BigInt comparison. Leave Set, arithmetic and content hashing alone. |
| P7 | Check all final digests, count hits, reverse launch order and separate process counters from operation timers. |
| P8 | Require the uncached path to stand on its own. Reject unconditional enablement if a critical case regresses over 10% or suite time or cycles rise over 5%. |

`object::Site<W>` pairs an immutable layout (owner and number) and a full
Atom or Symbol key with an ordinal. A hit reads the current receiver's slot.
Cross-store lookup, removal, stale generations and re-created objects cannot
reuse a value. An assignment still performs checked replacement, including
escape accounting. Absent keys fall back to normal insertion. A shape change
can miss without sweeping other sites. Returning to a previous immutable
layout permits reuse. `clear()` drops all entries in O(W). W=0 has no live
entries. W=1 and W=4 use bounded linear probing and round-robin replacement.
The standalone feedback primitive requires immutable guard-to-position mappings.
The enclosing site keeps the actual credentials private.

Direct uses a different proof. A single position is valid only if the current
shared prefix contains that exact key at a visible position. Private names
use ordinary lookup. Writes check current attributes even on hits. The key
registry remains the caller's responsibility. No prototype, getter, setter,
proxy, missing-property or negative-result cache is implied. Clearing a site
never changes the store. A discarded-hint control exercises the new API with
a fresh empty position every time.

Array and Map readers borrow their owners immutably. Mutation ends the session.
A sparse hit verifies the stored index and skips binary search. Dense and hole
access goes directly to the original lane. Map caches one occupied ordinal,
rechecks canonical immediate keys including NaNs and signed zero, and validates
the live result. Reference queries retain the original context validation and
hashing rules. There is no cache on individual entries.

## Paired measurements

Release x64, Rust 1.95.0, diagnostic-general, MSVC /O2 /MD and QuickJS-NG
0.18.0. Four seed pairs, one pinned logical processor, serial on a shared host.
Each pair reverses both arm and case order. The last seed and the two irregular
layouts (13 and 127 names) test sensitivity outside the regular patterns.
The frozen copy includes pre-existing changes and is identified by file hashes.
Only driver and manifest additions were made to a separate build copy.
Separate Cargo target roots prevent stale libraries from crossing builds.

All traces use the same seeded operations per case. Object cases use 128
receivers, 131,072 operations each, 16 traces in both read and write modes.
Width, layout, key, reset and edit schedules are identical across arms.
Stable accesses use 16 fields. The target changes layout every 1, 2, 10 or
100 operations in the two-layout traces. The one-way rates include compulsory
misses and approach 0%, 50%, 90% and 99%. Fixed-layout access approaches
100%. Every 64th operation in the mutation case deletes and restores the
accessed property. No object creation, trace generation or final traversal
is inside the operation timer. Both passes start with fresh rows. Only the
first counts hits. Each read contributes to a rolling digest and every trial
checks all final values in canonical key order. This is a numeric workload,
not a conformance test.

The native C driver calls `find_own_property` and accesses ordinary numeric
data directly. The original path retains its native shape sharing and hash
index. It has no call-site IC in this probe. NG+1 and NG+4 are external
experiments using shape identity, name, bounds, current descriptor and flags.
They do not describe an official engine IC. A private mutable C shape can
retain its address or acquire a new identity after edits. C rechecks the
descriptor even on apparent hits. Rust includes generation checks and full
Mixed decoding. Both perform the same operations with different internal
contracts. No comparison includes VM dispatch.

The final trace generator uses checked division before timing. A repeat
of all 2,816 Rust object rows reproduced the first study's digests, hit
counts, retained capacities and site sizes. Timings below use the original
interleaved comparison with the C and frozen arms. The tables use medians
of batches. They do not estimate individual-operation tail latency.

### Object totals

Medians of per-launch sums. CPU time, cycles and peak working set cover the
whole child, including setup, both passes, validation and teardown. A suite
time in ms excludes those costs. Peak includes the trace and executable.
Site bytes are active state, separate from store capacity. The C driver
reserves room for the maximum adapter on the stack. Disabled arms charge zero
active site bytes. Clock resolution limits short CPU-time comparisons.

| Arm | Timed ms | CPU ms | M cycles | Peak KiB | Site B |
| --- | ---: | ---: | ---: | ---: | ---: |
| before-shape | 42.14 | 148.44 | 326.49 | 7210 | 0 |
| shape | 42.49 | 140.62 | 337.95 | 7222 | 0 |
| zero | 41.75 | 140.62 | 330.28 | 7224 | 0 |
| mono | 38.35 | 140.62 | 310.23 | 7212 | 32 |
| poly | 38.51 | 132.81 | 315.27 | 7218 | 104 |
| before-direct | 49.91 | 156.25 | 369.58 | 7040 | 0 |
| direct | 49.97 | 156.25 | 359.01 | 7046 | 0 |
| discard | 40.71 | 140.62 | 319.65 | 7050 | 0 |
| hint | 39.47 | 140.62 | 321.97 | 7088 | 8 |
| heap | 50.33 | 171.88 | 372.95 | 7088 | 0 |
| heap-hint | 38.66 | 140.62 | 312.88 | 7078 | 8 |
| inline | 50.25 | 156.25 | 365.38 | 7066 | 0 |
| inline-hint | 38.34 | 132.81 | 311.76 | 7060 | 8 |
| ng | 16.26 | 109.38 | 244.34 | 8348 | 0 |
| ng1 | 18.44 | 109.38 | 253.08 | 8356 | 24 |
| ng4 | 17.19 | 109.38 | 248.96 | 8368 | 72 |

The zero arm calls the Shape site API with zero ways. The discard arm
starts every Direct operation with an empty position. Heap, direct and
inline denote 0, 2 and 4 local Sequence cells respectively. A hint suffix
activates the caller-owned position. The plain hint arm uses two cells.

Ordinary Shape and Direct stay within the suite and critical-case thresholds
against the freeze. Compared with current ordinary Shape, one way saves 9.7%
of elapsed time and 8.2% of process cycles but regresses two cases over 10%.
Four ways save 9.3% and 6.7% with five such regressions. Rotating names cost
up to 14.6% more for one way and 27.3% more for four. Both caches approach zero
hits on eight alternating layouts. Stable writes are the strongest candidate.
For 13 and 127 names, one-way writes take 5.44 and 5.12 ns against 7.87 and
8.25 ns. Four ways have no consistent advantage worth the extra state here.

Direct's 8-byte hint saves 21.0% against ordinary Direct, but only 3.0% against
discarding each hint, with 0.7% more process cycles than discard. Much of the
difference follows the API and generated code. A separate trial routing ordinary
reads through an empty position raised stable reads from 15.21 to 25.28 ns.
That route was dropped. Keep direct lookup available. Changing inline width
alone did little for suite time. At two properties, capacities for 0/2/4
inline cells were 27,668 / 11,284 / 12,308 B across 128 receivers. At four
they were 27,688 / 27,688 / 12,328 B. The default should follow actual widths.

### Hits and invalidation

Cells below show median ns/op and measured hit percentage. Flush clears before
every access. Its delta from stable includes a compulsory miss and refill.
Mutation includes deletion and insertion, with no forced cache reset. Neither
delta is an isolated instruction latency. The C edit route uses the native
delete/define API. Site invalidation is never simulated by returning an old
value.

| Arm | Stable read | Flush read | Edit read | Stable write | Flush write | Edit write |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| shape | 12.11 | 11.98 | 12.57 | 7.84 | 7.89 | 8.55 |
| mono | 11.99 (100.0%) | 13.53 (0.0%) | 12.44 (94.1%) | 4.62 (100.0%) | 7.11 (0.0%) | 5.58 (94.1%) |
| poly | 11.86 (100.0%) | 14.51 (0.0%) | 12.06 (100.0%) | 4.50 (100.0%) | 8.03 (0.0%) | 5.51 (100.0%) |
| direct | 15.29 | 15.49 | 15.84 | 7.29 | 7.37 | 7.69 |
| hint | 11.03 (100.0%) | 12.01 (0.0%) | 11.40 (100.0%) | 6.16 (100.0%) | 7.21 (0.0%) | 6.80 (100.0%) |
| ng | 3.54 | 3.51 | 5.93 | 3.52 | 3.68 | 5.87 |
| ng1 | 2.04 (100.0%) | 4.53 (0.0%) | 8.36 (3.8%) | 2.19 (100.0%) | 4.66 (0.0%) | 8.50 (3.8%) |
| ng4 | 2.06 (100.0%) | 6.32 (0.0%) | 9.01 (7.4%) | 2.24 (100.0%) | 7.53 (0.0%) | 9.72 (7.4%) |

### Other types

Each row totals four independent 1,048,576-operation traces with a fixed
index, random indices, ten-operation runs or explicit clearing on every
operation. Both passes count hits for these probes. The two dense rows use
an ordinary C array in both arms. Rust checks if its sparse reader can help.
For the hole case Rust removes odd elements from a dense prefix and C stores
the same set of even indices. Native representation choices differ. Map
contains immediate number keys. The C adapter borrows a record address only
during a read-only pass. Sparse C feedback checks the index before reusing
an ordinary property address within the same immutable pass.

For String, Value and BigInt the second arm only tracks consecutive matching
encoding, tag or sign. No lookup was available to remove. These repeat rates
are **not IC hits**. The operations are UTF-16 code unit reads (including a
lone surrogate), truth conversion of numbers and booleans, and comparison
of signed small integers with 31. Signed comparison does not cover BigInt
multiplication, division or allocation. Rust uses magnitude values and C
uses native signed limb buffers.

Each time column is ms. The final four columns pair ordinary and feedback
process cycles in millions and give the active reader or classifier size.
The Rust reader includes its borrowed owner. All CPU, working-set and
per-case values are available in the generated CSVs.

| Family | Frozen | Plain | Feedback | NG | NG+ | Rust M cycles | NG M cycles | Rust B | NG B |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| dense | 12.35 | 12.09 | 13.03 | 4.79 | 4.90 | 106.9 / 111.0 | 108.3 / 109.3 | 24 | 0 |
| holes | 14.66 | 14.60 | 15.59 | 17.09 | 17.10 | 119.0 / 123.3 | 164.2 / 164.1 | 24 | 0 |
| sparse | 46.78 | 46.75 | 30.81 | 16.63 | 11.71 | 268.2 / 193.7 | 163.2 / 138.6 | 24 | 16 |
| map | 96.18 | 95.70 | 39.11 | 56.09 | 30.88 | 490.6 / 228.1 | 341.8 / 231.7 | 16 | 8 |
| text | 9.98 | 10.17 | 12.14 | 11.53 | 12.86 | 98.4 / 106.4 | 139.3 / 144.6 | 1 | 4 |
| value | 11.26 | 10.67 | 13.49 | 13.87 | 16.33 | 100.3 / 111.3 | 149.2 / 160.1 | 1 | 4 |
| bigint | 20.45 | 20.42 | 22.30 | 15.47 | 17.56 | 147.4 / 153.7 | 156.0 / 167.9 | 1 | 4 |

Sparse fixed-index lookup fell from 11.00 to 3.49 ns. Ten-operation runs hit
90.1% and took 4.60 ns. Random access hit about 0.8% and took 10.94 ns.
Map fixed-key lookup fell from 21.43 to 5.37 ns. The always-clear arm already
took 9.36 ns, so attributing the full gain to hits would overstate the benefit.
Ten-operation runs took 6.55 ns and random access 16.01 ns. Use these readers
for repeated lookups during an existing immutable borrow. Keep direct dense
and hole reads. Leave text, truth and signed comparison unmodified.

Retained capacities are unchanged within a storage choice. For 16 properties
the Rust counters report 39,768 B for Shape and 27,808 B for Direct. The C
structure estimate is 48,464 B. For sparse and Map the Rust counters report
1,648 and 5,120 B, and C estimates 4,536 and 11,384 B. C totals include
reachable storage and deduplicate object shapes. Accounting excludes allocator
metadata and does not reconcile registry, runtime or object header costs
between implementations. Text and scalar estimates describe the inputs.
Only process working set measures whole-process resident memory.

## Complexity and reproduction

The changed library files add 278 nonblank, non-comment lines net (186
object, 45 array, 47 Map) over the frozen copy. They add 35 net lexical
decision markers, counting if, while, for, match, switch, case, logical
conjunction/disjunction and question marks. This is a source proxy, not
cyclomatic complexity. Rust probes use 497 such lines, C probes 256.
QuickJS-NG itself is unchanged. Its own lookup helper covers 22 lines and
two markers, excluding the enclosing API and shared infrastructure.
The underlying chained lookup remains average O(1) with linear worst case.
Shape hits cost O(W), Direct hints and immediate Map hits O(1), sparse
misses O(log n), sparse hits O(1). No storage policy depends on a test name.

Build `access_sites` and `type_sites` in this workspace with
`cargo build --locked --offline --release -j1 -p foundation-probe --features diagnostic-general --bin access_sites --bin type_sites`.
Copy them to a private output directory as `rust.exe` and `types.exe`.
With an x64 MSVC developer environment, compile each corresponding source
in `benchmarks/reference` with the QuickJS-NG source include directory and
`dtoa.c libregexp.c libunicode.c`. Use
`/O2 /MD /std:c11 /experimental:c11atomics /DWIN32_LEAN_AND_MEAN /DNDEBUG`
and `ws2_32.lib bcrypt.lib advapi32.lib user32.lib`. The driver includes
`quickjs.c` once. Name the outputs `ng.exe` and `ng-types.exe`.
Run each from a process pinned to the same processor.

```text
python -B foundation/tools/access_sites.py OUTPUT --current-only
python -B foundation/tools/access_sites.py OUTPUT --current-only --types --steps 1048576
```

Omit `--current-only` with independent frozen driver builds named
`before.exe` and `before-types.exe`. Reports contain raw timings, process
metrics, medians by case and median launch totals. Preserve the same inputs,
release settings and seeds when repeating the study.
