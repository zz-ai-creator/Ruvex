# Foundations measurement protocol

[Direct Object](DIRECT_ORDER.md) compares shared names and ordered slot reuse.
[Original Direct Object](DIRECT_OBJECT.md) records the private pair design.

## Build isolation

Run Python commands from the directory containing this guide. Use absolute
paths for binaries and output directories.

Use separate Cargo target and build directories for measurement and assembly
inspection. Asking Cargo to pass `--emit=asm` to rustc can replace a release
executable in place. Copy each timed executable to a unique snapshot before
inspection and record its SHA-256. Verify the digest before and after timing.
Reject mixed compiler profiles, targets, features, driver sources or flags
between Rust candidates. Cargo fingerprint metadata is a diagnostic check
within one toolchain, not a stable interchange format. If a build changes,
repeat the affected pairs with both arms freshly verified. Preserve the old
records separately and exclude them from performance conclusions.

## What the numbers mean

The unit of comparison is a named operation with fixed arguments, input order,
visible results and ownership rules. A faster allocator microbenchmark does not
establish JavaScript performance. Diagnostic controls can isolate costs even
when the implementations perform different work. Such rows have no winner.

Use the general diagnostic feature in an ordinary release build. Compare against
the same compiler profile of a saved binary for changes inside this workspace.
Keep the external C reference, its source revision, build flags and digest
fixed. The reference drivers used here target QuickJS-NG 0.18.0. There is no
link or source dependency on an older Rust runtime.

## Workloads

Examples below use seed 271828183. Execute binaries from the release directory.
`wide`, `packed` and `mixed` select the layouts defined in [the overview](../README.md).

| Probe and sample arguments | Interpretation |
| --- | --- |
| `transfers 271828183 wide 2048` | Repeat with packed and mixed. Two banks, three loads, four dependent register operations, two stores and two reads per record. Compare finite numbers and two NaN densities with both inline and conflicting tags. Append `decoded` for full scalar materialization on the same inputs. |
| `sequences 271828183 24 0` | Unhinted element writes, indexed reads and recycling. Compare pooled Vec, Direct and Compact under both stack and size-class policies. Test all ten arm orders. |
| `layout 271828183 0` | Sequential and shuffled arithmetic, pure cell copies, register transfers, root scans, disjoint and alternating destinations and raw NaNs. Test all six arm orders. |
| `system 271828183 wide 2048` | Combined owned values, fields, indexed storage, collections, numeric conversion, text and typed data. One layout per process. Repeat for each layout. |
| `observations 271828183 8191 5 wide` | Check a code point at each UTF-16 offset and truth-test a heterogeneous scalar stream. Mode 4 narrows all units to Latin-1 in Rust. |
| `arithmetic 271828183 32749 0 wide` | Nullish test, immediate numeric addition, neighboring operands and a dependent sum. The primitive arm precomputes projections and is a diagnostic lower bound. |
| `properties 271828183 8191 2 wide` | Receiver validation on each field lookup, immutable borrowed receiver and dense array access. The C driver holds the receiver. A borrowed reader is the closer field control. |
| `text_batches 271828183 64 1 flat` | Create 128 texts, index, compare and release. Report exact-width, narrowing, managed and pooled arms separately. The C memory fields are placeholders. |
| `shape_cost 19582 4096 512 wide` | Deletion and reinsertion with new or known transitions, alongside isolated key copy controls. Repeat with all layouts and adjacent index capacities. |
| `shape_cost 42 4096 64 wide --prefix-control` | Use an even and an odd seed to reverse the order. Compare equal-width layouts at a path tip and with one additional hidden key. All receivers have the same visible keys and values. |
| `field_mutation 271828183 ATOM_BASE --mixed-growth wide` | Use the atom base printed by the C control. Test known and mixed sizes, deletion, reinsertion and misses. The base normalizes checksums only. |
| `dictionary 271828183 ATOM_BASE --split-delete wide` | The same field driver with a private dictionary. Run all ten field modes with both stores. Compare observable results throughout, and report retained history and mutation cost separately. |
| `property_stream 271828183 wide set-first` | Compare held scalar and stream assignment on identical receiver batches. Repeat with `many-first`, then packed and mixed. The two iteration hints, preloaded fraction and allocation scope are reported separately. |
| `array_group 271828183 --boundary wide` | Groups of growing dense arrays. Private C element access and checked own-element access have different bounds and hole semantics. |
| `array_stream 271828183 0 wide` | Separate initial and subsequent reads by receiver order and working set. |
| `ordered_storage 271828183 0 wide` | Map and Set insertions, queries, churn, enumeration and retained storage across 13 widths. |
| `buffer_storage 271828183 --lanes --sum` | Borrowed native-width lanes. Omitting `--lanes` retains per-operation Number conversion. Keep these two series separate. |
| `integer_number 271828183 --cycle` | Binary64 conversion and release. Also run without the flag to distinguish conversion from an allocation lifecycle. |
| `signed_integer 271828183 --division` | Compare signed words, including the sign and full magnitude digest. Also run arithmetic, logic and shifts separately. |
| `symbols 271828183 --repeat --full 11` | Creation, description lookup and explicit root release. Reference counting and sweeping have different release boundaries. |

### Signed integer result reuse

Run the same seed and operation group with and without `--spare-words=1024`.
Omitting the flag calls the ordinary API. A value of zero calls the recycling
API but retains no allocations. The cap counts spare 32-bit words across at
most 16 vectors. Live results and the fixed array of vector headers are
separate. Each case creates and drops its pool inside the timed region.
The untimed digest uses an independent pool.

For arithmetic and logic, repeat with
`--live=8 --retain=3 --scatter --duration=3` to keep results alive across
batches. Report these lifetimes separately. Use the shift lifetime checks below for retained shift results.
Division exposes immediate release in this driver. Compare output words and consumption
checksums before interpreting time or memory differences.

### Interpreting results

The sequence, layout and system probes print CSV rows with case, arm, work
units, repetitions, retained bytes, checksum and elapsed nanoseconds. Other
probes use the external driver's field order except for `transfers`, which
appends the memory breakdown, work counts and seed described in its source.
For `transfers` each repetition visits both banks, so divide by twice the
bank size times the repetition count. For `system`, the combined operation
list uses memory cells for operands, includes a root scan and starts each
literal policy with an independent scratch column. Register throughput must
be checked separately. All three layouts keep the same logical root order. Internal clocks exclude process
startup. New process CPU, peak resident bytes, peak commit and page faults include
startup and validation, and must be reported separately. Never subtract process
startup from internal clocks or compare a whole process against one inner phase.

## Differential replay

Use [the standalone checker](../tools/differential.py) with separately built
binaries and no instrumentation. The default checks every workload family.
The expanded set also verifies complete signed limb streams, more lifetimes,
sizes and alignment offsets. Split the expanded set by suite if necessary.

```sh
python -B ../tools/differential.py --bin-dir "$BIN" --reference-dir "$REFERENCE" --seed 271828183
python -B ../tools/differential.py --bin-dir "$BIN" --reference-dir "$REFERENCE" --seed 271932912 --large
```

Append `--dictionary` to verify both field stores against each identical
reference stream. Use `--suite field-mutation --dictionary` to isolate these
cases. The checker reports independent counts for each store.
The default overwrite phase checks the receiver handle on every call.
For the dictionary, set `FIELD_HELD_WRITE=1` to borrow the receiver before
timing and run the same setter. Use `batch` for an ordered stream of arbitrary
assignments. Use `existing` for conditional replacement without insertion.
This last operation returns false for a missing name. It has a narrower
contract than a setter. Keep the four series separate.

| Overwrite arm | Receiver check | Missing key |
| --- | --- | --- |
| Default `set` | Every assignment | Inserts |
| `1` | Once before the clock | Inserts |
| `batch` | Once before the clock | Inserts in stream order |
| `existing` | Once before the clock | Returns false, which fails this workload |
| QuickJS-NG driver | Holds a pointer before the clock | Aborts this workload |

The driver finds the existing own property and assigns its numeric value.
The closest storage comparison is `existing`. Report the cost of a general
setter separately, including the case where a missing name must be added.
Each implementation checks the resulting field order and values. The
ordered scan in both Rust stores resolves the atom in its owner. The C
scan reads the stored atom number directly. A scan ratio alone cannot
identify the cost of iteration or atom resolution.

The checker compares results. It does not rank performance. The executable
directory must include the implementation probes. The reference directory must
contain the independently compiled QuickJS-NG drivers. The filenames use
the harness prefix `ruvex-` followed by one of `probe`, `text-batches`,
`field-mutation`, `array-group`, `buffer-storage`, `integer-number`,
`signed-integer` or `symbols`. Append `.exe` on Windows. See the
[driver selection logic](../tools/differential.py) for the complete names.

## Indexed storage

Run `array_group SEED --lifetime wide` and `array_group SEED --boundary wide`.
Use the same seed and mode without the layout argument for the reference.
Keep the eight main widths separate from the sixteen growth boundaries.
Each row covers `floor(131072 / width)` arrays. The probes grow from empty,
append fractional numbers, read in a seeded permutation, overwrite in the
same order and check every value before release. Match width, count and
both checksums. Keep the complete operation sequence and its five timers.

Divide creation and release time by the number of arrays. Divide append,
read and overwrite time by the number of elements. For a lifecycle result
sum all five raw times within a row before dividing by its element count.
The clock excludes key generation and result checks. CPU and peak memory
for a whole process include both and span all widths of one mode.

Rust checks own elements and can admit new indices. The reference holds
pointers to fast arrays and requires existing indices for overwrite. It
releases the previous value. The comparison covers dense numeric storage
only. It does not measure property descriptors, inherited setters or a GC
write barrier. Evaluate sparse promotion, truncation, duplicate roots and
conflicting NaNs separately across all three layouts.

Group byte counts include the Rust array headers or the C roots, pointer
table, objects and per-object property storage, plus allocated element
capacity. The C shared shape and allocator overhead are outside the count.
The default mode reports only the dynamic storage for one array. Always
report entry counts and retained capacity alongside ratios. A timer that
rounds to zero cannot establish a paired speedup.

## Array read locality

Run `array_stream 271828183 0 wide` and repeat with modes 1, 2 and 3.
Use the same seed, layout and release profile across modes. Odd modes
shuffle receiver order. Modes 2 and 3 use 1/32 as many receivers and 32
times as many passes. The number of element visits stays equal at each
width. Every entry contains a different fractional value. Each pass
rotates the starting receiver and uses a fresh key permutation.

The eight output fields are width, receiver count, passes, first pass
nanoseconds, subsequent passes nanoseconds, first digest, cumulative
digest and overwrite digest. Check all fields except the two timers for
agreement across layouts and implementations. Divide the first time by
width times receiver count, then divide the second time by that product
times the number of subsequent passes. Never pool these samples with
the array lifecycle probe. First pass means immediately after growth,
with no explicit cache flush. Subsequent passes can still miss cache.

## Ordered primitive collections

Run `ordered_storage 271828183 0 wide` and repeat with modes 1 through 7
and the other two layouts. Bit 0 selects Set instead of Map. Bit 1
replaces up to eight fractional keys with distinct primitive key classes
including signed zero, NaN and the infinities. Probes switch the sign
of zero and the NaN payload. Bit 2 sets the entry limit to the width.
Otherwise the limit is 131072. Both cases start empty without a size hint.

Check the three layouts against an independent insertion-order model before
taking timings. Run the [collection checker](../tools/ordered_check.py) from
this guide's directory against a release directory containing `ordered_storage`.

```sh
python -B ../tools/ordered_check.py --bin-dir "$BIN"
```

Keep the child process environment fixed across resumptions. Pass the
checkpoint identifier only to the coordinator and reuse the same scratch
directory. A change in launch environment can affect allocation-heavy
phases even for the same binary and input. Verify executable hashes, seed
sequence and arm order before extending a series. Warm up again after a
pause. Report a changed environment as a separate series. If timed phases
shift abruptly, repeat with the same seed and vary launch conditions and
width order independently. Keep the original samples.

Each line contains the width, receiver count, entry limit, edits per
receiver, nine elapsed times in nanoseconds, retained bytes and four
digests. Each group has `floor(16384 / width)` receivers. Time construction
and release per receiver. Time initial insertion, hit, miss, overwrite
(or repeated Set insertion) and both ordered scans per entry. The seventh
clock measures deletion followed by reinsertion for half the keys rounded
up, between the two scans. Normalize it per pair. The sum of the clocks
per original entry is the lifecycle measure. Separate it from table
operations to expose differences in allocation and destruction.

The hit, miss and two order digests check the results. Each receiver is
also checked against both expected orders outside the timed intervals.
A moved key must appear at the end even if it reused the same storage.
The byte count includes the receiver vector and owned backing capacities
after reinsertion. It excludes temporary inputs and allocator overhead.
Report process memory separately.

The native QuickJS-NG control uses a raw context, the built-in collection
functions and a direct record scan. Its receiver checks, allocator, hash
seeding, reference management and garbage collection differ. A Rust entry
limit has no corresponding effect on that control. Count the two budgets
separately without duplicating the number of distinct external cases.
Reverse the width order in a separate control to check startup effects.
These comparisons exclude callbacks for string and integer contents,
live cursors under mutation and JavaScript execution.

## Own-property diagnostics

Run [the property sampler](../tools/property_samples.py) with the same release
directories as for differential replay. Choose a new file for each sample.

```sh
python -B ../tools/property_samples.py --bin-dir "$BIN" --reference-dir "$REFERENCE" --seed 9017345 --rounds 6 --mode basic --layout wide --held-write batch --output "$OUT/batch.csv"
python -B ../tools/property_samples.py --bin-dir "$BIN" --reference-dir "$REFERENCE" --seed 9017345 --rounds 6 --mode scatter-miss --layout mixed --output "$OUT/miss.csv"
```

Each round uses the same seed in all three programs. A warm-up is recorded
separately. Each group of six measured rounds covers every process order.
The CSV records binary digests, raw durations, widths, strides, position in
the round, checksums and byte scopes. Any missing case, changed checksum
or changed executable invalidates the sample. This tool cannot detect
other workloads. Use a separate monitor and reject entire affected rounds
before comparing times. Six rounds are for diagnosis, not tail estimates.

The separate `property_stream` control runs only Rust implementations. Each
arm acquires an editor once per row. Both receive the same assignments and
verify the resulting values and insertion order after timing. The clock
excludes construction of inputs, creation of receivers and preloading.
Rows use one fixed store ceiling, and each batch has at most 65536 writes.
Divide the elapsed nanoseconds by the sum of insertions and replacements.
The exact and unknown iterator hints contain the same data. A faster
replacement stream alone does not establish faster mixed construction.

### Ordered traversal

Run `traversal 3587447 all forward 16` and repeat in reverse order. Each
case has 16,384 live fields. Divide the elapsed nanoseconds by `keys * reps`
for a per-field batch mean. Construction, exact per-entry checks and the
independent model are outside the clock. Compare `keys` to `keys-atom` and
`entries-key` to `entries-atom`. Each pair compares the same logical name
against a selected name in each row. The second member resolves both the
atom owner and its numeric payload. This controls for the digest operation.

The shuffled and interleaved stores have identical logical rows with
different physical placement. The churn case also changes insertion order.
The two `flat` controls use predecoded contiguous records. They measure
the cost of reading the independent model and folding it, without edit
support, identity checks or decoding. Treat the results as diagnostics.

### Dictionary root maintenance

Run `dictionary_roots 3587447 all forward none` as the control. Repeat with
`compact` and `trim`, alternating process order and reversing the traversal
of cases with `reverse`. Every run starts from the same sequence of edits.
The probe checks multiplicity and identity before and after maintenance and
again after timing. The reported scan visit includes both keys and reference
values. Repeated references count separately. No collector runs here.

Compare `ns / reps` per complete scan. Account separately for `setup_ns`
during maintenance and for the change from `before` to `bytes` in retained
capacity. Repetition counts adapt to the cost of a traversal. A single fast
scan may not pay for compaction. Use the paired setup cost and the saving
per scan to estimate the number of repeated visits needed to break even.
No cross-engine comparison is defined for this storage-only operation.

## Typed buffer controls

Use the same unsigned seed, order policy and address placement on both
sides. The reference takes a native pointer from an existing typed array
before the timer starts. Compare that work with `buffer_storage SEED --lanes`.
For address-controlled samples pass `--layout 0` or `--layout 4088` to both
executables, adding `--lanes` only to the Rust driver. Check both emitted
residues, the digest and the order checksum. Count the first write pass
separately from the remaining writes. Ordered and additive read digests
have different costs and must remain separate.

Run each Rust case again without `--lanes` to measure the dynamic interface
against its previous implementation. This includes per-access kind dispatch
and Number conversion. The reference does not include those steps. These
timings cover shuffled access to little-endian buffers using byte-sized input
values. They cannot predict conversion cost for other input distributions,
opposite byte order or arbitrary JavaScript property access.

## Layout validation

Run the [layout checker](../tools/layout_check.py) against the same uninstrumented
directory. It reconstructs expected results independently and does not use
timing ratios. It checks the complete set of cases, rejected command lines,
numeric payloads, count of reference visits, register results and retained
capacity differences. The probes also check root identities, order and aliasing
at the source. All checks run before a performance comparison.

```sh
python -B -O ../tools/layout_check.py --bin-dir "$BIN" --seed 71267
python -B -O ../tools/layout_check.py --bin-dir "$BIN" --seed 171371 --large
```

The compact set uses 1, 67 and 2048 records per input bank. The expanded set
adds 32,768 for `system` and 262,144 for `transfers`. The independent checks
are specific to the documented input generator and schema. They do not compare
a storage policy directly with a JavaScript engine.

## Object layout validation

The [shape checker](../tools/shape_check.py) reconstructs reference sequences
from ordered dictionaries, including deletes and reinsertions. It checks
every checksum and the logical and physical counts across Wide, Packed and
Mixed. The prefix comparison runs in both orders. The large matrix includes
4,096 and 8,192 names and up to 512 edits. This checker only needs the
`shape_cost` executable and Python. It does not rank timings.

```sh
python -B -O ../tools/shape_check.py --bin-dir "$BIN" --seed 71267 --large
```

Add `--history` to include the [historical receiver probe](../benchmarks/types/history.rs).
Each input bank is queried again after zero through five interior deletions
and suffix updates on a different receiver. The checker reconstructs the
permutation, hit counts and digest for each distribution. It also verifies
the shape and property counts and the retained bytes during reuse. The
edit count describes the setup, independent of internal table organization.

```sh
python -B -O ../tools/shape_check.py --bin-dir "$BIN" --seed 71267 --large --history
"$BIN/history" 71267 4096 wide
```

Separate hits, misses and mixed queries. Keep pinned field access and
recipient validation in separate rows. Each batch includes the same digest
work. Setup, query generation and correctness checks precede the timer.

## Paired validation

1. Freeze input and binary digests, ordinary compiler options, dependency lock,
   CPU affinity, sample count, layout, seeds and order before timing. Archive
   raw results and exact command arguments. Rebuild if an input digest changes.
2. First verify each workload independently. For a fixed seed require identical
   counts, order-sensitive checksums and expected error behavior. Equality of
   the final result cannot detect an aliasing no-op by itself. The move probes
   also poison their destinations and check individual values outside the timer.
3. Run each arm serially with a warm-up. Rotate which arm goes first. Exclude
   any shared-load run from acceptance. Split long series into independent
   batches with warm-up included in each time limit. Keep failed runs visible.
4. Normalize time within a case as elapsed nanoseconds divided by work units
   and repetitions. Pair rows by the same round and input. Report median and
   mean times and the distribution of candidate/reference ratios. A ratio below
   one favors the candidate. Do not divide an aggregate across dissimilar cases.
5. Run a separate unused seed and size group before promoting a change. A win
   requires matching semantics and checksums, a stable benefit on both groups,
   and no unresolved budget, tail or error-path regression. A missing, noisy
   or unmatched case remains open. A fast arm never substitutes for a slow one.
6. Use nearest-rank P95 and P99 only with enough independent observations. Mark
   series shorter than 20 and 100 observations respectively as insufficient.
   A percentile of batch means is not the latency of a single operation.
7. Rerun all three value layouts across the complete functional matrix before
   selecting a representation. Include no-conflict, occasional and frequent
   conflicting NaNs, fresh and reused destinations, aliases and root traversal.
   Report storage and registers separately. For collections with no registers,
   Packed and Mixed both measure eight-byte memory cells.

## Attribution

- Payload capacity, descriptor arrays, backing storage retained after release
  and transient allocation overlap are different metrics. Use a separate
  telemetry build to count growth copies, payload requests, cache hits and
  evictions. Keep counters out of scored builds. Run `sequences 271828183 steady 0`
  with telemetry to record cumulative traffic from the second through the
  twelfth pass. Subtract the fourth snapshot by pass number from the twelfth to
  isolate the next eight passes after preflight and warm-up. Subtract only
  additive counters. Each retained size is a point sample, each peak a running
  maximum. Growth copies for Vec are unknown because it may grow in place.
- Shape quotas count logical keys. Backing prefixes share physical storage.
  The basic and split cases report a before and after capacity. The C driver
  measures the first receiver's shape and property buffers. Rust rounds up the
  whole store's dynamic bytes divided by the number of receivers. Only the
  first receiver changes in the basic case. Track each over time without
  treating the two scopes as a direct memory ratio. Neither capacity is the
  peak resident size of a process. Setup is outside these clocks.
- Each basic row builds `floor(32768 / width)` receivers. Time 131072
  assignments separately from 512 delete/reinsert pairs. Split modes clamp
  the receiver count to [32, 128]. Per receiver there is one first pair,
  one second pair and 511 subsequent pairs. Then there are 32 full scans
  and 512 reads. A scatter-miss row contains 128 misses per receiver.
  Report percentiles of batch averages separately from individual latencies.
  Do not combine the scan and read clocks.
  Repeat with `FIELD_GLOBAL_LIMITS=1` for the same upper bound across all
  widths and `FIELD_LOOKUP_SCAN=1` for per-key lookup during ordered scans.
- The first deletion of a newly appended last key in `shape_cost` targets
  a known layout. An implementation may already have the reverse edge.
  Compare this with the next receiver, which follows the same edge. Both
  must return the same values in the same order without new layout entries.
  These timings also include slot maintenance. Deleting a front, middle or
  back key changes both the moved suffix and layout comparison costs.
  Differences between those bands cannot isolate the index repair cost.
  Whole-store capacities here differ from the per-receiver averages in
  `field_mutation`.
  With `--prefix-control`, only the tip can use incremental index repair.
  A `matched` suffix means all three bucket counts and index widths agree.
  The `parent_width`, `parent_capacity`, `child_width` and `child_capacity`
  suffixes flag changes at adjacent lengths. In those cases either the
  parent representation differs or both sides rebuild. Keep the bands
  separate. Report spare capacity and the paired results for both orders.
- Numerical escape records retain payload bits. Register transfer costs depend
  on whether a destination already aliases the same record. Compare fresh,
  alternating and already-aliased transfers. Do not extrapolate a transfer
  microbenchmark to the combined workload.
- The independent operation list uses two explicit literal policies. Only the
  materialized policy is a baseline. No result here validates an integrated
  interpreter, an ECMAScript edition, Test262 coverage or cross-platform execution.

## Allocation lifetime control

Run the release probe `allocation_lifetime WORDS COUNT WIDTH MODE` in a fresh
process for every sample. WORDS and WIDTH are positive counts of u32 words.
COUNT is the number of preallocated WIDTH buffers. Each argument is bounded
by 1024. Use hold to keep them live, pop to release one, release to clear
them all, or reuse to keep them live and recycle one result across batches.
Output repeats the arguments followed by iterations per batch and four
elapsed times in nanoseconds. The first reuse batch includes initial allocation.

Sweep consecutive counts with the same CPU affinity, then repeat with
different widths. Record the full distribution and process configuration.
Allocator state can shift a slow band by one or more objects. Keep the original
arithmetic inputs unchanged and report this diagnostic separately.

For fresh allocations, append `--stages` after `hold`, `pop`, or `release`
to separate reserve, fill and drop costs. The output repeats the four input
fields followed by `stages`, the iteration count and four nanosecond totals.
The last total measures adjacent clock reads. Each stage includes timer
overhead. These instrumented totals do not replace uninstrumented timings.
Sweep adjacent counts again for each binary and launch configuration.
Changes to argument handling or the launcher can alter initial heap state.
Use a fresh process for each sample and compare equal histories.

## Launch sensitivity

Run `python ../tools/magnitude_launch.py CURRENT --baseline PRIOR --reference REFERENCE --rounds 10`
with the signed-integer executables. Each invocation selects the same executable
path for a given arm while varying the ASCII length of the first argument
(program name). No file is renamed. The default sweep covers 8 to 128
characters in steps of eight. Ruvex runs with and without a 1024-word pool.
The optional reference runs its own default allocator. Retain all JSON lines,
including slow launches. Group by width pair, operation, pool policy, length
and seed before comparing arms. The per-row timings are batch nanoseconds.
The runner checks all non-timing columns and binary digests. A failed run
invalidates the partial output. Startup time is excluded, but argument parsing
can affect the initial heap state. This control cannot identify the allocator
implementation responsible or establish an intrinsic cost of the operation.

For independent owned results, vary the spare buffer count separately
from the word budget. For example, append the following to the launch command
with a current probe and a reference supporting live batches.

```text
--live 64 --retain 16 --duration 3 --scatter --spare-slots 16 64 --spare-words 1024 8192
```

Each pair of limits applies to the pooled Rust arms only. The default is
16 slots and 1024 spare 32-bit words. The word limit excludes live results
and pool metadata. With 24-byte Vec headers, 64 slots cost 1152 additional
bytes over 16 even when empty. Report this separately from buffer capacity.
The runner verifies the renewal count, retention, release order mode and
batch size before recording the usual seven numeric fields. Group records
by the complete flags list. A baseline must accept the selected flags.
Keep unpooled and pooled results separate when comparing allocation policies.

## Magnitude cancellation

Run `magnitude_cancellation 6194943` in release mode. Use a seed greater
than one so toggling its low bit preserves the input width. Each row lists
input words, surviving XOR words, elapsed nanoseconds for 16,384 operations
after 128 warmups, total result length and retained spare words. A one-slot
pool has an idle word budget equal to the input width. Results of zero to
two words fit inline. Larger results are recycled explicitly after use.
The three-word control repeats the full-width control at width three.
For nonnegative inputs, when the upper result word cancels and current
capacity cannot hold the original width, the owned path can trim before
reserving. Inline outputs then need no new allocation. A sufficiently
large spare instead permits a single forward write followed by normalization.
The input budget is charged in full in both cases.
This Rust-only diagnostic measures repeated normalization and recycling.
It does not cover random signed operands or independent allocation.

## Integer ownership diagnostic

From this workspace run
`cargo test --release --features diagnostic-general -p ruvex-magnitude --lib magnitude_stages -- --ignored --nocapture`.
Rows contain the width in 32-bit words, iteration count, then batch times
in nanoseconds for a direct read, a non-inlined ownership round trip, an
empty buffer checkout and return, a raw copy, owned negation, raw magnitude
AND, known AND and runtime-selected AND. Each batch follows 256 warmups.
The copy and AND controls use the same bounded pool and expose their complete
output to an optimization barrier. Inputs are positive and the leading AND
word is nonzero. The raw controls omit sign, normalization and budget checks.
The ownership round trip includes replacing the source with zero. Compare
as separate workloads, not additive stages or cross-engine timings.

## Signed logic diagnostics

Use `signed_integer SEED --logic --signs=++` and repeat with `-+`, `+-`
and `--` as the option value. The first character controls the left input,
the second the right. Complement only uses the left input. Each run keeps
the same generated magnitudes, widths and order. Omit the option for the
original mixed-sign reference stream. Fixed signs are Rust-only diagnostics.
Compare full word digests across independent, recycled and destination
results for each sign pair before interpreting elapsed time. A sign change
can change the result width as well as the carry and borrow paths.

## Reusable integer destinations

Use `signed_integer SEED --logic --destination` for AND, OR, XOR and complement,
or `--shifts --destination` for both shift directions. Without a group flag,
`--destination` measures subtraction and multiplication. Addition is covered
by correctness tests only. Arithmetic and binary logic use a bounded pool
when a result shrinks to inline storage. The driver allows up to four spare
allocations with a combined capacity of 1,024 words (4 KiB). The API permits
a caller-selected slot count, including zero. The active result and fixed
headers are separate from this limit. The same implementation produces the complete `--words`
validation stream. Each operation starts with an empty destination, replaces
its value after consumption and drops the last value inside the timed region.
For `--division --destination`, each operation computes both quotient and
remainder and consumes the selected output. Count both live buffers separately.
Division uses no spare pool. Division excludes `--live`. All destination modes
exclude `--spare-words`.

Use `signed_integer SEED --slot` with any operation group to measure
the generic borrowed result API. The slot owns the current integer and up to
four idle buffers sharing a 1024-word idle budget. Consume the borrowed
result before the next write, or detach it with `take()`. This diagnostic
excludes simultaneous live results, manual recycling and explicit destination
mode. Compare separately from independent owned results.

For `arithmetic SEED COUNT MODE LAYOUT`, append `--fold` to evaluate
the dependent chain with `numeric::sum_projected`. Keep the default loop as
a separate control. Both skip non-numbers and accumulate in source order
without reassociation. This measures a numeric projection, not JS coercion.
Compare within each storage layout and count, retaining all four checksums.
For wide, packed and mixed layouts, `--column` uses checked range reductions
for the nullish count and ordered sum. Wide cells accumulate nullish flags in
blocks of 32 with a scalar tail. Packed cells scan the contiguous words.
Packed cells skip per-element escape resolution only while the column has no
live escapes. The reduction borrows storage without copying or reordering.
For the single and adjacent additions in this mode, packed and mixed columns
also acquire a direct numeric reader before timing the repeated scans. Its
shared borrow excludes mutation. Setup is excluded, so these results measure
reuse, not one-off access. Wide columns and columns with live escapes retain
checked point access. The default and `--fold` modes keep point access too.

Run `python ../tools/magnitude_width.py PATH_TO_MAGNITUDE_WIDTH` for a
fresh-process allocation sweep. Each row pins live minus one word vectors
and one independently owned input magnitude. The probe measures allocation
and drop, slice copy and drop, signed construction and drop, then complement
and drop. Each layer includes 128 untimed warmups and 16,384 timed operations.
The counts exclude unrelated process allocations. Keep all batch durations
because allocator state can vary between launches. A discontinuity shared by
the raw vector control is not evidence of a slow arithmetic algorithm. Do
not pad allocations, change reference cases or discard slower runs.

Run `magnitude_cycle 1238437` and repeat with `--match` to compare default
LIFO recycling with explicit `Buffers::prefer_capacity` hints. Each batch
creates eight independently owned negated results before recycling. The
hint uses the input magnitude width, which is also the exact result width
for negation. Rows give first width, idle budget in words, rotation (fixed,
cyclic or seeded), batch-loop nanoseconds, consumption checksum and final
idle words. The two 128-word uniform groups repeat the same budget as a
control. Compare rows by position. This is a Rust-only allocation diagnostic.
Hints can cost more than they save for uniform widths or loose budgets.

Run `python ../tools/shift_lifetimes.py PATH_TO_SIGNED_INTEGER` to check
consumption order, renewal metadata and result digests across storage modes.
For a capacity boundary, use `58133771 --shifts --case=128x128 --live=8 --scatter`
with `--spare-words=1024`, 1055 and 1056 separately. The left shift produces
132 words per result. Eight simultaneous results require 1056 spare words
to recycle a full batch, assuming exact capacities and at least eight slots.
Check actual capacities on each platform. Compare `--destination` separately
because it keeps eight writable results instead of returning them to the pool.

For arithmetic, logic and shifts, combine `--destination` with `--live=N` to write
N independent results before consuming any of them. Live shifts are a Rust-only
lifetime diagnostic. Compare checksums across storage modes and full digests
against single-result shifts. Do not infer a cross-engine ranking. With `--retain=K`,
each renewal consumes the previous retained set, then swaps K new results
into it in consumption order. The retired buffers become writable only at
renewal. The first renewal uses empty replacements. Count up to N + K
destination buffers in addition to the shared spare. Initialization, swaps
and final destruction are timed. The full-word digest checks each operation
separately. The timed checksum checks low words and consumption order.
Keep these numbers separate from fresh allocation and explicit recycling.

## Repeated read-only field scans

For the split edit runs of `dictionary` and `field_mutation`, compare the
default direct scan with `FIELD_PROJECT_SCAN=1` using separate processes.
Unset `FIELD_LOOKUP_SCAN` during these comparisons. Both scans visit each
row in insertion order for 32 passes and produce the same digest. The
projection copies resolved atom tokens and full numeric values once after
the edits. It charges allocation, conversion, repeated reads and destruction
to the scan. No checksum or arithmetic result is cached. Random reads still
use the original store. Report both paths separately. The reference reads
stored tokens, while the direct Rust scan resolves checked handles per pass.

Set `FIELD_PROJECT_BYTES=1` along with projection mode in a separate untimed
run to emit temporary backing capacities to standard error in case order.
These are additional to the retained store sizes on standard output.
A projected scan needs temporary memory and stable input. It cannot stand
in for a single traversal, edits interleaved with reads or a live view.

The projected field probe pairs a 32-bit token with eight native-order bytes
for the numeric payload. This avoids alignment padding and preserves the bit
pattern, including negative zero and NaN payloads. The bytes live only for the
scan and have no wire format. Uniform nonempty rows are visited four at a time
with a scalar remainder. Empty and variable-width rows retain their boundaries.

For known-length dictionary builds, set FIELD_RESERVE_PROPERTIES=1 to charge
the sum of the input lengths and a single shared link and value reservation
inside the build interval. Row indices still grow on demand unless FIELD_RESERVE_INDICES=1
is also set. This second flag charges a checked reservation per receiver for
its expected total number of names. It can be used alone. A reservation
does not publish names, guarantee future live slots, or prevent shrinkage.
Inline buckets may still widen when shared positions exceed their range.
Use sampler option `--reserve none|shared|indices|both` to record the
policy. Only none is an unknown-length build. The reference and shared
layout arm receive no hints, so use the dictionary arms against each other
to measure incremental reservation benefits. Compare only to
runs with the same input information. The option is rejected for incremental
growth and shared layouts. The default never uses the final length to reserve.

Unknown-length dictionaries reserve shared link and value capacity together,
starting at up to four properties per store and doubling within the live limit.
Reserved cells become initialized on insertion. Compaction may leave initialized
empty cells to reuse. Measure retained capacity after the first insertion as
well as after growth: a store with just one live property can retain space for
three unused pairs. This cost is per store, not per receiver. Compare build
times separately from repeated edits and scans. Reverse the width and stride
orders independently to check sensitivity to allocation history.

The optional `Dictionary::set_growth_allowance` applies only to automatic
growth. Once the current live prefix of the shared link and value buffers
reaches 16 KiB, a growth may request four times the current length instead
of twice, subject to the live-property limit. The extra request must fit
the byte allowance. A refused allocation retries ordinary growth. An
already enlarged buffer may retain capacity if a subsequent allocation
fails. The allowance excludes row buckets and allocator overhead and is
not a total memory limit. It defaults to zero.

Use `--growth-bytes` in the property sampler or `FIELD_GROWTH_BYTES` on
the dictionary binary. Do not combine it with explicit reservations.
Use `--global-limits` to keep the ceiling independent of the final length.
Record both the scan policy and the allowance. Compare each case with a
zero allowance, including retention at widths between capacity boundaries.

For a separate Rust-only capacity check, run `dictionary_growth wide` and
repeat with `--reverse`, then use `packed` and `mixed`. The two input orders
alternate or group 64 long and 64 short rows. Each row reports short width,
long width, pattern, allowance in bytes, live count, retained dynamic bytes,
and build nanoseconds. The timer excludes setup and validation. Each run
checks every key, value and lookup after building. This diagnostic does not
supply final lengths to the store or establish cross-engine rankings.

Set FIELD_LINEAR_SCAN=1 (sampler option `--scan linear`) to time one
`Dictionary::linearize` followed by 32 checked passes in split modes.
The clock includes checking every row, permuting slots, and repairing the
probe tables. The original key and value are read on every pass. No atom
tokens or decoded values are cached. The direct mode remains the control.

A row can be reordered in place only if it owns every slot between its
lowest and highest live indices. Fragmented rows still follow links. Each
borrow recomputes eligibility so ordinary edits need no invalidation step.
The borrow prevents mutation until its last use. The operation does not
release capacity or reorder observable keys. Account for the full store
when deciding whether repeated reads warrant the maintenance cost. Do not
extrapolate these 32-pass measurements to a single traversal.

Set FIELD_INTERLEAVE_SCAN=1 for an independent-row direct dictionary scan
in split modes. Four receivers share a loop with separate accumulators by default.
FIELD_SCAN_GROUP selects 2, 4 or 8 (sampler option e.g. `--scan interleaved-2`).
The scan still resolves every live atom and reads every value for all 32
passes. No field snapshot is created. The final fold retains receiver order.
Use this only for independent reductions. Callbacks may interleave across
receivers. Compare to the default sequential scan in the same binary.

Set FIELD_PREPARE_SCAN=1 for a private dictionary with fixed membership and
mutable values. Each entry stores a resolved 32-bit token and a 32-bit slot.
The scan reads the original value column on every pass. Preparation and
destruction are timed, including token resolution. FIELD_PROJECT_BYTES=1
reports extra capacity separately. Do not combine with other scan modes.
Treat this as a prepared traversal, distinct from both an unprepared scan
and a point-in-time copy. The probe has no writes between its 32 passes.

Set FIELD_PREPARE_SCAN=keys to retain each full key and slot instead.
Every traversal resolves the live atom and reads the live value. This isolates
the benefit of recording traversal order without caching atom payloads.
Compare with the direct and resolved-token modes at equal pass counts.
Include preparation, destruction and extra capacity in the comparison.
The sampler accepts `--scan keys-fresh-1` through `keys-fresh-32` and
the corresponding `keys-reuse-N` choices for powers of two.

With either preparation mode, set FIELD_SCAN_REBUILD to fresh or reuse for
eight preparations with four traversals each. Both include first allocation,
key projection on every rebuild, and final destruction. Reuse retains
only cleared buffers with the original row and item limits. The benchmark
uses unchanged input between builds to isolate allocation costs. Report
these runs separately from the default single preparation with 32 passes.

Set FIELD_SCAN_PASSES alongside FIELD_SCAN_REBUILD to choose a power of
two from 1 through 32. The sampler accepts e.g. `--scan fresh-1` and
`--scan reuse-8`. Unsuffixed fresh and reuse retain four passes per build.
The total remains 32 traversals, with 32 / passes independent preparations.
At one pass, every traversal pays the preparation cost. At 32 passes, there
is only one build, so no later build can reuse its storage. Compare per-case
ratios with direct and interleaved traversals using identical seeds and
layouts. Resolve the crossover separately for each workload and policy.

### Property order sensitivity

For a single interleaved capture, use `--rust-order paired` with a multiple
of 24 measured rounds. Each 24-round cycle uses six seeds, each in all four
case orders with a fixed process order for that seed. Each case order sees
all six process permutations. The reference always runs forward. Exclude
warm-up and pair by seed, width, stride and arm. Check actual case positions
before attributing spikes to data size. Report tails per order separately:
120 rounds supply only 30 observations per order, insufficient for P99.
Repeated reference processes with the same seed are not independent inputs.

Use the same seed and a distinct output for each of the four Rust orders.
The reference retains its original order. These are sensitivity checks,
not four independent reproductions of the reference. Match cases by width,
stride and seed. The sampler restores canonical order before comparing all
checksums and records the actual one-based case_position in each process.

```sh
for order in forward widths strides both
do
  python -B ../tools/property_samples.py --bin-dir "$BIN" --reference-dir "$REFERENCE" --seed 781011 --rounds 24 --mode split-delete --layout wide --global-limits --scan prepared --rust-order "$order" --output "$OUT/$order.csv"
done
```

The widths and strides options reverse the corresponding loop. Both
reverses the complete case sequence. Report cases faster in every order,
slower in every order, and those changing sides separately. Do not select
the fastest order or infer tail stability from a 24-round screen.
Use --scan to select direct, prepared, projected, interleaved, fresh or
reuse for the dictionary. The latter two default to eight preparations.
The sampler clears inherited FIELD_ controls in child processes and applies
the selected options explicitly. The held-write option retains its existing
environment default. Scratch bytes remain outside the store capacity column.

### Column read diagnostics

Run `column_reads SEED` in an ordinary release build with diagnostic-general.
The probe uses 4096 slots, the same seeded permutation across layouts and
64 traversals per timed phase. It checks every slot against the source
before timing, including all NaN bits and reference identities. Numbers,
singletons, references, conflicting NaNs and mixed values are separate rows.
The output is layout, family, consumer, access count and batch nanoseconds.

- `materialize` passes the whole decoded scalar through an optimization
  barrier. This includes compiler-dependent costs of exposing the value.
- `consume` folds numeric bits and nonnumeric tags with a rolling checksum.
  It verifies the checksum against the source after timing. Reference
  identities are not consumed by this fold.

Compare like consumers across builds. Neither cost represents an isolated
machine instruction or an external engine comparison. All heap setup,
randomization and source comparisons are outside the timed sections.

Run `column_reads SEED --resolve` separately to consume reference identities.
Each of the 4096 slots refers to a distinct live payload. Every third handle
is renewed before use. The probe verifies the decoded value and computes
the expected digest from the original payloads outside timing. Each timed
read decodes the scalar, resolves its handle through the owning heap, and
folds both the tag and the payload. This includes owner and generation
checks. Compare only with the same mode and executable configuration.

For order controls, append one of `wmp`, `wpm`, `mwp`, `mpw`, `pwm`, or
`pmw` to either command. Letters select Wide, Mixed, and Packed in execution
order. The default is `wmp`. Repeat each seed in all six orders and rotate
the order of executable launches independently. Keep raw timings grouped
by build, layout, family, consumer, seed, and order. Mixed and Packed use
the same packed cell type. This probe has no active registers and cannot
establish the relative cost of their register representations.

### Dictionary traversal diagnostics

Run `field_reads SEED` with an unsigned 32-bit seed. Use consecutive blocks
of eight seeds to balance phase rotation and construction order. Each row
reports layout, width, atom stride, edit flag, timed field visits, retained
dictionary bytes and four batch times in nanoseconds:

1. Visit keys and compare each with one pivot identity.
2. Visit keys and resolve every atom in its owner.
3. Read entries, compare keys with the pivot and consume numeric values.
4. Read entries, resolve all atoms and consume numeric values.

The unedited store inserts keys in a shuffled order. The edited store
inserts in ascending order and deletes and reinserts each name in the
same shuffle. Both yield identical logical entries. Construction, input
checks and warming are outside timing. Each phase checks its own digest
against a fold computed directly from the input and traverses 16 times.
These are alternative consumers, so timing differences are not additive
component costs. Atom storage is external to the retained dictionary bytes.
This probe measures internal access patterns only.

Set `FIELD_LINEAR_SCAN=1` on `field_reads` to order the same store before
the timed phases. The first two paths visit only keys using
`LinearScan::try_for_each_key`. The other two visit full entries.
By default this excludes ordering. Add `FIELD_ORDER_COST=1` to charge the
measured preparation once to each independent 16-pass phase. Do not sum
these inclusive phases. The scans remain warmed. Time preparation alone with `field_order`
and use the dictionary split benchmark for totals including maintenance.
Raw insertion order does not implement the ordering of ECMAScript own keys.

### Small dictionary capacity

Run `dictionary_capacity` to measure one receiver with no escape storage
under five different property limits. Output columns are layout, limit,
live field count or lifecycle event, fixed dictionary header bytes and
retained dynamic bytes. Count zero includes a live empty receiver. Removed
is measured after receiver deletion and trimmed after explicit compaction
and trimming. The root heap for input names, allocator overhead and the
diagnostic itself are excluded. Do not extrapolate the fixed header per
receiver when multiple receivers share one dictionary.

Run `field_order SEED` to time the first and second in-place ordering of
the same logical fields. The probe compares physical insertion order,
permuted storage, stripes across receivers and stripes with the last
logical field in the second physical stripe. Each line reports layout,
width, placement, retained bytes and two preparation times in nanoseconds.
The timed intervals exclude the subsequent ordered key and value checks,
lookup and deletion. Pair equal seeds and report preparation separately
from actual scans. A fragmented row may remain linked.

### Number predicates

Run `number_predicates SEED` with an unsigned 64-bit seed in release mode.
Each line reports input family, whether the safe range is required, elapsed
nanoseconds for 64 passes over 4096 prebuilt scalars, and the accumulated
true count. Before timing, every result is checked against finite truncation
and, for safe integers, the strict magnitude bound of 2^53. Use identical
seeds across builds and alternate process order. The probe covers integers,
fixed fractions, mixed integral and fractional numbers, boundaries, random
binary64 bits and mixed scalar types. This measures native predicates only.

### Number conversion and integer writes

Run `uint32_ops SEED` with an unsigned 64-bit seed. The release probe
measures 32 batches of 4096 conversions, 4095 adjacent XOR operations
or 4096 checked little-endian Uint32 writes per batch. Each output row
contains the distribution, operation, elapsed nanoseconds and checksum.
The oracle uses finite truncation and remainder outside timing. Compare
each input family separately, especially raw binary64 bits and exponents
63 through 83. A direct saturating cast can discard meaningful low bits.
These writes convert Number inputs and are distinct from native lane
benchmarks accepting already converted integers.

### Bulk typed view copies

Run `view_copy SEED` with an unsigned 64-bit seed. Pair identical seeds
between release builds, alternating process order. This native probe covers
every compatible source and target kind, a little-endian source, both target
byte orders and lengths 3, 257 and 4096. The 624 rows report source kind,
target kind, target byte order, element count, repetitions, elapsed batch
nanoseconds and a digest. The span starts one byte into its backing storage.
Before reporting, the probe compares the full output and guard bytes with
scalar conversions or, for the same kind, the original lane bytes in the
requested order. Report cross-kind, same-kind opposite byte order and plain
copies separately. Timing covers disjoint borrowed views. The kernel tests
cover both source orders, overlapping regions, rejected content families
and scratch limits. Native lane reads and JS execution are separate workloads.

For comparison with a little-endian native typed array, run
`view_copy SEED --native`. This mode starts at byte zero, uses the same
input payload without guard bytes and reports only little-endian targets.
The final column is a second digest. After computing the raw digest,
normalize NaNs only for cross-kind floating outputs. Preserve both signs
of zero, all non-NaN values and every same-kind bit pattern. Report raw
mismatches separately even when the second digest matches. These rolling
checksums are diagnostic, not proofs of byte equality.

Use `view_copy SEED --native --same` for the 36 same-kind cases with
256 times the repetitions to reduce timer quantization. Match the count
on the reference side. Do not combine these samples with short batches.
For QuickJS-NG the comparison calls the native typed array set helper
directly with zero offset, preallocated independent buffers and one
untimed warmup. It includes receiver and offset checks and may perform
property conversions that a borrowed view does not require. No JS program
is executed. This compares API costs, not isolated memory bandwidth or
interpreter speed.

### Same-kind copy alignment

Run `view_offsets SEED` in release mode to compare checked copies with
`copy_from_slice` on the same disjoint spans. The 48 cases cover all
eight-byte kinds, lengths 257 and 4096, and eight source/destination address
pairs modulo 4096. The ordered pairs are (0,0), (0,8), (8,0), (8,8),
(0,32), (32,8), (0,64) and (128,2048). Use consecutive residues across
seeds to rotate placement order and alternate the first measured operation.
Output columns are placement index, source and destination kind, byte order,
length, iterations, checked nanoseconds, digest and slice nanoseconds.
Both transfers check every byte outside timing. These are hot repeated
copies, not estimates of cold memory bandwidth.

### Variable-width array owners

Run `array_ragged SEED packed` (or `mixed`, `wide`) in release mode.
Each maximum width M in 4, 8, 16, 64 and 256 has an equal number of
owners for every length 1 through M. The owner count is the largest
multiple of M whose total element count fits 131072. A seeded shuffle
runs first, followed by sorted lengths with exactly the same histogram.
No array receives its expected length. Both passes construct empty
owners, append individual fractional numbers, then read own elements
in reverse index order and verify the digest outside the timed loop.

Rows give maximum width, grouped flag, owner count, build nanoseconds
(including owner creation), read nanoseconds, release nanoseconds,
retained bytes and digest. Bytes count the owner vector capacity and
retained backing storage, excluding allocator metadata and the input
length list. Compare candidates within each row. The grouped pass also
inherits allocator history, so order alone cannot explain a difference.
This is a storage policy comparison without a native engine reference.

### Separating traversal costs

For a separate [physical-order control](SLOT_ACCESS.md) build the
flexible probe with `FIELD_PHYSICAL_SCAN=1` and `FIELD_DIRECT_PASSES=1`.
Leave both scalar and linear controls unset. Use this control only when
the input is every live receiver in arena order. Verify the ordered
digest against the handle version. Unset the physical option for
permutations, subsets, duplicate handles and the primary comparison.

For `flexible`, the default timed scan calls the [read-only visitor](ORDERED_VISIT.md).
Set `FIELD_ITER_SCAN=1` alone to retain the pull iterator or
`FIELD_LINEAR_SCAN=1` alone to compact the order logs once inside the timer.
Keep these controls separate from per-name lookup. For example, build
`foundation-probe --bin flexible` with `FIELD_INLINE=4`, `FIELD_BRANCHES=4`
and features `diagnostic-general`. Run `flexible SEED ATOM_BASE --split-delete mixed`
using the first line from the matching native control as ATOM_BASE.
Add `table-atoms` for the single-lifetime registry comparison.

Build `flexible` with `FIELD_DIRECT_PASSES=1` to time one traversal of each
receiver in the [direct access comparison](DIRECT_ACCESS.md). The default
is 32. This compile-time option affects the visitor and its linearized
control in `--split-delete`. Leave iterator, lookup, projection and batch
options unset. Use the same pass count for the native digest loop, then
compare all output digests before pairing measurements. A single visit
can follow earlier untimed correctness checks. It measures a pass without
preparation and does not imply an empty hardware cache.

The flexible direct scan borrows the matching name and cell and checks
its number projection. Build with `FIELD_SCALAR_SCAN=1` to compare full
scalar decoding on the same store. Leave it unset for the direct
projection. Neither setting changes the prepared or linearized modes.
See [direct field reads](FIELD_REFS.md) for results and limitations.

Use `FIELD_PREPARE_SCAN=rows`, `fields`, `atoms` or `tokens` with the flexible
binary. The [field access comparison](FIELD_ACCESS.md) tests receiver
views and full keys paired with borrowed cells. Both resolve names at
visit time. The [atom batches](BORROWED_FIELDS.md) borrow resolved
names and cells or place checked payloads next to encoded cells.
Every mode includes preparation and destruction in the timer.
The [direct receiver study](DIRECT_SLOTS.md) compares both bound name modes
with unprepared visits. It separates full scalar decoding from numeric
projection and reports temporary space independently of receiver storage.
The [small-object results](SMALL_SCANS.md) separate the frozen borrowed
control from the frozen direct visitor.
The [borrowed receiver comparison](RECEIVER_LAYOUT.md) uses
`FIELD_PREPARE_SCAN=rows` with rebuild intervals of 1, 4 and 32 passes.
Keep these comparisons separate from the one-pass direct scan.
The [first-edit measurements](FIRST_EDIT.md) compare both batch forms
against their corresponding iterators. For launch sensitivity, record the
first width in the process separately from the first width-one case.
Repeat with `FIELD_REVERSE_WIDTHS=1` and `FIELD_REVERSE_STRIDES=1`.
Keep runs from stable and freshly copied executable paths separate.
With `FIELD_SCAN_REBUILD=fresh`, set `FIELD_SCAN_PASSES` to 1, 2, 4, 8, 16
or 32. Each run still performs 32 scans. A value of 1 rebuilds before
each scan. With neither rebuild nor passes set, one batch spans all 32
passes. Use `FIELD_PROJECT_BYTES=1` for the peak retained capacity of
these temporary buffers. Keep this separate from store capacity.

Set `FIELD_SCAN_PARTS` to an unsigned rotation (0 through 4) with
`--split-delete` and the default sequential scan. Leave all alternate
scan modes unset. For each input row the driver emits a separate stderr
line with four elapsed nanoseconds followed by four digests, each group
in brackets. The order of the columns is fixed even as timing order rotates.
These controls use key and entry iterators. Their timings cannot be
subtracted to estimate the cost of individual steps of the direct visitor.

1. Visit keys in insertion order and fold one plus the symbol flag.
2. Resolve keys in the atom owner and fold their payloads.
3. Consume entries and fold just the numeric value bits.
4. Consume entries and fold both resolved payload and numeric bits.

A second stderr line, `count NANOSECONDS DIGEST`, reports a fifth timed
control that folds checked view lengths without consuming any field.
The four original parts use the external enumeration APIs. The timed
default scan uses the selected store's ordinary scan path.

Each phase repeats 32 times. The two component checksums must sum modulo
2^64 to the complete checksum for each receiver and for the full batch.
The complete checksum must also match the ordinary scan. Neither partial
path is an equivalent engine comparison. Timings are not additive because
the paths share work, use different APIs and may overlap memory accesses.
Do not compare the first phase to raw pointer latency. It includes receiver
validation, iteration, key classification and checksum arithmetic.

### Own-name enumeration

Run `own_keys SEED packed` or use `wide` or `mixed`. This diagnostic
compares dictionary implementations, without a native engine reference.
Use matching seeds, rotate binary order and exclude warm-up. The rows
cover 1, 4, 9, 32, 257 and 2048 keys, with atoms only, a symbol suffix,
seeded mixed families or symbols only. The seeded mixture does not
guarantee both families at small widths. Every second receiver removes
and reinserts every third key before enumeration.

An independent stable ordering of the edited input verifies each receiver
outside timing. The timed loop performs 16 passes, resolving each handle
in a common test registry and folding its payload and symbol flag. Columns
are width, family distribution, receiver count, elapsed nanoseconds,
retained dictionary bytes and digest. Match the final two columns between
runs. This measures grouped own names only. Insertion-order entry scans
and value decoding are measured separately.

### Signed integer allocation control

Set `FOUNDATION_ALLOCATION_CONTROL=1` for a single `signed_integer` case,
for example `signed_integer 52027 --logic --case=16x1`. Repeat in fresh
processes with the same seeds and with `--spare-words=1024`. Compare the
result digests before comparing durations. Unset the variable for normal runs.

After all timed operations, while inputs are still in scope, stderr reports
`reserve_u32 words repetitions elapsed_ns` for widths N, M and N. Each
iteration reserves an empty vector with the requested capacity and drops it.
This is a separate allocator control. Do not subtract it from operation time
or filter slow samples. Keep the original distributions and report any
correlation separately. Heap state can change when the input buffers drop.
The control adds process time and may affect process-wide memory metrics.

### Shift boundary coverage

Use `signed_integer SEED --shift-grid` for the independent Rust-only matrix.
It covers 14 input widths from one to 65 words and shifts by 31, 32, 33,
63, 64, 65, 96 and 128 bits in both directions. Keep the 224 rows separate
from the 24 rows of the native comparison (`--shifts`). Compare whole-word
left shifts, partial left shifts and arithmetic right shifts independently.
Run `python ../tools/shift_lifetimes.py PATH_TO_SIGNED_INTEGER --shift-grid`
to check dimensions, digests and retention across storage modes. Before
timing lifetime controls, this also compares every signed word with Python
integer shifts across owned, slot, destination and two pool settings. Each
seed checks 71,680 complete results, including sign extension.

### Column copy and root density

Build the release probes with the diagnostic-general feature. Run
`python -B ../tools/column_pairs.py --bin-dir DIR` with the directory containing
`column_copy` and `root_density`. It verifies row order, dimensions, paired
storage sizes and independently generated root checksums. Keep both raw
probes available for separate inspection. The first two rounds are warmups.

- Copy ratios divide batch time by scalar time. Each of the 24 paired
  rounds writes 262,144 cells from alternating banks. Cases identify
  layout, range length and escape stride (zero disables conflicts).
- Root ratios divide Packed time by Wide time. Each of 32 pairs walks
  8,192 cells 96 times. Cases identify whether conflicting NaNs are allowed
  among nonreferences and the reference threshold out of 256. At 256 all
  inputs are references. Mixed has the same cell representation as Packed.
- These comparisons are internal. No VM or external engine runs here.
  The reported median is over paired elapsed ratios. Individual element
  latencies cannot be inferred from these batch clocks.

### Repeated dictionary scans

Run `python -B ../tools/scan_curve.py --bin-dir DIR --reference-dir REF --layout wide --seed 361233 --output NEW.csv`.
Select one layout per run. Use `--policy reuse` (default) or `fresh` for
resolved tokens. The corresponding `keys-reuse` and `keys-fresh` modes
resolve atoms at every visit. Each round rotates eight process positions
and checks all six checksums on 34 cases. Round -1 is warmup. Each of
the 16 measured rounds performs 32 visits per case, including preparation
and destruction, with 1, 2, 4, 8, 16 or 32 visits per preparation.
The raw clocks are batch nanoseconds. The printed crossover is the first
measured visit count with a paired median below one at that count and
every higher count. It is descriptive, not a confidence bound. Do not
treat the prepared result as an unprepared scan or omit index memory.

### Dictionary position reads

Run `field_positions` to compare `Fields::entry_at(i)` with
`fields.entries().nth(i)` on permuted Wide rows. Both acquire a fresh
view and check the key and value on every read. The probe alternates
method order for 20 rounds per position. Exclude the first two rounds.
Divide elapsed nanoseconds by reads and pair by width, position and round.
The position is in raw insertion order, including symbols. Selection walks
at most the shorter distance to an endpoint and uses no index allocation.
Keep using the forward iterator for sequential scans. Repeated positional
selection across an entire row can take quadratic time. These clocks
measure independent Rust APIs and have no external reference arm.

### Append-only name ownership

Build the two property probes twice in separate output directories. Use
`--features diagnostic-general` for the mutable heap and
`--features diagnostic-general,table-atoms` for the append-only table.
Run the same seed, atom base, mode and layout for both. Compare all
checksums before timing. The table accepts arbitrary payloads and verifies
identity with a range check. The driver still reads each name from its
owner on unprepared scans. No payload is inferred from the input sequence.

Set FIELD_ATOM_BYTES=1 to print the name registry's dynamic capacity to
stderr. It excludes the outer registry header, allocations owned by payloads
and the input key vector. Registry construction precedes the field clocks.
Account for it in process measurements. The table is suitable for names
with a single lifetime. It cannot remove individual entries or replace a
weak interner. Keep the heap for independently reclaimable names.

### Dictionary scan amortization

Release field_order with diagnostic-general and table-atoms. Set FIELD_VISITS
to the visit count below. Compare an unset FIELD_LINEAR_SCAN with 1 in
separate processes, rebuilding identical rows from seed 812991 + 807*j.
Each sample times one optional linearize plus all visits, including name
resolution and a rolling key/value digest. Construction is outside timing.
Eight paired seeds (j=0..7, alternating order) after one warmup pair per
count, shared load. All 3,360 paired digests and retained byte counts matched.
Median elapsed ratio to direct entries across widths 4, 13, 64, 512, 4096
and seeds for permuted rows (delete and reinsert within each row):

| Layout | 1 | 2 | 4 | 8 | 16 | 32 | 64 |
|---|---:|---:|---:|---:|---:|---:|---:|
| Wide | 4.17 | 2.34 | 1.37 | 0.90 | 0.66 | 0.54 | 0.47 |
| Mixed | 4.15 | 2.50 | 1.69 | 1.30 | 0.90 | 0.98 | 0.79 |
| Packed | 4.20 | 2.54 | 1.75 | 1.31 | 1.12 | 0.99 | 0.93 |

Striped and interior rows retain fragmented links. At 64 visits their
layout medians ranged from 0.99 to 1.03. Keep ordering explicit. These
pooled observations cannot select a universal threshold or establish
performance relative to another engine.

### Shift loop experiments

Release diagnostic-general, signed_integer --shifts, 1,024 spare u32 words
on the Rust side, native QuickJS-NG reference. Rotate all six execution
orders five times with seed 28734 + round (zero based), discard the first
rotation and compare paired elapsed medians per row. Shared machine.
The baseline won 23/24 row medians in each comparison. The three-word
input shifted left by 64 bits took 1.20–1.22 times the reference time.
This is a pooled-result comparison, not a general allocation result.

- Combining neighboring words into u64 pairs for partial shifts gave a
  median candidate/baseline ratio of 0.997 across rows. The 64-word and
  128-word inputs regressed to 1.77–2.33 times baseline in both directions.
  Full signed arithmetic matched the independent 71,680-result oracle.
- Moving whole-word left shifts ahead of carry sizing gave 1.001 overall
  and 1.00 on the remaining slow row. Two partial left shifts regressed
  by 15–16%. Neither candidate was retained.

### Signed integer lifetime sensitivity

Run python -B ../tools/allocation_pairs.py PATH_TO_SIGNED_INTEGER with a
diagnostic-general release binary. The default 16x1 case alternates two
fresh processes per seed. Each emits all operations, followed by three
allocator controls shared by the rows of that process. Compare both result
digests before reporting. Do not count repeated controls as new samples.

Across 24 pairs per group (seeds 7773185 through 7773208), the owned NOT
and right shift batches exceeded 5 ms in 16 and 17 processes respectively.
The first 16-word reserve control crossed the same descriptive threshold
in exactly those processes. With 1,024 spare words the operations never
crossed it, even though the controls did in 11 and 13 processes. Batch
medians were 23.241 vs 0.175 ms for NOT and 23.607 vs 0.343 ms for right
shift. This association does not identify an allocator implementation
cause. It applies to sequential consumption, not simultaneously live results.

Separate native QuickJS-NG comparison, 32 measured seeds starting at 7773185
after four warmups, rotating all four modes with direction reversed every
four rounds. Each row uses its paired median elapsed ratio. Shared load.

| Result lifetime | Logic wins / 48 | Median ratio | Shift wins / 24 | Median ratio |
|---|---:|---:|---:|---:|
| Owned | 20 | 1.481 | 9 | 1.808 |
| Recycled, 4 KiB | 47 | 0.595 | 23 | 0.722 |
| Reusable destination | 48 | 0.561 | 24 | 0.581 |

A reusable destination requires caller cooperation. Wins here count medians
only. Pooled 4x4 OR was near parity (1.002, faster in 15/32 pairs). Pooled
three-word left shift by 64 bits remained slower (1.215, 0/32 pairs).
Overwriting an initialized low word and copying only the suffix for pooled
NOT increased the median row ratio to baseline to 1.190 in a separate
24-round comparison. Keep the full copy and low-word overwrite.

### Simultaneously live signed logic outputs

The optional --destination arm in magnitude_launch.py writes independent
caller-owned outputs. Filter on flags to distinguish it from owned output.
The pooled field describes explicit spare-word arms only. The native
reference receives only the shared lifecycle flags.

Release diagnostic-general, mixed signs, scattered consumption. Rotate all
six permutations of destination, pool and QuickJS-NG five times starting
at seed 784451. Discard the first rotation. The pool has 16 slots and 1,024
idle words. Each cell shows the median of 48 paired row medians relative to
the reference and the count below 1. Shared load, 24 measured seeds.

| Live / retained / renewal period | Destination | Pool |
|---|---:|---:|
| 8 / 0 / 1 | 0.568 (48) | 0.685 (41) |
| 16 / 4 / 3 | 0.561 (48) | 0.709 (40) |
| 64 / 16 / 3 | 0.589 (48) | 1.309 (19) |
| 64 / 64 / 256 | 0.498 (48) | 1.100 (22) |

For 64 / 16 / 3 the following elapsed percentiles summarize the sum of
48 timed batches per process, not individual operation latency. Nearest
rank P99 is the maximum at this sample size. Process cycles and peak
working set include startup and validation. Both are medians.

| Arm | Median ms | P95 ms | P99 ms | Million cycles | Peak KiB |
|---|---:|---:|---:|---:|---:|
| Destination | 12.81 | 13.16 | 13.53 | 38.73 | 3728 |
| Pool | 37.76 | 39.87 | 41.25 | 96.23 | 3724 |
| QuickJS-NG | 35.56 | 37.67 | 38.28 | 93.17 | 4528 |

Independent launch sensitivity check with the same lifecycle:

~~~text
python -B ../tools/magnitude_launch.py RUST --reference NATIVE --rounds 14 --lengths 24 96 --destination --live 64 --retain 16 --duration 3 --scatter --spare-slots 16 64 --spare-words 1024 8192
~~~

All 196 launches matched their per-seed controls. With 16 slots, increasing
the idle budget from 4 to 32 KiB changed the ratio from 1.367 to 1.343
(19 wins each). With 64 slots the respective ratios were 0.956 (28) and
0.765 (38). Destination reached 0.599 (47), so a stable sweep of all rows
is not established. Use independent destinations for known output lifetimes.
A larger pool alone cannot provide the same ownership contract. The native
driver accepts live logic but not live shifts, so these comparisons apply
only to logic.

### Signed destination low-word correction

Correct the least significant word separately for signed operands. Visit
higher words only while a borrow or carry remains. Positive pairs keep the
unsigned path. No input width or operation-specific threshold is involved.

Repeat the 64 / 16 / 3 scattered logic test with previous destination,
updated destination and native QuickJS-NG in all six orders, repeated 19
times starting at seed 931728. Discard the first six runs per arm. The
108 remaining seeds matched on dimensions, renewal metadata, timed sums
and verification digests. Shared load. Time is the sum of the 48 timed
batches. CPU cycles and peak working set cover whole processes.

| Arm | Median ms | P95 ms | P99 ms | Median million cycles | Median peak KiB |
|---|---:|---:|---:|---:|---:|
| Previous | 12.603 | 13.555 | 14.696 | 37.65 | 3728 |
| Updated | 12.339 | 13.240 | 13.863 | 36.98 | 3732 |
| QuickJS-NG | 35.329 | 38.913 | 40.111 | 92.16 | 4528 |

The updated destination won all 48 paired row medians against the native
reference in this run and in the separate 14-round launch sensitivity
check above. Four-word AND moved from a near tie to 0.949 in the latter.
Against the previous destination, median ratios for AND, OR, XOR and NOT
were 0.966, 0.969, 0.993 and 1.003. XOR at 64x3 and 3x64 regressed by
2.7% and 3.2%, respectively. NOT code did not change. These measurements
do not establish a win for all result lifetimes or for each individual run.

### Unequal-width logic and operand order

Use signed_integer SEED --logic-grid --destination, then repeat with --swap.
This independent grid uses all 24 width pairs, including 12 additional pairs.
The reported dimensions always describe generation order. Swap exchanges
the already generated operands, including signs. AND, OR and XOR must match
in both directions. NOT complements the new first operand. The existing
--logic comparison remains at 48 rows. Run the independent oracle with
python -B ../tools/logic_grid.py PATH_TO_SIGNED_INTEGER. The default seed
781813 checked 61,440 full results across both orders and five storage modes.

For the low-word correction comparison, run both builds with the same grid
driver and --live=64 --retain=16 --scatter --duration=3 --destination.
Use 36 seeds starting at 781813. Reverse the four-arm order every seed and
exchange the starting operand order every two seeds. Discard four warmups.
Medians below are across the 24 paired row medians per operation. Shared load.

| Operand order | AND | OR | XOR | NOT |
|---|---:|---:|---:|---:|
| Generated | 0.959 | 0.949 | 0.982 | 0.992 |
| Reversed | 0.957 | 0.953 | 0.988 | 0.994 |

XOR won 20/24 and 19/24 medians. At 64x3 and 3x64 the generated order
ratios were 1.006 and 1.000, reversed 1.001 and 0.998. The earlier 2.7%
and 3.2% slowdowns did not reproduce at that magnitude with this driver.
Keep the original observations. No cross-engine inference applies to this
grid. Moving the long suffix copy earlier, using only four-word blocks,
and unrolling the scalar tail did not give consistent gains in the fixed
comparison. None was adopted.

### Mixed-width comparison

Use text_batches SEED UNITS 2 pooled-exact to preserve Latin-1 and UTF-16
as supplied, matching the native driver's width policy. Pool::copy still
narrows eligible text. Pool::copy_preserving_width charges wide spills to
the wide budget even when every unit fits in Latin-1. Neither API changes
the sequence of code units. At 1024 units, retaining input widths increased
peak live owner and store bytes from 170496 to 202752 in this fixture.

Compare the scalar and blocked implementations with the same pooled-exact
policy against the native driver. Rotate all six orders 19 times per size,
seed 2671835 plus zero-based round, discard the first six rounds. Release
diagnostic-general, shared load. All checksums matched. Lifecycle sums
creation, reads, comparisons and releases. Median columns use paired ratios.
Tail columns divide lifecycle nearest-rank percentiles across 108 samples.
No native allocation or byte equivalence is assumed.

| Units | Compare / scalar | Lifecycle / scalar | P95 / scalar | P99 / scalar | Lifecycle / QuickJS-NG |
|---|---:|---:|---:|---:|---:|
| 8 | 0.918 | 0.983 | 0.994 | 0.956 | 1.154 |
| 17 | 1.033 | 1.007 | 1.019 | 1.093 | 1.137 |
| 64 | 0.627 | 0.793 | 0.792 | 0.804 | 0.885 |
| 1024 | 0.639 | 0.680 | 0.688 | 0.704 | 0.405 |
| 8192 | 0.633 | 0.683 | 0.689 | 0.769 | 0.387 |

The comparison change retained the same live bytes at every tested size.
Short inputs remain open, particularly the 17-unit tail regression.

### Pool construction and wide comparison

Repeat the text_batches pooled-exact comparison for modes 0, 1 and 2 with
seed 6317631 plus round. Rotate all six permutations of previous, updated
and native QuickJS-NG 19 times and omit the first rotation. Release
diagnostic-general, shared load. Previous includes blocked mixed comparisons.
Updated inlines Inline::join and compares long wide strings in eight-unit
blocks. All checksums and both Rust storage footprints matched.

Paired median lifecycle ratios to native, plus updated / previous for mixed
inputs. P95 and P99 divide nearest-rank lifecycle totals across 108 samples.

| Units | Latin-1 | UTF-16 | Mixed | Mixed / previous | P95 / previous | P99 / previous |
|---|---:|---:|---:|---:|---:|---:|
| 8 | 0.770 | 0.744 | 0.792 | 0.685 | 0.676 | 0.620 |
| 17 | 0.818 | 0.750 | 0.822 | 0.723 | 0.689 | 0.655 |
| 64 | 0.716 | 0.502 | 0.724 | 0.816 | 0.823 | 0.749 |
| 1024 | 0.296 | 0.246 | 0.408 | 0.981 | 0.984 | 1.005 |
| 8192 | 0.630 | 0.118 | 0.390 | 0.999 | 0.976 | 0.946 |

At 17 mixed units median process cycles were 16.59, 13.85 and 18.04
million respectively. Median peak working sets were 3628, 3624 and 4420
KiB. These include startup. The eight-unit mixed comparison phase alone
regressed 18.6% even though lifecycle time fell. The default narrowing
policy was also screened with seed 471813 and four rotations, discarding
one. Its largest lifecycle regression was 2.4% at 1024 Latin-1 units.
Mixed narrowing changes the stored widths. Keep that control separate.

### Short Latin-1 ordering

Compare unsigned big-endian blocks in the shared prefix of short byte
strings. The last block may overlap bytes already known to match. Native
slice comparison remains in use beyond 32 shared bytes and below four.
The independent test covers every length pair from zero through 41,
multiple mismatches, equality, both directions and proper prefixes.

Repeat the preceding pooled-exact protocol starting at seed 8355619.
All 108 measured rounds per size matched checksums across all three arms
and Rust live, idle and retained bytes were unchanged. Comparison phases
are timed batches. Tail ratios divide separate nearest-rank percentiles.

| Latin-1 units | Compare / previous | P95 / previous | P99 / previous | Compare / native | Lifecycle / native |
|---|---:|---:|---:|---:|---:|
| 8 | 0.708 | 0.707 | 0.701 | 0.801 | 0.705 |
| 17 | 0.633 | 0.600 | 0.600 | 0.852 | 0.715 |

Both comparison rows won all 108 pairs against the native reference.
A separate 19-length screen (seed 4157613, 12 measured rounds) found
improvements at 16 lengths and comparison regressions at 4, 33 and 41
units. All 15 primary lifecycle medians remained below the reference.
Individual phases still have deficits. At eight units the wide comparison
regressed 7.2% against previous, and mixed comparison was 1.201 times
native. At 17 mixed units the ratio to native was 1.134. Overlapping
UTF-16 expansion and an earlier switch to block comparison did not improve
those mixed cases. Keep the existing mixed algorithm.

### Mixed order attribution and block width

Run mixed_order SEED to isolate first, middle, last, equal and prefix
comparisons. Each row reports units, pattern, comparisons, checksum and
nanoseconds for pooled owners, borrowed views and known-width slices in
that order. Rotate timing order with the seed. All arms borrow the same
payloads. View and slice preparation is excluded. Scalar iterator order
checks both directions before timing. These arms do not measure native
performance and their times are not additive.

The updated path widens 16 bytes at a time and keeps first-mismatch
resolution in a separate function. It needs no heap scratch space.
Repeat the pooled-exact three-arm protocol starting at seed 9123451
with 108 measured rounds after six warmups. All digests and both Rust
storage footprints matched. Phase ratios are paired medians except
P95 and P99, which divide separate comparison batch percentiles.

| Mixed units | Compare / previous | P95 / previous | P99 / previous | Compare / native | Lifecycle / native |
|---|---:|---:|---:|---:|---:|
| 8 | 0.999 | 1.005 | 0.988 | 1.197 | 0.798 |
| 17 | 0.590 | 0.584 | 0.571 | 0.670 | 0.692 |
| 64 | 0.469 | 0.472 | 0.478 | 0.391 | 0.522 |
| 1024 | 0.219 | 0.222 | 0.229 | 0.218 | 0.133 |
| 8192 | 0.215 | 0.229 | 0.236 | 0.201 | 0.146 |

Across modes 0 through 2, median wins against native were 15/15 creation,
5/15 indexed read, 13/15 comparison, 15/15 release and 15/15 lifecycle.
Mixed 8 lost every comparison pair. Latin-1 1024 was near parity at 1.015.
A 12-round screen starting at seed 76359 after six warmups covered mixed
lengths 15, 16, 18, 21, 23, 24, 25, 29, 31, 32, 33, 40, 47, 63, 65 and
257. All except 15 beat native comparison medians. Inputs shorter than
one full block retain the scalar implementation.

### Indexed access attribution

Run the release diagnostic-general text_index binary with a rotation of 0,
1 or 2. It reads 128 equal-length owners at 4,096 positions per owner
and checks both ends and out-of-range accesses outside timing. Each row
reports width in bytes, length, positions, total ns for owner/view/typed
slice, mean ns to prepare 128 views in reusable storage and checksum.

In 30 shared-load processes after three warmups, rotating the three read
orders, paired median prepared-view time was 0.715–0.841 of owner time
across Latin-1 and UTF-16 at 8, 11, 12, 22, 23, 64, 1024 and 8192 units.
Known-width borrowed slices took 0.574–0.639. Preparing views cost
0.57–1.02 owner passes excluding allocation. This measures repeated
access with changed working sets, not a speedup for one lookup per owner.
The independent QuickJS-NG batch uses string_get with caller-proven
indices. Keep the original checked owner benchmark for that comparison.
Neither clamping live lengths to capacity nor matching width before
slice indexing consistently improved both widths in screening.

### Single-tag pooled owners

Release diagnostic-general text_batches, pooled-exact vs previous nested
owners and QuickJS-NG 0.18.0. Modes 0/1/2 are Latin-1/UTF-16/mixed.
Shared load, seed 431239 + round, six warm-ups then 108 samples per row
cycling all six process orders. Checksums matched across all arms and
reported retained storage matched across Rust arms. Read and lifecycle
columns use paired median time ratios. P95/P99 divide separate sorted
lifecycle times at zero-based ranks 102/106. Cycles and RSS are paired
whole-process medians including startup. NG columns compare against NG,
all others against nested owners. Lower is better.

|Mode|Units|Read|Read NG|Lifecycle|Lifecycle NG|P95|P99|Cycles|Peak RSS|
|---|---|---|---|---|---|---|---|---|---|
|0|8|1.069|1.297|0.933|0.658|0.941|0.732|0.96|0.999|
|0|17|1.07|1.298|0.964|0.687|0.958|0.956|0.975|0.999|
|0|64|0.836|1.058|0.918|0.664|0.911|0.903|0.975|0.999|
|0|1024|0.907|0.887|0.987|0.292|0.986|0.988|0.99|0.931|
|0|8192|0.961|0.667|0.994|0.626|1.026|1.006|0.993|0.999|
|1|8|0.837|1.071|0.904|0.684|0.909|1.106|0.938|0.999|
|1|17|0.737|1.077|0.875|0.654|0.858|0.866|0.935|1.0|
|1|64|0.735|1.059|0.881|0.444|0.886|0.9|0.968|1.0|
|1|1024|0.881|0.894|0.979|0.239|0.98|0.963|0.985|0.949|
|1|8192|0.994|0.378|0.993|0.121|1.011|1.011|0.98|1.0|
|2|8|0.888|1.082|0.883|0.703|0.886|0.885|0.927|0.999|
|2|17|0.846|1.084|0.941|0.65|0.928|0.913|0.97|1.0|
|2|64|0.782|0.923|0.915|0.479|0.911|0.91|0.981|0.998|
|2|1024|0.919|0.846|0.984|0.135|1.005|1.107|1.001|0.943|
|2|8192|0.938|0.399|0.996|0.145|0.986|1.011|1.001|0.999|

The flattened tag improves lifecycle medians across all sizes but adds
about 7% to short Latin-1 reads. Tail results remain load-sensitive.
The pooled overflow retains its domain brand and logical length.

### Checked owner dispatch screening

The release x86-64 assembly of the pooled batch loop uses an indexed
indirect jump for the four representations. In the inline Latin-1 arm
it validates the stored length, then tests the requested position and
loads a byte. The checksum recurrence is inside the timed loop. This
does not establish branch misses as the sole source of the gap.

Same width-preserving batch matrix as above, with the single-tag owner
as baseline, seed 138157 + round, six warm-ups and 12 retained rounds
per cell in shared conditions. Values are paired median read time
ratios. Columns use Latin-1, UTF-16 and mixed inputs in that order.
All three checksums and both Rust storage reports agreed in each row.

|Candidate|Latin 8|Latin 17|Latin 64|UTF 8|UTF 17|UTF 64|Mixed 8|Mixed 17|Mixed 64|Faster of 15|
|---|---|---|---|---|---|---|---|---|---|---|
|Direct array access|0.881|0.858|1.083|1.027|1.143|1.102|1.055|1.082|1.073|3|
|Reverse encoding order|0.821|0.821|1.020|1.205|0.998|1.000|0.990|0.980|0.970|7|
|Start tags at one|0.975|0.993|1.188|0.997|1.011|1.002|1.073|1.092|1.110|4|
|Joint inline guard|0.845|0.887|1.093|1.025|1.134|1.108|1.030|1.082|1.093|2|
|Early inline Latin-1 slice|0.839|0.845|1.136|1.006|1.011|1.020|1.008|1.007|1.125|4|
|Checked inline slicing|0.812|0.819|0.977|0.991|1.183|1.177|0.977|1.074|1.363|5|
|Checked slicing throughout|0.990|0.998|0.993|0.997|1.105|1.167|1.079|1.187|1.083|5|
|High spill bit|0.989|0.991|1.004|1.114|1.096|1.114|1.074|1.082|1.001|6|
|High width bit|0.988|0.987|1.092|1.113|1.093|1.091|1.086|1.095|1.115|6|

None qualified for promotion. Reversing encoding order moved the
short-read penalty to UTF-16. Direct indexing and joint guards traded
short Latin-1 gains for slower spilled or mixed reads. These samples
are screening evidence only and do not replace the longer comparison.

### Recycled whole-word left shifts

Release diagnostic-general signed_integer --shifts, 1024 spare words in
both Rust arms, native QuickJS-NG 0.18.0. Shared load. Seed 58133771 +
round, 6 warmups then 108 rounds rotating all six orders. A fixed four-word
zero store covers up to four padding words when the initialized result
is large enough. The suffix copy overwrites overlap. No new allocation.
The three-word input shifted left 64 bits still takes 1.153 times NG.
P95 and P99 compare separate elapsed distributions against previous Rust.
Only the pooled whole-word left path changed. Other rows are controls.

|Words|Bits|Direction|Old ratio|NG ratio|P95 ratio|P99 ratio|
|---|---|---|---|---|---|---|
|1|1|Left|1.000|0.761|1.012|1.062|
|1|1|Right|0.992|0.666|0.996|0.948|
|2|2|Left|1.000|0.599|0.996|0.960|
|2|2|Right|0.999|0.604|0.984|0.971|
|4|4|Left|0.998|0.931|0.990|0.999|
|4|4|Right|0.975|0.935|0.959|0.962|
|8|8|Left|0.990|0.903|0.989|0.979|
|8|8|Right|0.989|0.941|0.989|0.987|
|16|16|Left|0.989|0.785|0.994|0.987|
|16|16|Right|0.982|0.806|0.978|0.970|
|32|32|Left|0.937|0.714|0.922|0.859|
|32|32|Right|0.970|0.762|0.972|0.960|
|64|64|Left|0.951|0.430|0.965|0.953|
|64|64|Right|0.984|0.434|0.958|0.965|
|128|128|Left|0.963|0.174|0.954|0.946|
|128|128|Right|0.973|0.164|0.976|0.963|
|16|1|Left|0.994|0.859|0.997|0.998|
|16|1|Right|0.987|0.807|0.989|1.009|
|64|3|Left|0.992|0.403|0.988|1.009|
|64|3|Right|0.996|0.400|1.000|0.979|
|128|16|Left|0.974|0.147|0.969|1.065|
|128|16|Right|0.980|0.207|0.974|0.970|
|3|64|Left|0.944|1.153|0.931|0.912|
|3|64|Right|0.999|0.160|0.999|1.004|

Process cpu_cycles paired median ratios vs previous Rust and NG were 0.989 and 0.439.

Process peak_rss paired median ratios vs previous Rust and NG were 1.000 and 0.843.

Independent --shift-grid (seed 58133940 + round, reverse alternating
order, two warmups then 48 pairs) improved 53/56 whole-word left
medians, median ratio 0.949. Widths 1 at 64 bits and 2 at 32 bits
regressed 3.0% and 2.1%. Short scalar loops and clearing then extending
the vector gave 1.001 and 1.109 in 24-pair screens and were rejected.
Python checked 71,680 full signed results and 3,360 lifetime rows matched.

### Shift ownership and dispatch controls

Release diagnostic-general, 1024 spare words, shared load. The previous
fixed-prefix implementation is the Rust denominator. For --shifts use
seed 691034 + round, six execution orders, six warmups then 24 pairs.
For --shift-grid use 691280 + round, alternating Rust order, two warmups
then 24 pairs. Grid columns are medians of 56 paired row medians each.
The NG column is the three-word input shifted left by 64 bits divided
by QuickJS-NG 0.18.0 time. All checksums agreed. The native driver
uses a u32 shift count; Rust normally passes a prebuilt BigInt. The
scalar control constructed the BigInt inside a separate checked entry
point and changed dispatch, so it cannot isolate conversion cost.

|Candidate|Whole left|Partial left|Whole right|Partial right|3 words vs NG|Worst grid ratio|
|---|---|---|---|---|---|---|
|Overlapping pair copies|1.003|1.004|1.002|1.001|1.117|1.038|
|Outline both builders|0.971|0.986|0.987|0.932|1.125|2.001|
|Reuse by capacity|1.025|1.007|1.034|1.013|1.187|1.068|
|Take buffer before writing|1.056|0.999|1.002|1.003|1.217|1.073|
|Scalar count control|1.077|0.983|1.118|1.090|1.241|1.180|
|Outline shift_words|1.083|1.085|1.088|1.054|1.273|1.206|

No promotion. Overlapping copies reduced the isolated deficit, but
whole-word left medians did not improve across the width grid. Moving
builders out of line introduced large partial-shift regressions.

### Shift launch sensitivity

Use magnitude_launch.py with --shifts --destination --reference PATH
--lengths 8 24 40 56 72 88 104 120 --rounds=8. Default seed 840720.
The same executable is launched under different argv[0] lengths. All
256 process outputs agreed on dimensions, pass counts and both digests.
Live shifts are Rust-only; combining live shifts and the native reference
is rejected. Without --shifts the original logic group remains the default.

Three-word left shift by 64 bits, paired median elapsed ratios against
QuickJS-NG on a shared host. Each length retains all eight seeds.

|Length|Owned|1024 spare words|Reusable destination|
|---|---|---|---|
|8|4.614|1.159|0.987|
|24|4.518|1.120|0.975|
|40|4.644|1.167|0.981|
|56|4.591|1.191|0.959|
|72|4.676|1.201|0.966|
|88|4.511|1.152|0.976|
|104|4.668|1.205|0.981|
|120|4.278|1.111|0.929|

The deficit persists across lengths for independently owned pooled
results. Destination reuse has a different lifetime contract. Its small
median lead does not demonstrate a win for ordinary ownership.

### Inline magnitudes and initialized product rows

Use signed_integer in release diagnostic-general with 1024 spare words
against the fixed-prefix Rust baseline and native QuickJS-NG 0.18.0.
Seed 918620 + round, all six orders, six warmups then 108 retained
rounds per group under shared load. Paired median wins against NG were
21/24 arithmetic, 48/48 logic, 23/24 shifts and 42/48 division.
These are pooled results, not independent allocator or VM timings.
The Option-based spare stack was rejected after shifts and logic slowed
in screening. Inline arithmetic now uses the full unsigned magnitude.
Long multiplication initializes the first row directly and extends the
initialized region by each carry. No input width or operation was removed.

All arithmetic rows and remaining non-winning controls follow.
The second dimension is a bit count for shifts. P95 and P99 compare
separately sorted batch times with old Rust at zero-based ranks 102 and
106. Shared-host tails can include preemption.

|Operation|N|M|Old ratio|NG ratio|P95 ratio|P99 ratio|
|---|---|---|---|---|---|
|left|3|64|0.999|1.156|1.000|1.002|
|subtract|1|1|0.572|0.786|0.567|0.561|
|multiply|1|1|0.396|0.081|0.395|0.392|
|subtract|2|2|0.558|0.711|0.558|0.545|
|multiply|2|2|0.663|0.884|0.674|0.699|
|subtract|4|4|1.011|1.315|1.032|1.043|
|multiply|4|4|0.668|0.938|0.663|0.668|
|subtract|8|8|1.026|1.210|1.046|1.079|
|multiply|8|8|0.739|0.881|0.732|0.761|
|subtract|16|16|1.002|1.068|1.001|0.968|
|multiply|16|16|0.880|0.502|0.866|0.854|
|subtract|32|32|0.996|0.807|0.987|0.977|
|multiply|32|32|0.984|0.846|0.983|0.980|
|subtract|64|64|0.999|0.767|0.993|0.974|
|multiply|64|64|1.003|0.831|1.004|0.999|
|subtract|128|128|1.001|0.521|0.995|0.905|
|multiply|128|128|0.888|0.846|0.855|0.850|
|subtract|16|1|1.007|0.943|0.782|0.679|
|multiply|16|1|0.585|0.718|0.583|0.577|
|subtract|64|3|1.013|0.378|1.052|1.057|
|multiply|64|3|0.849|0.684|0.849|0.867|
|subtract|128|16|1.004|0.192|1.009|1.007|
|multiply|128|16|0.975|0.757|0.975|0.974|
|subtract|3|64|1.004|0.372|1.042|1.029|
|multiply|3|64|0.851|0.589|0.854|0.849|
|divide|16|1|1.001|1.052|0.987|1.030|
|remainder|16|1|1.001|1.019|0.994|1.027|
|remainder|64|3|1.001|1.005|0.998|1.030|
|divide|7|3|1.002|1.160|1.014|1.029|
|remainder|7|3|1.002|1.126|1.011|1.026|
|divide|13|6|1.000|1.006|1.003|1.003|

Arithmetic process cycles were 0.682 of old Rust and 0.255
of NG. Peak process RSS was 1.002 and 0.853 respectively.
The independent Python oracle checked 35,840 results on 2,560 inputs.

### Initialized sum buffers

Release diagnostic-general signed_integer, 1024 spare words vs previous
Rust and QuickJS-NG 0.18.0. Shared host, seed 725178 + round, six
warmups then 108 samples rotating all six orders. A matching initialized
buffer takes the overlap and remaining suffix before ownership transfer.
Comparing the first distinct high limbs also determines the result sign.
This applies to both addition and subtraction. The native arithmetic
comparison times subtraction and multiplication only.

Paired median wins against NG were 24/24 arithmetic, 48/48 logic,
23/24 shifts and 43/48 division. All arithmetic and all other cases
at or above 0.97 of NG time are below. Old and NG are paired median
ratios. P95 and P99 compare batch ranks 102 and 106 against previous
Rust. Wins count strictly faster individual pairs against NG.

|Operation|N|M|Old|NG|P95|P99|Wins of 108|
|---|---|---|---|---|---|---|---|
|left|3|64|1.003|1.156|1.014|1.008|0|
|subtract|1|1|1.001|0.785|0.992|1.044|107|
|multiply|1|1|0.999|0.081|1.008|0.989|108|
|subtract|2|2|1.002|0.714|0.996|0.825|107|
|multiply|2|2|1.001|0.890|0.998|0.992|106|
|subtract|4|4|0.705|0.926|0.724|0.910|106|
|multiply|4|4|1.003|0.938|1.003|1.131|104|
|subtract|8|8|0.714|0.865|0.707|0.735|107|
|multiply|8|8|1.009|0.891|0.973|0.910|107|
|subtract|16|16|0.735|0.790|0.744|0.785|107|
|multiply|16|16|1.007|0.509|1.015|1.402|108|
|subtract|32|32|0.781|0.637|0.765|0.701|107|
|multiply|32|32|1.005|0.851|1.001|0.878|107|
|subtract|64|64|0.866|0.664|0.850|0.854|107|
|multiply|64|64|0.997|0.832|1.015|1.028|107|
|subtract|128|128|0.915|0.472|0.934|0.928|108|
|multiply|128|128|0.999|0.846|1.000|1.003|107|
|subtract|16|1|0.765|0.721|0.784|0.866|107|
|multiply|16|1|0.998|0.730|1.004|0.993|107|
|subtract|64|3|0.761|0.290|0.745|0.767|108|
|multiply|64|3|0.995|0.683|1.013|1.017|107|
|subtract|128|16|0.809|0.158|0.798|0.802|108|
|multiply|128|16|1.000|0.759|1.000|1.115|107|
|subtract|3|64|0.765|0.282|0.748|0.765|108|
|multiply|3|64|0.990|0.586|1.026|0.996|108|
|divide|16|1|1.000|0.976|1.001|0.975|81|
|remainder|16|1|1.001|1.122|1.003|0.970|1|
|divide|64|3|0.999|0.971|1.023|0.999|97|
|remainder|64|3|0.999|1.006|1.020|0.999|41|
|divide|7|3|1.000|1.158|1.009|1.009|0|
|remainder|7|3|1.001|1.124|1.011|1.017|0|
|divide|13|6|0.996|1.005|0.998|0.995|45|

Arithmetic whole-process cycles were 0.950 of previous Rust
and 0.242 of NG. Peak RSS ratios were 0.996 and 0.850.
Python integer differential checks covered 35,840 results with seed
854023. Shared-load median changes close to parity need independent
confirmation before attributing gains to unchanged code.

### Single-output signed division

The pooled remainder path omits quotient storage. A single-word divisor
needs only a running remainder. Quotient-only calls keep short scratch
on the stack and recycle larger blocks. Paired calls still return both
independently owned results. Original per-call work limits still apply.

Release diagnostic-general signed_integer, 1024 spare words per Rust arm,
seed 925371 + round, six warmups and 108 retained rounds rotating all six
orders on a shared host. Against native QuickJS-NG 0.18.0 the paired
median was lower in 48/48 division, 24/24 arithmetic, 48/48 logic and
23/24 shift cases. Wins count individual pairs against NG. Ratios below
one favor the current implementation. P95 and P99 compare elapsed ranks
102 and 106 to previous Rust. Includes every division row and controls
at or above 0.97 of NG time or over 1.02 of previous Rust time.

|Operation|N|M|Old|NG|P95|P99|Wins of 108|
|---|---|---|---|---|---|---|---|
|left|3|64|0.973|1.132|0.969|0.998|1|
|not|32|32|1.021|0.375|1.035|1.213|108|
|xor|16|1|1.023|0.969|1.025|1.035|93|
|and|64|3|1.025|0.334|1.001|0.999|108|
|or|64|3|1.023|0.316|0.997|1.005|108|
|xor|64|3|1.048|0.478|1.028|0.994|108|
|and|3|64|1.041|0.341|1.054|1.036|108|
|or|3|64|1.042|0.328|1.033|1.072|108|
|xor|3|64|1.044|0.481|1.031|1.026|108|
|not|3|64|1.024|0.727|0.977|0.966|108|
|divide|1|1|0.458|0.114|0.471|0.477|108|
|remainder|1|1|0.515|0.142|0.539|0.544|108|
|divide|2|2|0.552|0.118|0.560|0.556|108|
|remainder|2|2|0.796|0.177|0.779|0.773|108|
|divide|4|4|0.532|0.145|0.544|0.517|108|
|remainder|4|4|0.775|0.214|0.761|0.728|108|
|divide|8|8|0.543|0.146|0.555|0.560|108|
|remainder|8|8|0.793|0.211|0.774|0.738|108|
|divide|16|16|0.573|0.151|0.585|0.544|108|
|remainder|16|16|0.824|0.203|0.813|0.704|108|
|divide|32|32|0.611|0.094|0.637|0.657|108|
|remainder|32|32|0.843|0.121|0.851|0.829|108|
|divide|64|64|0.792|0.173|0.843|0.800|108|
|remainder|64|64|0.883|0.164|0.847|0.704|108|
|divide|128|128|0.828|0.122|0.823|0.802|108|
|remainder|128|128|0.902|0.102|0.908|0.749|108|
|divide|16|1|0.697|0.671|0.695|0.665|108|
|remainder|16|1|0.440|0.490|0.439|0.423|108|
|divide|64|3|0.963|0.934|0.964|0.944|108|
|remainder|64|3|0.967|0.973|0.969|0.925|98|
|divide|128|16|0.984|0.773|0.982|0.936|108|
|remainder|128|16|0.995|0.765|0.998|0.950|108|
|divide|3|64|0.354|0.056|0.362|0.355|108|
|remainder|3|64|0.881|0.550|0.881|0.824|108|
|divide|3|2|0.645|0.192|0.658|0.635|108|
|remainder|3|2|0.766|0.220|0.772|0.737|108|
|divide|7|3|0.741|0.855|0.741|0.735|108|
|remainder|7|3|0.791|0.889|0.796|0.769|108|
|divide|13|6|0.816|0.820|0.821|0.791|108|
|remainder|13|6|0.870|0.828|0.869|0.760|108|
|divide|15|14|0.641|0.232|0.638|0.635|108|
|remainder|15|14|0.779|0.262|0.791|0.772|108|
|divide|17|2|0.812|0.479|0.818|0.802|108|
|remainder|17|2|0.910|0.503|0.906|0.820|108|
|divide|23|7|0.902|0.853|0.908|1.085|107|
|remainder|23|7|0.928|0.864|1.171|1.085|94|
|divide|31|16|0.918|0.777|1.402|1.351|86|
|remainder|31|16|0.956|0.791|1.495|1.460|86|
|divide|47|5|0.953|0.812|1.093|0.999|105|
|remainder|47|5|0.959|0.833|1.046|1.023|104|
|divide|63|31|0.973|0.654|0.980|1.164|108|
|remainder|63|31|0.975|0.662|0.980|0.940|108|
|divide|96|17|0.984|0.770|0.991|0.949|108|
|remainder|96|17|0.986|0.774|0.983|0.966|108|
|divide|127|65|1.021|0.721|1.029|1.015|108|
|remainder|127|65|1.007|0.680|1.007|0.983|108|
|divide|128|127|0.944|0.273|0.923|0.919|108|
|remainder|128|127|0.911|0.201|0.905|0.910|108|

Division whole-process cycle ratios vs previous Rust and NG were
0.854 and 0.494. Peak RSS ratios were 1.001
and 0.852. Independent Python integer checks verified 35,840
results using seed 941267. Median wins do not imply consistent tail wins.

### Shift budgets and short transfers

The shift implementation charges the input before early returns and
accounts for inserted words in the left-shift path. A short whole-word
transfer copies the first and last pair when they cover the suffix.
The overlap writes identical data. Limits, signed rounding and the
independent ownership contract are unchanged.

Release diagnostic-general signed_integer with 1024 spare words in both
Rust builds, previous single-output division baseline and native QuickJS-NG
0.18.0. Shared host. Run --shifts, --logic, arithmetic and --division
with seed 1774501 + round, then reverse both the group order and six
permutations with seed 3197834 + round. Each sweep discards six warmups
and keeps 108 process triples per group. No samples removed after warmup.
Each sweep had lower paired medians and P95 in 144/144 cases against NG.
P99 wins were 142 and 128. In 136 cases both sweeps won at least 98/108
pairs. This does not establish a win for every tail or allocation mode.
Shift process cycle ratios vs previous Rust were 0.964 and 0.956,
peak RSS ratios 1.001 and 1.001. Arithmetic cycle ratios were 1.013 and
1.011. Six controls regressed by over 3% in both sweeps. Python checked
71,680 signed results, and 3,360 live output controls matched.

Below, each cell shows forward/reverse results. Old and NG are paired
median elapsed ratios. Tail ratios use separate elapsed ranks 102 and
106 vs NG. Wins are strict per-pair wins vs NG. N and M are driver
dimensions; M is a bit count for shifts.

|Operation|N|M|Old|NG|P95 NG|P99 NG|Wins|
|---|---|---|---|---|---|---|---|
|left|1|1|1.018/1.019|0.762/0.762|0.744/0.753|0.797/0.765|108/108|
|right|1|1|0.990/0.988|0.654/0.656|0.646/0.641|0.650/0.630|108/108|
|left|2|2|1.021/1.019|0.602/0.596|0.593/0.575|0.583/0.552|108/108|
|right|2|2|0.988/0.986|0.587/0.583|0.585/0.572|0.585/0.556|108/108|
|left|4|4|0.892/0.893|0.845/0.842|0.851/0.817|0.959/0.803|106/108|
|right|4|4|0.966/0.970|0.901/0.900|0.913/0.888|0.931/0.902|106/108|
|left|8|8|0.901/0.899|0.808/0.807|0.826/0.804|0.843/0.820|107/108|
|right|8|8|0.961/0.958|0.897/0.894|0.894/0.880|0.898/0.875|107/108|
|left|16|16|0.911/0.908|0.714/0.710|0.714/0.698|0.725/0.697|107/108|
|right|16|16|0.949/0.948|0.769/0.769|0.772/0.775|0.763/0.922|108/107|
|left|32|32|0.903/0.896|0.621/0.618|0.539/0.579|0.571/0.610|108/108|
|right|32|32|0.944/0.944|0.715/0.711|0.722/0.727|0.752/0.838|108/108|
|left|64|64|0.897/0.892|0.380/0.379|0.393/0.384|0.396/0.380|108/108|
|right|64|64|0.934/0.934|0.410/0.406|0.421/0.426|0.426/0.432|108/108|
|left|128|128|0.902/0.908|0.156/0.154|0.163/0.161|0.163/0.163|108/108|
|right|128|128|0.979/0.979|0.159/0.159|0.163/0.167|0.158/0.167|108/108|
|left|16|1|0.913/0.911|0.785/0.782|0.775/0.759|0.788/0.751|108/108|
|right|16|1|0.951/0.948|0.770/0.767|0.770/0.758|0.768/0.757|108/108|
|left|64|3|0.932/0.928|0.375/0.376|0.378/0.372|0.372/0.374|108/108|
|right|64|3|0.959/0.958|0.380/0.381|0.386/0.379|0.379/0.374|108/108|
|left|128|16|0.946/0.949|0.141/0.142|0.145/0.141|0.145/0.140|108/108|
|right|128|16|0.979/0.980|0.205/0.205|0.209/0.205|0.222/0.203|108/108|
|left|3|64|0.818/0.824|0.932/0.932|0.900/0.898|0.863/0.740|106/101|
|right|3|64|0.981/0.989|0.158/0.160|0.161/0.160|0.163/0.150|108/108|
|and|1|1|1.055/1.057|0.688/0.690|0.694/0.866|0.731/1.130|108/105|
|or|1|1|1.052/1.053|0.679/0.679|0.683/0.796|0.680/0.732|108/105|
|xor|1|1|1.028/1.030|0.666/0.668|0.660/0.707|0.653/0.745|108/106|
|not|1|1|0.999/1.003|0.589/0.592|0.573/0.590|0.566/0.507|108/108|
|and|2|2|1.055/1.057|0.606/0.605|0.605/0.619|0.607/0.506|108/108|
|or|2|2|1.052/1.052|0.615/0.610|0.613/0.608|0.604/0.637|108/108|
|xor|2|2|1.029/1.029|0.603/0.602|0.604/0.613|0.603/0.640|108/108|
|not|2|2|1.000/1.001|0.506/0.505|0.498/0.504|0.466/0.531|108/108|
|and|4|4|1.005/1.005|0.965/0.962|0.955/0.952|0.951/1.083|102/94|
|or|4|4|1.010/1.010|0.963/0.961|0.962/0.983|0.984/1.147|98/92|
|xor|4|4|1.003/1.007|0.927/0.931|0.956/0.954|1.078/0.861|102/100|
|not|4|4|0.983/0.995|0.677/0.675|0.677/0.662|0.691/0.597|108/108|
|and|8|8|1.004/1.007|0.943/0.950|0.930/0.953|0.937/0.698|107/102|
|or|8|8|1.005/1.010|0.951/0.954|0.937/0.949|0.939/0.653|105/99|
|xor|8|8|1.000/1.003|0.938/0.945|0.918/0.941|0.889/0.936|102/96|
|not|8|8|0.992/0.991|0.610/0.606|0.602/0.621|0.612/0.594|108/108|
|and|16|16|1.005/1.003|0.866/0.866|0.854/0.862|0.849/0.918|108/107|
|or|16|16|1.006/1.005|0.870/0.872|0.861/0.852|0.883/0.787|108/108|
|xor|16|16|1.007/1.004|0.712/0.712|0.720/0.696|0.721/0.590|108/108|
|not|16|16|0.996/0.991|0.617/0.614|0.694/0.673|0.750/0.708|108/108|
|and|32|32|1.005/1.005|0.666/0.661|0.645/0.647|0.667/0.661|108/108|
|or|32|32|1.002/1.005|0.622/0.627|0.606/0.617|0.591/0.769|108/108|
|xor|32|32|1.002/1.008|0.537/0.539|0.543/0.551|0.557/0.445|108/108|
|not|32|32|0.982/0.991|0.364/0.362|0.390/0.392|0.432/0.421|108/108|
|and|64|64|1.007/1.004|0.514/0.516|0.517/0.508|0.531/0.445|108/108|
|or|64|64|0.997/1.002|0.514/0.517|0.514/0.515|0.522/0.456|108/108|
|xor|64|64|1.002/1.011|0.474/0.476|0.477/0.482|0.481/0.473|108/108|
|not|64|64|0.981/0.999|0.263/0.266|0.296/0.286|0.320/0.256|108/108|
|and|128|128|0.998/1.001|0.273/0.273|0.274/0.269|0.273/0.300|108/108|
|or|128|128|1.001/1.004|0.277/0.278|0.276/0.290|0.277/0.300|108/108|
|xor|128|128|0.998/1.007|0.268/0.270|0.268/0.260|0.261/0.289|108/108|
|not|128|128|0.991/1.004|0.122/0.123|0.131/0.123|0.140/0.138|108/108|
|and|16|1|1.001/1.008|0.757/0.765|0.753/0.750|0.767/0.745|108/108|
|or|16|1|0.998/1.001|0.776/0.784|0.767/0.779|0.754/0.782|108/108|
|xor|16|1|0.971/0.976|0.951/0.958|0.938/0.941|0.927/0.966|102/97|
|not|16|1|0.998/0.998|0.582/0.592|0.568/0.569|0.467/0.557|108/108|
|and|64|3|0.970/0.974|0.323/0.328|0.325/0.334|0.328/0.317|108/108|
|or|64|3|0.978/0.979|0.308/0.310|0.306/0.313|0.318/0.312|108/108|
|xor|64|3|0.948/0.953|0.456/0.460|0.474/0.446|0.471/0.478|108/108|
|not|64|3|0.989/0.995|0.258/0.261|0.280/0.303|0.291/0.299|108/108|
|and|128|16|0.994/0.993|0.122/0.123|0.127/0.122|0.135/0.123|108/108|
|or|128|16|1.002/1.002|0.123/0.124|0.123/0.112|0.121/0.106|108/108|
|xor|128|16|0.988/0.992|0.218/0.215|0.198/0.207|0.195/0.210|108/108|
|not|128|16|1.005/1.013|0.110/0.117|0.116/0.116|0.116/0.111|108/108|
|and|3|64|0.962/0.969|0.329/0.332|0.327/0.328|0.331/0.319|108/108|
|or|3|64|0.961/0.966|0.316/0.318|0.317/0.317|0.326/0.372|108/108|
|xor|3|64|0.959/0.958|0.463/0.467|0.483/0.491|0.444/0.451|108/108|
|not|3|64|0.999/0.999|0.725/0.734|0.717/0.736|0.647/1.043|108/106|
|subtract|1|1|1.023/1.034|0.790/0.797|0.782/0.821|0.789/1.260|108/106|
|multiply|1|1|1.027/1.026|0.082/0.082|0.081/0.086|0.082/0.142|108/108|
|subtract|2|2|1.021/1.029|0.716/0.721|0.702/0.725|0.683/0.824|108/107|
|multiply|2|2|1.012/1.020|0.883/0.893|0.888/0.913|0.879/1.358|106/105|
|subtract|4|4|1.015/1.022|0.949/0.955|0.943/0.918|0.910/1.328|100/90|
|multiply|4|4|1.013/1.013|0.947/0.946|0.940/0.947|0.911/1.453|105/97|
|subtract|8|8|1.013/1.020|0.887/0.890|0.878/0.849|0.875/1.116|108/104|
|multiply|8|8|1.010/1.008|0.898/0.907|0.892/0.937|0.875/1.365|108/102|
|subtract|16|16|1.008/1.014|0.797/0.803|0.806/0.833|0.810/1.253|108/104|
|multiply|16|16|1.040/1.040|0.526/0.527|0.520/0.544|0.515/0.727|108/108|
|subtract|32|32|1.006/1.007|0.631/0.636|0.629/0.668|0.727/0.892|108/106|
|multiply|32|32|1.000/1.001|0.847/0.853|0.836/0.895|0.828/1.287|108/103|
|subtract|64|64|1.010/1.006|0.660/0.663|0.662/0.670|0.667/1.033|108/107|
|multiply|64|64|0.999/1.000|0.840/0.846|0.858/0.875|0.843/1.256|108/105|
|subtract|128|128|1.006/1.005|0.478/0.479|0.475/0.494|0.479/0.746|108/108|
|multiply|128|128|0.999/1.000|0.848/0.847|0.854/0.873|0.838/1.015|108/104|
|subtract|16|1|1.040/1.041|0.741/0.741|0.749/0.758|0.746/0.738|108/107|
|multiply|16|1|1.014/1.009|0.729/0.719|0.737/0.715|0.760/0.631|108/108|
|subtract|64|3|1.022/1.025|0.297/0.297|0.310/0.299|0.312/0.430|108/108|
|multiply|64|3|1.006/0.998|0.688/0.683|0.704/0.600|0.703/0.778|108/107|
|subtract|128|16|1.011/1.011|0.158/0.156|0.157/0.154|0.160/0.196|108/108|
|multiply|128|16|1.001/1.001|0.761/0.759|0.770/0.650|0.758/0.792|108/107|
|subtract|3|64|1.017/1.014|0.288/0.285|0.288/0.274|0.293/0.361|108/108|
|multiply|3|64|1.005/1.003|0.591/0.588|0.587/0.550|0.513/0.688|108/108|
|divide|1|1|0.996/0.999|0.115/0.114|0.120/0.123|0.073/0.127|108/108|
|remainder|1|1|1.001/1.003|0.141/0.141|0.144/0.151|0.100/0.204|108/108|
|divide|2|2|1.024/1.019|0.123/0.121|0.129/0.132|0.096/0.148|108/108|
|remainder|2|2|0.988/0.991|0.177/0.176|0.180/0.187|0.202/0.171|108/108|
|divide|4|4|0.987/0.995|0.144/0.146|0.152/0.153|0.126/0.149|108/108|
|remainder|4|4|0.985/0.987|0.212/0.211|0.210/0.218|0.223/0.199|108/108|
|divide|8|8|1.002/1.001|0.148/0.147|0.157/0.163|0.156/0.150|108/108|
|remainder|8|8|0.995/0.992|0.210/0.210|0.217/0.218|0.282/0.209|108/108|
|divide|16|16|0.993/0.990|0.148/0.145|0.159/0.160|0.168/0.160|108/108|
|remainder|16|16|0.999/0.997|0.205/0.203|0.212/0.214|0.239/0.208|108/108|
|divide|32|32|1.006/1.005|0.096/0.096|0.100/0.103|0.103/0.104|108/108|
|remainder|32|32|0.996/1.000|0.123/0.124|0.130/0.130|0.150/0.121|108/108|
|divide|64|64|0.997/1.000|0.168/0.170|0.181/0.186|0.181/0.174|108/108|
|remainder|64|64|0.995/0.991|0.162/0.163|0.172/0.174|0.179/0.165|108/108|
|divide|128|128|1.000/1.002|0.126/0.125|0.145/0.145|0.128/0.131|108/108|
|remainder|128|128|0.998/1.000|0.105/0.104|0.114/0.113|0.097/0.141|108/108|
|divide|16|1|1.005/1.006|0.741/0.737|0.734/0.706|0.676/0.705|108/108|
|remainder|16|1|1.007/1.004|0.487/0.487|0.440/0.451|0.467/0.506|108/108|
|divide|64|3|1.000/1.001|0.879/0.864|0.860/0.863|0.769/0.870|108/107|
|remainder|64|3|0.999/1.000|0.975/0.974|0.922/0.969|0.907/0.919|97/87|
|divide|128|16|0.999/1.002|0.773/0.777|0.756/0.768|0.721/0.746|108/108|
|remainder|128|16|0.999/1.002|0.767/0.771|0.754/0.760|0.642/0.736|108/108|
|divide|3|64|0.963/0.970|0.054/0.054|0.054/0.055|0.086/0.044|108/108|
|remainder|3|64|0.973/0.980|0.538/0.538|0.546/0.550|0.575/0.531|108/108|
|divide|3|2|1.007/1.006|0.194/0.194|0.190/0.197|0.183/0.199|108/108|
|remainder|3|2|0.994/0.996|0.219/0.219|0.218/0.226|0.254/0.211|108/108|
|divide|7|3|0.995/1.000|0.857/0.858|0.869/0.854|0.908/0.815|107/108|
|remainder|7|3|0.991/0.995|0.883/0.888|0.887/0.908|1.048/0.944|106/107|
|divide|13|6|1.004/1.010|0.823/0.825|0.827/0.840|0.920/0.863|106/107|
|remainder|13|6|0.998/1.002|0.829/0.828|0.826/0.825|0.896/0.725|107/108|
|divide|15|14|0.991/1.001|0.231/0.234|0.234/0.243|0.213/0.202|108/108|
|remainder|15|14|0.993/0.994|0.261/0.262|0.269/0.269|0.293/0.183|108/108|
|divide|17|2|0.994/1.000|0.481/0.481|0.477/0.484|0.503/0.413|108/108|
|remainder|17|2|0.997/0.998|0.502/0.501|0.497/0.500|0.546/0.405|108/108|
|divide|23|7|0.995/1.000|0.850/0.851|0.846/0.839|0.964/0.883|106/108|
|remainder|23|7|1.006/1.007|0.860/0.862|0.869/0.863|0.845/1.017|107/107|
|divide|31|16|0.999/0.999|0.765/0.767|0.745/0.766|0.671/0.710|108/108|
|remainder|31|16|0.999/1.001|0.784/0.781|0.776/0.768|0.785/0.648|107/108|
|divide|47|5|1.000/1.002|0.811/0.815|0.807/0.842|0.934/0.637|106/108|
|remainder|47|5|0.999/1.005|0.840/0.840|0.980/0.979|0.985/0.719|95/100|
|divide|63|31|1.002/1.003|0.660/0.668|0.813/0.918|0.931/0.868|107/105|
|remainder|63|31|0.999/0.988|0.669/0.672|0.827/0.920|0.789/0.821|108/104|
|divide|96|17|0.995/1.008|0.781/0.781|0.874/0.900|0.894/0.736|106/105|
|remainder|96|17|0.999/1.003|0.778/0.783|0.767/0.780|0.796/0.634|108/108|
|divide|127|65|0.998/1.000|0.719/0.720|0.717/0.715|0.735/0.524|108/108|
|remainder|127|65|0.985/0.987|0.674/0.671|0.676/0.672|0.703/0.613|108/108|
|divide|128|127|1.003/1.000|0.278/0.275|0.287/0.272|0.329/0.303|108/108|
|remainder|128|127|1.001/1.006|0.204/0.204|0.208/0.207|0.244/0.161|108/108|

### Signed inline logic and paired multiplication

The low 64 bits and the infinite sign extension are evaluated separately.
On 64-bit targets long product rows combine pairs of 32-bit factors.
The storage radix is unchanged. Independent signed-integer differential
checks covered 35,840 results on 2,560 input tuples.

The same 4 KiB reuse budget and QuickJS-NG reference as above were used
under shared load. Each direction discarded six warmups and retained
108 paired samples per case (seeds starting at 3154027 and 5271102).
Both directions led on 144/144 median and P95 times, 139/144 and
138/144 P99 times and 135/144 cases won at least 98 samples in both.
The 16 by 1 product regressed 5.1% and 4.9% against the preceding build.
Process cycle ratios to the reference for shift, logic, arithmetic and
division were 0.421/0.420, 0.426/0.424, 0.232/0.231 and 0.495/0.495.
Peak RSS ratios were 0.843, 0.857, 0.851 and 0.855 respectively in
both directions. Process metrics include startup. These are component
measurements only. The following rows include all cases.

|Operation|N|M|Median / previous|Median / NG|P95 / NG|P99 / NG|Wins / 108|
|---|---:|---:|---:|---:|---:|---:|---:|
|left|1|1|1.001/1.001|0.758/0.758|0.753/0.746|1.005/0.750|106/108|
|right|1|1|1.000/1.000|0.649/0.651|0.650/0.654|0.786/0.653|108/108|
|left|2|2|1.000/0.999|0.597/0.596|0.585/0.591|0.603/0.602|108/108|
|right|2|2|1.001/1.001|0.582/0.584|0.579/0.580|0.618/0.560|108/108|
|left|4|4|0.992/0.999|0.833/0.839|0.841/0.861|0.876/0.851|108/108|
|right|4|4|0.992/0.990|0.889/0.891|0.887/0.887|0.893/0.871|108/108|
|left|8|8|1.000/0.998|0.803/0.811|0.803/0.800|0.861/0.813|108/108|
|right|8|8|1.004/1.004|0.898/0.898|0.906/0.894|0.885/0.890|107/108|
|left|16|16|0.997/0.996|0.712/0.711|0.703/0.706|0.773/0.733|107/108|
|right|16|16|1.022/1.024|0.786/0.785|0.799/0.798|0.830/0.793|108/108|
|left|32|32|1.005/0.999|0.616/0.611|0.555/0.584|0.551/0.610|108/108|
|right|32|32|0.994/0.996|0.711/0.709|0.719/0.715|0.736/0.847|108/108|
|left|64|64|0.996/0.996|0.379/0.379|0.381/0.388|0.383/0.374|108/108|
|right|64|64|1.005/0.999|0.409/0.408|0.419/0.421|0.420/0.390|108/108|
|left|128|128|1.027/1.029|0.158/0.159|0.166/0.164|0.169/0.164|108/108|
|right|128|128|1.018/1.019|0.161/0.163|0.166/0.164|0.170/0.168|108/108|
|left|16|1|0.998/1.000|0.781/0.780|0.770/0.777|0.889/1.080|105/105|
|right|16|1|1.015/1.015|0.779/0.779|0.791/0.777|0.791/0.794|108/108|
|left|64|3|0.994/0.997|0.370/0.373|0.370/0.377|0.389/0.384|108/108|
|right|64|3|1.008/1.012|0.385/0.385|0.389/0.395|0.389/0.412|108/108|
|left|128|16|0.984/0.985|0.139/0.140|0.140/0.142|0.141/0.147|108/108|
|right|128|16|1.014/1.013|0.209/0.208|0.211/0.209|0.201/0.217|108/108|
|left|3|64|1.023/1.021|0.951/0.954|0.935/0.935|0.964/0.932|97/98|
|right|3|64|1.010/1.005|0.160/0.160|0.163/0.161|0.170/0.162|108/108|
|and|1|1|0.926/0.929|0.640/0.640|0.628/0.628|0.656/0.625|108/108|
|or|1|1|0.924/0.924|0.631/0.628|0.621/0.624|0.579/0.602|108/108|
|xor|1|1|0.946/0.946|0.629/0.629|0.612/0.618|0.461/0.610|108/108|
|not|1|1|0.998/1.000|0.585/0.587|0.569/0.575|0.514/0.560|108/108|
|and|2|2|0.927/0.927|0.561/0.564|0.555/0.558|0.565/0.554|108/108|
|or|2|2|0.923/0.925|0.569/0.569|0.565/0.565|0.564/0.543|108/108|
|xor|2|2|0.946/0.947|0.571/0.571|0.563/0.566|0.567/0.656|108/108|
|not|2|2|0.993/0.998|0.503/0.504|0.490/0.479|0.470/0.474|108/108|
|and|4|4|1.004/1.007|0.961/0.960|0.956/0.953|0.954/0.932|97/98|
|or|4|4|1.004/1.005|0.966/0.963|0.954/0.946|0.986/0.940|97/98|
|xor|4|4|1.002/1.007|0.934/0.935|0.939/0.915|1.006/1.007|102/102|
|not|4|4|1.005/1.001|0.682/0.677|0.682/0.676|0.672/0.662|108/108|
|and|8|8|1.001/1.006|0.951/0.948|0.928/0.923|0.922/0.908|104/103|
|or|8|8|1.002/1.008|0.953/0.953|0.930/0.928|0.888/0.917|97/101|
|xor|8|8|1.003/1.008|0.948/0.941|0.935/0.907|0.883/0.901|97/100|
|not|8|8|0.999/1.001|0.608/0.608|0.605/0.605|0.579/0.606|108/108|
|and|16|16|1.001/1.010|0.871/0.872|0.856/0.866|0.858/0.858|108/108|
|or|16|16|1.002/1.008|0.878/0.876|0.873/0.865|0.870/0.861|108/108|
|xor|16|16|1.004/1.003|0.721/0.714|0.714/0.702|0.708/0.706|108/108|
|not|16|16|1.001/0.993|0.616/0.613|0.686/0.676|0.792/0.727|108/108|
|and|32|32|1.002/1.008|0.673/0.669|0.651/0.638|0.641/0.627|108/108|
|or|32|32|1.004/1.006|0.626/0.625|0.607/0.598|0.585/0.592|108/108|
|xor|32|32|0.995/1.006|0.540/0.538|0.534/0.538|0.507/0.553|108/108|
|not|32|32|0.995/0.996|0.362/0.360|0.393/0.390|0.405/0.417|108/108|
|and|64|64|1.002/1.006|0.517/0.513|0.510/0.510|0.507/0.521|108/108|
|or|64|64|1.005/1.004|0.521/0.517|0.519/0.513|0.528/0.507|108/108|
|xor|64|64|0.994/0.995|0.472/0.471|0.473/0.476|0.478/0.483|108/108|
|not|64|64|0.999/0.996|0.266/0.265|0.305/0.320|0.331/0.351|108/108|
|and|128|128|1.006/1.006|0.276/0.275|0.277/0.278|0.278/0.277|108/108|
|or|128|128|1.005/1.003|0.278/0.277|0.282/0.278|0.281/0.277|108/108|
|xor|128|128|1.004/0.997|0.270/0.269|0.275/0.271|0.277/0.317|108/108|
|not|128|128|1.004/0.997|0.123/0.123|0.138/0.134|0.153/0.141|108/108|
|and|16|1|1.021/1.023|0.786/0.779|0.782/0.776|0.743/0.781|108/107|
|or|16|1|1.000/1.003|0.785/0.782|0.774/0.770|0.780/0.758|108/108|
|xor|16|1|1.007/1.004|0.967/0.964|0.966/0.951|1.034/1.017|91/91|
|not|16|1|1.002/1.000|0.594/0.593|0.586/0.589|0.609/0.592|108/108|
|and|64|3|1.000/1.004|0.327/0.328|0.330/0.338|0.343/0.335|108/108|
|or|64|3|1.011/1.011|0.315/0.313|0.314/0.316|0.339/0.321|108/108|
|xor|64|3|1.001/1.002|0.465/0.459|0.465/0.484|0.478/0.499|108/108|
|not|64|3|1.003/1.014|0.259/0.262|0.269/0.284|0.307/0.302|108/108|
|and|128|16|1.002/1.009|0.124/0.124|0.126/0.126|0.128/0.129|108/108|
|or|128|16|1.001/1.007|0.124/0.124|0.125/0.117|0.119/0.120|108/108|
|xor|128|16|1.002/1.005|0.218/0.211|0.203/0.197|0.209/0.196|108/108|
|not|128|16|0.989/0.990|0.111/0.114|0.110/0.112|0.110/0.113|108/108|
|and|3|64|1.006/1.003|0.334/0.333|0.336/0.334|0.341/0.341|108/108|
|or|3|64|1.003/1.009|0.320/0.318|0.323/0.317|0.330/0.311|108/108|
|xor|3|64|1.003/1.007|0.467/0.469|0.478/0.476|0.451/0.414|108/108|
|not|3|64|1.000/1.000|0.735/0.727|0.734/0.715|0.739/0.695|108/108|
|subtract|1|1|0.984/0.985|0.776/0.780|0.785/0.772|0.785/0.740|107/108|
|multiply|1|1|0.991/0.992|0.081/0.082|0.082/0.081|0.081/0.078|108/108|
|subtract|2|2|0.987/0.979|0.711/0.706|0.670/0.682|0.613/0.602|107/108|
|multiply|2|2|0.999/0.998|0.885/0.889|0.892/0.886|0.889/0.884|107/108|
|subtract|4|4|0.996/0.998|0.951/0.949|0.919/0.967|0.884/0.946|97/97|
|multiply|4|4|1.011/1.009|0.960/0.953|0.928/0.918|0.886/0.918|99/101|
|subtract|8|8|0.988/0.985|0.872/0.877|0.830/0.878|0.892/0.820|107/108|
|multiply|8|8|1.006/0.997|0.904/0.898|0.913/0.894|1.060/0.893|107/108|
|subtract|16|16|0.981/0.989|0.791/0.795|0.771/0.794|1.049/0.796|107/108|
|multiply|16|16|0.801/0.805|0.423/0.427|0.425/0.429|0.540/0.437|108/108|
|subtract|32|32|0.993/0.995|0.629/0.630|0.630/0.634|0.694/0.647|108/108|
|multiply|32|32|0.706/0.710|0.603/0.611|0.618/0.626|0.646/0.678|108/108|
|subtract|64|64|1.000/1.001|0.666/0.664|0.671/0.661|0.636/0.656|107/108|
|multiply|64|64|0.641/0.635|0.544/0.539|0.547/0.537|0.549/0.536|108/108|
|subtract|128|128|1.000/1.001|0.482/0.482|0.483/0.479|0.466/0.475|108/108|
|multiply|128|128|0.672/0.674|0.570/0.572|0.576/0.573|0.661/0.567|108/108|
|subtract|16|1|0.973/0.972|0.723/0.719|0.727/0.730|0.702/0.712|107/108|
|multiply|16|1|1.051/1.049|0.764/0.758|0.731/0.738|0.944/0.738|107/108|
|subtract|64|3|0.989/0.991|0.293/0.292|0.295/0.297|0.321/0.310|108/108|
|multiply|64|3|0.764/0.765|0.525/0.525|0.522/0.522|0.437/0.500|108/108|
|subtract|128|16|0.995/0.994|0.157/0.157|0.157/0.156|0.163/0.157|108/108|
|multiply|128|16|0.692/0.694|0.530/0.526|0.524/0.510|0.446/0.478|108/108|
|subtract|3|64|0.995/0.987|0.286/0.281|0.281/0.269|0.285/0.267|108/108|
|multiply|3|64|0.761/0.763|0.452/0.447|0.416/0.397|0.436/0.384|108/108|
|divide|1|1|0.987/0.993|0.113/0.114|0.118/0.119|0.123/0.116|108/108|
|remainder|1|1|0.990/0.992|0.140/0.140|0.147/0.150|0.151/0.192|108/108|
|divide|2|2|0.984/0.986|0.119/0.121|0.127/0.132|0.132/0.137|108/108|
|remainder|2|2|0.995/0.991|0.175/0.175|0.178/0.181|0.184/0.185|108/108|
|divide|4|4|1.004/1.001|0.145/0.145|0.152/0.158|0.162/0.158|108/108|
|remainder|4|4|0.997/0.997|0.210/0.212|0.213/0.214|0.222/0.205|108/108|
|divide|8|8|0.998/1.000|0.146/0.146|0.157/0.157|0.152/0.153|108/108|
|remainder|8|8|0.991/0.990|0.209/0.210|0.210/0.215|0.215/0.220|108/108|
|divide|16|16|1.001/1.003|0.147/0.147|0.161/0.162|0.132/0.160|108/108|
|remainder|16|16|0.988/0.991|0.202/0.202|0.208/0.209|0.209/0.264|108/108|
|divide|32|32|1.000/1.000|0.095/0.096|0.101/0.105|0.106/0.124|108/108|
|remainder|32|32|0.989/0.990|0.122/0.122|0.128/0.135|0.135/0.162|108/108|
|divide|64|64|1.000/1.005|0.172/0.170|0.183/0.197|0.193/0.155|108/108|
|remainder|64|64|0.985/0.985|0.162/0.161|0.164/0.166|0.171/0.140|108/108|
|divide|128|128|1.001/1.000|0.124/0.125|0.136/0.144|0.138/0.154|108/108|
|remainder|128|128|0.992/0.992|0.102/0.103|0.108/0.110|0.109/0.113|108/108|
|divide|16|1|1.002/1.001|0.742/0.747|0.690/0.744|0.672/0.687|108/108|
|remainder|16|1|1.001/1.003|0.489/0.466|0.449/0.445|0.454/0.372|108/108|
|divide|64|3|0.999/1.000|0.877/0.917|0.875/0.880|0.885/0.887|107/107|
|remainder|64|3|1.000/0.999|0.979/0.977|0.975/0.991|0.978/1.051|90/88|
|divide|128|16|0.999/1.000|0.770/0.775|0.782/0.766|0.770/0.778|108/108|
|remainder|128|16|1.000/1.002|0.768/0.770|0.756/0.760|0.759/0.775|108/107|
|divide|3|64|1.014/1.013|0.055/0.055|0.055/0.056|0.055/0.074|108/108|
|remainder|3|64|1.016/1.005|0.544/0.545|0.544/0.553|0.567/0.590|108/108|
|divide|3|2|0.983/0.989|0.191/0.193|0.192/0.187|0.194/0.201|108/108|
|remainder|3|2|0.999/1.000|0.220/0.219|0.220/0.220|0.224/0.238|108/108|
|divide|7|3|0.992/0.988|0.852/0.846|0.847/0.823|0.861/0.840|107/107|
|remainder|7|3|1.000/1.000|0.887/0.887|0.879/0.879|0.908/0.690|108/108|
|divide|13|6|0.993/0.988|0.820/0.813|0.824/0.799|0.832/0.640|108/108|
|remainder|13|6|1.000/0.995|0.832/0.829|0.828/0.803|0.849/0.913|108/108|
|divide|15|14|1.006/1.011|0.236/0.235|0.243/0.241|0.245/0.267|108/108|
|remainder|15|14|1.005/1.006|0.263/0.261|0.277/0.264|0.289/0.337|108/108|
|divide|17|2|0.997/0.997|0.483/0.482|0.487/0.483|0.491/0.562|108/108|
|remainder|17|2|0.998/0.996|0.502/0.498|0.506/0.491|0.505/0.545|108/108|
|divide|23|7|1.001/0.998|0.851/0.848|0.826/0.855|0.824/1.055|108/106|
|remainder|23|7|0.991/0.993|0.858/0.861|0.854/0.871|0.858/1.189|107/106|
|divide|31|16|1.000/0.999|0.777/0.773|0.774/0.755|0.750/0.818|107/107|
|remainder|31|16|1.001/0.999|0.787/0.786|0.792/0.778|0.763/0.816|108/108|
|divide|47|5|0.996/1.000|0.818/0.816|0.834/0.933|0.949/0.950|107/108|
|remainder|47|5|0.997/0.999|0.841/0.851|0.979/0.970|0.986/0.950|94/89|
|divide|63|31|1.000/1.000|0.668/0.664|0.883/0.892|0.899/0.948|106/105|
|remainder|63|31|0.994/1.000|0.682/0.673|0.898/0.896|0.906/0.888|106/105|
|divide|96|17|0.993/0.999|0.773/0.772|0.792/0.845|0.846/0.824|107/108|
|remainder|96|17|0.995/1.002|0.779/0.782|0.793/0.788|0.782/0.824|108/108|
|divide|127|65|0.998/1.000|0.722/0.721|0.726/0.722|0.711/0.800|108/108|
|remainder|127|65|1.018/1.021|0.688/0.688|0.688/0.691|0.681/0.773|108/108|
|divide|128|127|1.003/1.001|0.275/0.278|0.282/0.287|0.263/0.312|108/108|
|remainder|128|127|1.000/1.001|0.203/0.204|0.204/0.212|0.215/0.212|108/108|

### Single-row product follow-up

When the shorter factor has one word, the initialized first row already
contains the product apart from the final carry. Bypass the choice of
subsequent row loops in this case. Applying paired arithmetic to the
initial row instead slowed some uneven products by 16–20% in screening.

Two shared-load runs of all 24 arithmetic cases compared against the
preceding build and then the build before paired multiplication, with
reversed launch order and independent seeds (214310 and 718444).
All 24 median times led QuickJS-NG in both runs. The table isolates
16-by-1 timing ratios. Cycles and peak RSS cover the arithmetic process.
The preceding 144-case table predates this change.

|Samples|Reference|Median|P95|P99|Cycles|Peak RSS|
|---:|---|---:|---:|---:|---:|---:|
|48|previous|0.943|0.921|0.953|1.000|0.996|
|48|NG|0.711|0.676|0.718|0.230|0.848|
|108|pre-regression|0.981|0.972|0.976|0.941|0.997|
|108|NG|0.706|0.683|0.652|0.231|0.848|

### Inline length and tag spacing follow-up

The same pooled-exact matrix used seeds 631297 through 631314 per
cell, with six warmups and twelve retained samples cycling the six
process orders under shared load. All output digests and Rust storage
counts agreed. Selected read columns show paired median ratios to
the current single-tag owner. Win counts cover all 15 cells against
QuickJS-NG for isolated reads and the sum of all four phases.
These short screens do not qualify a change for adoption.

|Candidate|Latin 8|Latin 17|UTF 17|UTF 64|Mixed 17|Read wins|Lifecycle wins|
|---|---:|---:|---:|---:|---:|---:|---:|
|Index then filter|1.003|1.003|1.217|1.218|1.179|6|15|
|Separated spill tags|0.931|0.906|1.109|1.117|1.095|6|15|
|Default enum layout|1.001|1.005|1.002|1.005|1.003|7|15|
|Separated tags and checked slices|0.900|0.885|1.200|1.205|1.089|6|15|
|Bound both inline lengths|0.929|0.931|1.174|1.143|1.094|6|15|
|Bound inline byte length|0.901|0.914|1.084|1.082|1.076|7|15|

Spacing spill tags at 16 and 17 helped short Latin-1 at the expense of
UTF-16. Bounding the inline byte length alone produced a similar tradeoff.
No candidate removed the short-read deficit across both encodings.
The original checked representation remains in use.

### Repeated scans of pooled text

Run release diagnostic-general text_scans SEED. The first six processes
are warmups, followed by 108 processes (starting seed 915987 including
warmups). Alternate order by seed parity. Each arm scans 128 existing
owners 4096 times per case. Lengths cycle through N, N-1 and N-2,
including missing positions. Shared load. Both arms use checked reads.
The batch arm builds and drops an index every K scans inside timing.
Uniform batches retain 2048 additional descriptor bytes, mixed batches
3072 on this 64-bit target. No payloads are copied. Hashes agreed.
Median is the median paired time ratio to direct owner reads. P95/P99
divide separate sorted elapsed times at indices 102 and 106. These
measure whole loops, not individual access latency. This comparison
does not establish a win against QuickJS-NG: its text_batches driver
uses string_get at known valid positions without an index check and
does not perform the same sequence of repeated scans.

|Encoding|N|K|Median|P95|P99|Wins / 108|
|---|---:|---:|---:|---:|---:|---:|
|Latin-1|8|1|2.381|2.356|1.956|0|
|Latin-1|8|4|1.014|1.001|0.757|41|
|Latin-1|8|16|0.736|0.734|0.635|108|
|Latin-1|8|64|0.667|0.669|0.664|108|
|Latin-1|8|256|0.649|0.650|0.642|108|
|Latin-1|17|1|2.077|1.666|1.660|0|
|Latin-1|17|4|0.994|0.963|0.767|72|
|Latin-1|17|16|0.724|0.705|0.628|108|
|Latin-1|17|64|0.659|0.646|0.647|108|
|Latin-1|17|256|0.641|0.635|0.516|108|
|Latin-1|64|1|2.343|2.348|2.365|0|
|Latin-1|64|4|1.122|1.123|1.078|1|
|Latin-1|64|16|0.813|0.814|0.800|108|
|Latin-1|64|64|0.736|0.736|0.747|108|
|Latin-1|64|256|0.715|0.718|0.721|108|
|Latin-1|1024|1|2.348|2.351|2.360|0|
|Latin-1|1024|4|1.138|1.139|1.148|0|
|Latin-1|1024|16|0.824|0.824|0.824|108|
|Latin-1|1024|64|0.735|0.737|0.740|108|
|Latin-1|1024|256|0.714|0.714|0.715|108|
|Latin-1|8192|1|2.324|2.305|2.300|0|
|Latin-1|8192|4|1.119|1.106|1.120|0|
|Latin-1|8192|16|0.696|0.700|0.706|108|
|Latin-1|8192|64|0.624|0.618|0.514|107|
|Latin-1|8192|256|0.578|0.650|0.696|103|
|UTF-16|8|1|2.744|2.029|2.031|0|
|UTF-16|8|4|1.132|1.190|1.206|0|
|UTF-16|8|16|0.815|0.820|0.832|108|
|UTF-16|8|64|0.736|0.739|0.744|108|
|UTF-16|8|256|0.717|0.718|0.715|108|
|UTF-16|17|1|2.093|2.087|2.088|0|
|UTF-16|17|4|1.004|0.955|0.918|43|
|UTF-16|17|16|0.731|0.677|0.676|108|
|UTF-16|17|64|0.657|0.625|0.618|108|
|UTF-16|17|256|0.646|0.611|0.599|108|
|UTF-16|64|1|2.109|2.099|1.924|0|
|UTF-16|64|4|1.006|0.974|0.975|42|
|UTF-16|64|16|0.727|0.678|0.678|108|
|UTF-16|64|64|0.656|0.621|0.613|108|
|UTF-16|64|256|0.637|0.609|0.601|108|
|UTF-16|1024|1|2.122|2.127|2.130|0|
|UTF-16|1024|4|1.032|0.987|0.981|26|
|UTF-16|1024|16|0.740|0.700|0.702|108|
|UTF-16|1024|64|0.657|0.607|0.609|108|
|UTF-16|1024|256|0.638|0.593|0.587|108|
|UTF-16|8192|1|2.120|2.120|2.102|0|
|UTF-16|8192|4|1.012|0.968|0.938|37|
|UTF-16|8192|16|0.689|0.685|0.594|108|
|UTF-16|8192|64|0.622|0.620|0.621|108|
|UTF-16|8192|256|0.666|0.660|0.681|108|
|Mixed|8|1|2.614|2.294|2.215|0|
|Mixed|8|4|1.166|1.086|1.122|3|
|Mixed|8|16|0.810|0.826|0.756|108|
|Mixed|8|64|0.730|0.712|0.683|108|
|Mixed|8|256|0.711|0.710|0.659|108|
|Mixed|17|1|2.130|1.778|1.732|0|
|Mixed|17|4|1.100|0.990|0.969|21|
|Mixed|17|16|0.833|0.810|0.823|108|
|Mixed|17|64|0.751|0.757|0.753|108|
|Mixed|17|256|0.735|0.733|0.680|108|
|Mixed|64|1|2.113|2.108|1.999|0|
|Mixed|64|4|1.101|1.100|1.086|3|
|Mixed|64|16|0.835|0.843|0.840|108|
|Mixed|64|64|0.713|0.729|0.734|108|
|Mixed|64|256|0.677|0.682|0.694|108|
|Mixed|1024|1|2.137|2.139|2.147|0|
|Mixed|1024|4|1.123|1.122|1.124|0|
|Mixed|1024|16|0.861|0.858|0.850|108|
|Mixed|1024|64|0.787|0.788|0.819|108|
|Mixed|1024|256|0.761|0.768|0.775|108|
|Mixed|8192|1|2.149|2.161|2.173|0|
|Mixed|8192|4|1.163|1.162|1.159|0|
|Mixed|8192|16|0.895|0.896|0.939|107|
|Mixed|8192|64|0.827|0.830|0.855|105|
|Mixed|8192|256|0.859|0.821|0.852|100|

Keep direct reads for one-off access. For workloads known to revisit
the same immutable owners many times, ReadBatch is opt-in. No automatic
threshold is inferred between four and sixteen scans.

### Checked repeated scans against QuickJS-NG

Run release diagnostic-general text_scans SEED direct and text_scans
SEED batch separately. Omitting the arm still checks both in-process.
The standalone [external driver](../benchmarks/reference/text_scans.c) takes
the same seed. Compile it on Windows x64 against QuickJS-NG 0.18.0
with MSVC /O2 /MD /std:c11 /experimental:c11atomics /DNDEBUG
/DWIN32_LEAN_AND_MEAN and its source include path. Link dtoa,
libregexp and libunicode objects built with those flags, plus ws2_32,
bcrypt, advapi32 and user32. The driver includes quickjs.c directly.
It is not linked to any Rust component.

Same workload as the preceding scan matrix, with bounds checks on both
sides and 65536 for a missing code unit. The C driver checks the retained
width and length before timing. Seeds 761229 through 761342, cycling
all six process orders, discard the first six triplets. Shared load.
All 8,550 triplets of case digests agreed, including warmups.
Reference reads use the existing string objects on each pass. Batch
times include descriptor construction and destruction. Neither timed
loop includes initial owner construction. This comparison does not
replace the separate valid-index text_batches workload.

Median whole-process CPU cycle ratios versus NG were 0.987 direct
and 1.018 batch, peak RSS 0.788 and 0.783, peak committed memory
0.895 and 0.836. These include startup, runtime setup, fixture creation
and all frequencies. They do not isolate string storage. For 16, 64
and 256 passes, all 45 batch cases won at least 98 of 108 pairs.
At one and four passes only zero and three batch medians led.
Times below use the preceding quantile convention, divided by NG.
D denotes direct, B denotes batch. Wins count paired elapsed times.

|Encoding|N|K|D median|D P95|D P99|D wins|B median|B P95|B P99|B wins|
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
|Latin-1|8|1|1.083|1.117|1.236|13|2.475|2.524|2.529|0|
|Latin-1|8|4|1.062|1.073|1.097|6|1.052|1.079|1.092|20|
|Latin-1|8|16|1.057|1.069|1.142|11|0.756|0.762|0.763|108|
|Latin-1|8|64|1.049|1.078|1.099|15|0.678|0.684|0.675|108|
|Latin-1|8|256|1.060|1.074|1.087|15|0.659|0.659|0.649|108|
|Latin-1|17|1|1.099|1.100|1.112|6|2.157|2.365|2.417|0|
|Latin-1|17|4|1.072|1.106|1.115|10|1.015|1.068|1.065|40|
|Latin-1|17|16|1.047|1.102|1.088|14|0.741|0.748|0.785|108|
|Latin-1|17|64|1.043|1.093|1.075|15|0.666|0.669|0.659|108|
|Latin-1|17|256|1.042|1.075|1.101|18|0.646|0.643|0.631|108|
|Latin-1|64|1|0.923|0.946|1.153|101|2.100|2.141|2.116|0|
|Latin-1|64|4|0.921|0.936|0.987|103|1.003|1.017|1.081|52|
|Latin-1|64|16|0.924|0.925|0.920|107|0.733|0.736|0.749|108|
|Latin-1|64|64|0.921|0.942|0.923|107|0.657|0.662|0.655|108|
|Latin-1|64|256|0.921|0.938|0.971|107|0.638|0.642|0.654|108|
|Latin-1|1024|1|0.909|0.909|0.926|107|2.079|2.114|2.173|0|
|Latin-1|1024|4|0.924|0.939|0.965|106|1.026|1.041|0.990|17|
|Latin-1|1024|16|0.939|0.959|0.952|103|0.752|0.762|0.736|108|
|Latin-1|1024|64|0.935|0.937|0.971|104|0.668|0.668|0.681|108|
|Latin-1|1024|256|0.933|0.943|0.966|106|0.648|0.658|0.663|108|
|Latin-1|8192|1|0.801|0.787|0.764|108|1.837|1.841|1.755|0|
|Latin-1|8192|4|0.837|0.832|0.893|107|0.876|0.877|0.875|108|
|Latin-1|8192|16|0.936|0.938|0.988|104|0.654|0.657|0.643|108|
|Latin-1|8192|64|0.938|0.933|0.959|105|0.581|0.580|0.572|108|
|Latin-1|8192|256|0.948|0.914|1.054|95|0.576|0.558|0.559|108|
|UTF-16|8|1|0.930|0.933|0.932|83|2.192|2.293|2.264|0|
|UTF-16|8|4|0.947|0.942|0.933|101|1.050|1.022|1.005|17|
|UTF-16|8|16|0.946|0.964|0.970|101|0.757|0.761|0.746|108|
|UTF-16|8|64|0.947|0.958|0.983|103|0.685|0.692|0.695|108|
|UTF-16|8|256|0.940|0.950|0.942|105|0.668|0.671|0.659|108|
|UTF-16|17|1|1.133|1.160|1.142|1|2.141|2.180|2.125|0|
|UTF-16|17|4|1.126|1.151|1.130|0|1.027|1.030|1.015|19|
|UTF-16|17|16|1.121|1.124|1.346|1|0.750|0.748|0.739|108|
|UTF-16|17|64|1.121|1.132|1.257|0|0.674|0.683|0.677|108|
|UTF-16|17|256|1.118|1.128|1.125|0|0.655|0.666|0.684|108|
|UTF-16|64|1|1.134|1.181|1.182|3|2.127|2.159|2.135|0|
|UTF-16|64|4|1.130|1.130|1.135|0|1.017|1.024|1.012|16|
|UTF-16|64|16|1.123|1.119|1.096|0|0.735|0.734|0.717|108|
|UTF-16|64|64|1.125|1.123|1.130|1|0.664|0.655|0.650|108|
|UTF-16|64|256|1.125|1.131|1.160|0|0.647|0.642|0.645|108|
|UTF-16|1024|1|1.007|1.004|1.014|46|1.934|1.951|1.963|0|
|UTF-16|1024|4|1.048|1.034|1.044|7|0.979|0.972|0.962|85|
|UTF-16|1024|16|1.058|1.070|1.348|9|0.706|0.714|0.728|108|
|UTF-16|1024|64|1.056|1.044|0.872|13|0.630|0.626|0.525|108|
|UTF-16|1024|256|1.058|1.000|0.807|14|0.609|0.580|0.819|104|
|UTF-16|8192|1|0.958|0.962|0.950|91|1.861|1.674|1.649|0|
|UTF-16|8192|4|0.948|0.988|0.958|88|0.880|0.919|0.909|85|
|UTF-16|8192|16|0.968|0.945|0.924|86|0.655|0.740|0.735|99|
|UTF-16|8192|64|0.997|1.107|1.031|57|0.592|0.625|0.692|108|
|UTF-16|8192|256|1.000|1.088|1.082|54|0.644|0.663|0.701|106|
|Mixed|8|1|0.926|1.108|1.079|81|2.337|2.002|1.936|0|
|Mixed|8|4|1.049|1.086|1.081|28|1.034|1.024|1.046|36|
|Mixed|8|16|1.044|1.041|1.045|4|0.746|0.760|0.759|108|
|Mixed|8|64|1.045|1.053|1.042|6|0.672|0.685|0.689|108|
|Mixed|8|256|1.044|1.051|1.047|6|0.653|0.660|0.664|108|
|Mixed|17|1|1.026|1.213|1.131|15|2.163|2.053|2.030|0|
|Mixed|17|4|1.113|1.200|1.166|15|1.100|1.037|1.018|13|
|Mixed|17|16|1.123|1.148|1.171|4|0.814|0.818|0.815|108|
|Mixed|17|64|1.121|1.156|1.206|4|0.751|0.762|0.751|108|
|Mixed|17|256|1.141|1.154|1.189|1|0.739|0.745|0.741|108|
|Mixed|64|1|1.016|1.017|1.128|24|2.151|2.145|2.035|0|
|Mixed|64|4|1.009|1.033|1.039|29|1.103|1.094|1.085|3|
|Mixed|64|16|1.009|1.001|1.001|36|0.824|0.828|0.822|108|
|Mixed|64|64|1.011|1.013|1.044|29|0.715|0.722|0.737|108|
|Mixed|64|256|1.013|1.022|1.071|27|0.679|0.675|0.688|108|
|Mixed|1024|1|1.007|1.009|1.019|48|2.138|2.154|2.167|0|
|Mixed|1024|4|1.019|0.999|1.035|27|1.141|1.138|1.146|0|
|Mixed|1024|16|1.024|1.017|1.042|20|0.873|0.883|0.892|108|
|Mixed|1024|64|1.022|1.018|1.071|21|0.801|0.795|0.775|108|
|Mixed|1024|256|1.023|1.047|1.208|19|0.773|0.791|0.778|108|
|Mixed|8192|1|0.875|0.882|0.882|107|1.889|1.893|2.108|0|
|Mixed|8192|4|0.870|0.861|0.878|107|1.009|1.022|1.030|41|
|Mixed|8192|16|0.928|0.923|0.923|105|0.831|0.832|0.848|107|
|Mixed|8192|64|0.935|0.938|0.953|103|0.775|0.770|0.756|108|
|Mixed|8192|256|0.952|0.942|0.846|80|0.765|0.743|0.663|108|

### Allocation-free owner scans

The scan arm of text_scans uses pooled::fold_at. It visits two checked
owners per loop, then a possible odd tail. It does not allocate an index
or select a path by encoding. The default invocation now cross-checks
direct, indexed batch and scan digests. No changes to individual get calls.

Repeat the checked scan protocol with direct, scan and NG. Forward
uses seed 817461 and the same executable for both Rust arms. Reverse
uses seed 391426, reversed permutation order and the saved direct
executable from the preceding comparison. Six warmups then 108 measured
triplets per direction. Shared load. Whole-process scan cycles / NG
were 0.926 and 0.928 and peak RSS / NG was 0.787 in both runs.
At K=1 all 15 scan medians led NG twice, but only nine cases won
at least 98 pairs per run and only six P99 ratios led per run.
Direct itself led 13 cases in the new build and seven in the saved
build. Recompilation affects the baseline, so comparisons with the
saved binary alone cannot establish the effect of loop grouping.
Values are forward/reverse. D denotes the respective direct control.
Wins count paired scan times below NG.

|Encoding|N|K|Median / D|Median / NG|P95 / NG|P99 / NG|Wins|
|---|---:|---:|---:|---:|---:|---:|---:|
|Latin-1|8|1|1.024/0.850|0.930/0.934|1.195/1.212|1.226/1.225|81/82|
|Latin-1|8|4|1.117/0.959|1.040/1.026|1.056/1.062|1.055/1.070|43/47|
|Latin-1|8|16|1.099/0.966|1.023/1.026|1.023/1.008|1.017/1.007|17/18|
|Latin-1|8|64|1.100/0.964|1.021/1.022|1.023/1.003|1.026/0.973|23/23|
|Latin-1|8|256|1.097/0.953|1.020/1.020|1.017/1.003|1.031/0.976|26/29|
|Latin-1|17|1|1.018/0.849|0.927/0.926|1.176/1.146|1.175/1.183|96/96|
|Latin-1|17|4|1.017/0.876|0.919/0.924|1.127/1.116|1.139/1.137|84/85|
|Latin-1|17|16|1.039/0.917|0.939/0.953|0.997/1.018|1.002/1.018|81/70|
|Latin-1|17|64|1.050/0.900|0.966/0.966|0.968/0.961|0.958/0.958|96/90|
|Latin-1|17|256|1.051/0.907|0.962/0.968|0.951/0.957|0.938/0.959|105/96|
|Latin-1|64|1|1.014/0.994|0.918/0.922|0.932/0.923|1.075/1.075|104/105|
|Latin-1|64|4|0.942/0.995|0.910/0.919|0.948/0.946|0.958/0.983|98/95|
|Latin-1|64|16|0.930/1.005|0.922/0.929|0.918/0.924|0.928/0.929|108/108|
|Latin-1|64|64|0.927/1.001|0.921/0.925|0.925/0.914|0.944/0.890|108/108|
|Latin-1|64|256|0.916/0.999|0.918/0.918|0.919/0.911|0.899/0.919|108/107|
|Latin-1|1024|1|1.010/0.995|0.903/0.900|0.900/0.896|0.902/0.898|107/108|
|Latin-1|1024|4|0.938/0.991|0.918/0.917|0.918/0.909|0.868/0.915|108/108|
|Latin-1|1024|16|0.927/0.987|0.927/0.927|0.926/0.921|0.897/0.926|107/107|
|Latin-1|1024|64|0.921/0.986|0.924/0.925|0.923/0.913|0.908/0.921|107/107|
|Latin-1|1024|256|0.923/0.986|0.923/0.924|0.935/0.923|0.962/0.921|106/108|
|Latin-1|8192|1|1.010/0.991|0.784/0.782|0.785/0.774|0.783/0.772|107/108|
|Latin-1|8192|4|0.991/0.996|0.831/0.830|0.838/0.832|0.824/0.825|108/108|
|Latin-1|8192|16|1.013/1.009|0.943/0.946|0.948/0.937|0.886/0.945|106/108|
|Latin-1|8192|64|1.015/1.007|0.946/0.947|0.953/0.939|0.712/0.966|104/104|
|Latin-1|8192|256|1.009/1.007|0.956/0.951|0.979/0.943|0.932/0.928|93/95|
|UTF-16|8|1|1.008/1.005|0.922/0.928|1.087/1.084|1.067/1.097|81/81|
|UTF-16|8|4|1.090/1.076|1.015/1.001|1.027/1.035|0.990/1.010|46/54|
|UTF-16|8|16|1.092/1.075|1.012/1.012|1.024/1.005|0.972/0.978|28/35|
|UTF-16|8|64|1.089/1.062|1.008/1.006|0.992/0.997|0.888/0.992|34/42|
|UTF-16|8|256|1.089/1.070|1.009/1.010|1.007/1.008|0.868/1.159|35/34|
|UTF-16|17|1|0.908/0.821|0.931/0.932|1.202/1.222|1.213/1.228|94/96|
|UTF-16|17|4|0.908/0.824|0.929/0.931|1.173/1.172|1.205/1.155|84/85|
|UTF-16|17|16|0.932/0.846|0.949/0.943|1.037/1.033|1.016/1.021|70/71|
|UTF-16|17|64|0.944/0.871|0.973/0.974|1.005/0.976|0.878/0.956|84/81|
|UTF-16|17|256|0.951/0.869|0.977/0.974|0.976/0.970|1.041/0.962|86/95|
|UTF-16|64|1|0.909/0.820|0.931/0.931|1.135/0.924|1.259/1.103|101/106|
|UTF-16|64|4|0.905/0.816|0.924/0.921|0.961/0.984|0.976/0.983|95/96|
|UTF-16|64|16|0.917/0.833|0.935/0.931|0.941/0.929|0.903/0.884|105/108|
|UTF-16|64|64|0.914/0.828|0.932/0.930|0.933/0.922|0.908/0.925|105/108|
|UTF-16|64|256|0.914/0.826|0.930/0.927|0.932/0.921|0.909/0.880|106/107|
|UTF-16|1024|1|0.905/0.815|0.826/0.822|0.830/0.818|0.805/0.819|107/108|
|UTF-16|1024|4|0.904/0.817|0.855/0.852|0.853/0.845|0.838/0.838|108/108|
|UTF-16|1024|16|0.970/0.881|0.931/0.928|0.928/0.930|0.927/0.928|106/108|
|UTF-16|1024|64|0.969/0.877|0.930/0.926|0.933/0.920|0.667/0.878|107/106|
|UTF-16|1024|256|0.968/0.877|0.930/0.929|0.927/0.933|0.663/0.923|108/108|
|UTF-16|8192|1|1.002/0.925|0.873/0.873|0.686/0.669|0.687/0.629|107/108|
|UTF-16|8192|4|1.002/0.924|0.875/0.816|0.680/0.667|0.876/0.662|106/108|
|UTF-16|8192|16|1.008/0.967|0.936/0.927|0.762/0.698|0.737/0.914|106/104|
|UTF-16|8192|64|1.005/0.917|0.942/0.934|1.033/0.891|1.022/1.027|98/102|
|UTF-16|8192|256|1.022/0.989|0.966/0.970|1.150/1.162|0.909/1.160|65/63|
|Mixed|8|1|1.006/1.018|0.936/0.966|1.138/1.201|1.200/1.222|69/58|
|Mixed|8|4|1.122/0.926|0.998/0.962|1.230/1.245|1.319/1.296|55/73|
|Mixed|8|16|1.090/0.913|0.953/0.952|1.141/1.100|1.162/1.187|91/100|
|Mixed|8|64|1.087/0.909|0.952/0.951|0.972/0.948|1.106/0.942|102/106|
|Mixed|8|256|1.086/0.909|0.953/0.950|0.972/0.942|0.958/0.947|103/108|
|Mixed|17|1|1.017/0.901|0.922/0.922|1.078/1.102|1.092/1.055|96/96|
|Mixed|17|4|0.947/0.878|0.913/0.911|1.069/1.043|1.055/1.025|96/97|
|Mixed|17|16|0.940/0.834|0.924/0.926|0.986/0.976|0.990/0.970|101/100|
|Mixed|17|64|0.954/0.836|0.938/0.929|0.951/0.938|0.980/0.915|106/107|
|Mixed|17|256|0.956/0.817|0.935/0.931|0.938/0.930|0.968/0.926|106/108|
|Mixed|64|1|0.921/0.904|0.919/0.916|0.956/0.918|1.106/1.141|103/106|
|Mixed|64|4|0.927/0.908|0.915/0.912|0.951/0.959|0.969/0.964|103/106|
|Mixed|64|16|0.934/0.912|0.923/0.920|0.922/0.920|0.918/0.863|108/108|
|Mixed|64|64|0.935/0.911|0.922/0.918|0.915/0.914|0.921/0.894|108/108|
|Mixed|64|256|0.936/0.909|0.922/0.919|0.921/0.918|0.922/0.893|107/108|
|Mixed|1024|1|0.921/0.902|0.905/0.903|0.900/0.889|0.838/0.891|108/108|
|Mixed|1024|4|0.927/0.909|0.927/0.927|0.944/0.916|0.969/0.919|106/108|
|Mixed|1024|16|0.937/0.920|0.942/0.938|0.942/0.936|0.911/0.921|103/106|
|Mixed|1024|64|0.938/0.922|0.943/0.942|0.949/0.943|1.013/0.927|104/105|
|Mixed|1024|256|0.936/0.920|0.943/0.943|0.950/0.937|1.023/0.941|105/104|
|Mixed|8192|1|0.971/0.946|0.818/0.810|0.809/0.812|0.810/0.811|107/108|
|Mixed|8192|4|0.999/0.984|0.847/0.841|0.838/0.831|0.854/0.816|108/108|
|Mixed|8192|16|1.009/0.999|0.921/0.923|0.920/0.920|0.984/0.922|105/108|
|Mixed|8192|64|1.009/0.999|0.940/0.937|0.941/0.936|0.963/0.938|103/106|
|Mixed|8192|256|1.018/1.005|0.954/0.957|0.952/0.931|0.953/0.939|90/84|

### Ragged inline reads

The scan loop now bounds the physical inline array index independently
of each logical length. The loaded unit is returned only for an in-range
position. Overflow owners and the odd tail use ordinary checked access.
This does not allocate or change owner layout.

In the preceding K=1, N=8 Latin-1 sample, the median ratio to NG was
0.925/0.926 when every row supplied a unit. At position 6 it rose to
1.390/1.381 and at position 7 to 1.452/1.423. This partition uses only
13 or 14 samples per direction per missing position. Treat it as a clue,
not a causal attribution to a specific hardware event.

Same checked scan protocol. Compare saved and revised scan executables
and NG in all six orders, then in reverse, starting seeds 635417 and
911842. Six warmups and 108 retained triplets per direction. Shared load.
All 75 median ratios led NG twice. P95 led 67/68 and P99 led 66/65
cases in the two directions. Whole-process cycle ratios to NG changed
from 0.928/0.925 to 0.893/0.890, peak RSS from 0.788/0.787 to
0.787/0.787. This result is specific to positional scans. A separate
pooled-exact text_batches screen (seed 316424, six warmups and twelve
measured triplets) led NG for all 15 lifecycle medians but only seven
isolated valid-index reads. The individual get API is unchanged.

|Encoding|N|K|Median / previous|Median / NG|P95 / NG|P99 / NG|Wins / 108|
|---|---:|---:|---:|---:|---:|---:|---:|
|Latin-1|8|1|0.870/0.875|0.820/0.819|1.078/1.086|1.075/1.101|81/82|
|Latin-1|8|4|0.887/0.882|0.903/0.911|0.941/0.935|0.827/0.925|74/77|
|Latin-1|8|16|0.891/0.891|0.917/0.915|0.891/0.905|0.799/0.885|108/107|
|Latin-1|8|64|0.889/0.889|0.913/0.912|0.874/0.908|0.859/0.805|106/107|
|Latin-1|8|256|0.890/0.888|0.909/0.907|0.887/0.897|0.812/0.857|107/108|
|Latin-1|17|1|0.877/0.877|0.811/0.810|1.041/1.033|0.902/1.045|94/96|
|Latin-1|17|4|0.880/0.878|0.811/0.809|0.932/0.990|0.779/1.027|95/97|
|Latin-1|17|16|0.882/0.881|0.836/0.825|0.897/0.884|0.867/0.892|108/107|
|Latin-1|17|64|0.885/0.883|0.851/0.846|0.854/0.859|0.806/0.837|108/108|
|Latin-1|17|256|0.884/0.884|0.850/0.849|0.834/0.847|0.688/0.828|108/108|
|Latin-1|64|1|0.985/0.986|0.907/0.903|0.887/0.905|0.651/0.893|103/104|
|Latin-1|64|4|0.985/0.986|0.901/0.900|0.882/0.903|0.618/0.902|107/108|
|Latin-1|64|16|0.980/0.985|0.906/0.905|0.900/0.903|0.662/0.890|107/108|
|Latin-1|64|64|0.982/0.981|0.904/0.903|0.888/0.897|0.659/0.897|108/108|
|Latin-1|64|256|0.980/0.980|0.902/0.900|0.898/0.898|0.833/0.908|108/108|
|Latin-1|1024|1|0.986/0.985|0.889/0.889|0.881/0.885|0.839/0.831|108/108|
|Latin-1|1024|4|0.986/0.987|0.906/0.905|0.895/0.901|0.643/0.898|107/108|
|Latin-1|1024|16|0.991/0.989|0.919/0.915|0.912/0.915|0.767/0.869|108/108|
|Latin-1|1024|64|0.990/0.989|0.917/0.913|0.908/0.915|0.919/0.913|106/108|
|Latin-1|1024|256|0.994/0.989|0.916/0.913|0.903/0.911|0.684/0.917|107/108|
|Latin-1|8192|1|0.998/0.993|0.764/0.760|0.753/0.755|0.713/0.766|108/108|
|Latin-1|8192|4|1.002/0.999|0.827/0.832|0.826/0.829|0.771/0.830|108/108|
|Latin-1|8192|16|1.003/1.002|0.948/0.948|0.932/0.949|0.893/0.913|105/105|
|Latin-1|8192|64|1.007/1.005|0.946/0.946|0.927/0.954|0.789/0.868|103/104|
|Latin-1|8192|256|1.004/1.005|0.953/0.956|0.901/0.962|0.989/0.956|93/94|
|UTF-16|8|1|0.878/0.876|0.820/0.813|0.926/0.923|0.772/0.914|82/84|
|UTF-16|8|4|0.871/0.870|0.875/0.869|0.883/0.871|0.863/0.896|102/106|
|UTF-16|8|16|0.870/0.871|0.883/0.882|0.868/0.893|0.776/0.918|108/107|
|UTF-16|8|64|0.873/0.873|0.880/0.878|0.849/0.879|0.738/0.843|108/108|
|UTF-16|8|256|0.874/0.871|0.879/0.879|0.867/0.880|0.698/0.858|108/108|
|UTF-16|17|1|0.986/0.985|0.930/0.919|0.971/0.979|0.699/0.898|94/97|
|UTF-16|17|4|0.986/0.987|0.925/0.913|0.982/0.997|0.864/0.908|88/95|
|UTF-16|17|16|0.971/0.971|0.941/0.923|0.964/0.938|0.936/0.956|82/84|
|UTF-16|17|64|0.971/0.969|0.947/0.938|0.944/0.946|0.910/0.949|104/104|
|UTF-16|17|256|0.969/0.968|0.943/0.942|0.943/0.943|0.917/0.930|105/106|
|UTF-16|64|1|0.986/0.986|0.919/0.918|0.922/0.925|0.819/0.967|104/104|
|UTF-16|64|4|0.989/0.987|0.921/0.912|0.914/0.909|0.806/0.922|104/108|
|UTF-16|64|16|0.989/0.977|0.921/0.916|0.919/0.912|0.874/0.912|106/108|
|UTF-16|64|64|0.985/0.983|0.916/0.917|0.917/0.918|1.072/0.858|106/107|
|UTF-16|64|256|0.983/0.983|0.915/0.917|0.889/0.916|0.680/0.913|108/108|
|UTF-16|1024|1|0.988/0.986|0.817/0.817|0.818/0.814|0.597/0.800|108/108|
|UTF-16|1024|4|0.990/0.987|0.853/0.845|0.842/0.846|0.633/0.837|108/108|
|UTF-16|1024|16|1.003/0.997|0.928/0.922|0.891/0.925|0.775/0.914|106/108|
|UTF-16|1024|64|0.999/0.994|0.927/0.921|0.927/0.917|0.973/0.777|103/108|
|UTF-16|1024|256|0.998/0.995|0.923/0.924|0.722/0.924|0.660/0.649|104/108|
|UTF-16|8192|1|1.003/1.002|0.832/0.858|0.664/0.690|0.810/0.679|107/108|
|UTF-16|8192|4|1.003/0.999|0.874/0.877|0.685/0.686|0.802/0.667|106/108|
|UTF-16|8192|16|1.003/0.999|0.935/0.917|0.738/0.755|0.691/0.683|103/105|
|UTF-16|8192|64|0.989/0.994|0.933/0.935|0.877/0.761|0.887/0.735|99/105|
|UTF-16|8192|256|0.994/0.996|0.978/0.959|1.169/0.731|1.128/0.702|66/81|
|Mixed|8|1|0.891/0.867|0.820/0.801|1.099/0.900|1.080/1.173|77/93|
|Mixed|8|4|0.892/0.869|0.869/0.842|1.151/1.114|1.125/1.154|85/95|
|Mixed|8|16|0.889/0.881|0.841/0.840|1.134/1.135|1.231/1.037|90/88|
|Mixed|8|64|0.892/0.887|0.839/0.845|1.094/1.147|1.095/1.160|97/78|
|Mixed|8|256|0.885/0.883|0.837/0.840|0.820/1.113|0.981/1.197|106/86|
|Mixed|17|1|0.987/0.986|0.908/0.909|1.051/1.081|1.010/1.140|98/90|
|Mixed|17|4|0.986/0.985|0.899/0.899|0.996/1.000|0.935/1.011|99/102|
|Mixed|17|16|0.988/0.985|0.912/0.905|0.951/0.958|0.918/0.954|104/105|
|Mixed|17|64|0.984/0.983|0.910/0.918|0.924/0.922|0.911/0.916|105/108|
|Mixed|17|256|0.982/0.980|0.913/0.916|0.907/0.927|0.873/0.923|105/108|
|Mixed|64|1|0.983/0.976|0.896/0.897|0.878/0.904|0.882/0.891|104/106|
|Mixed|64|4|0.972/0.966|0.891/0.888|0.896/0.888|0.933/0.911|106/108|
|Mixed|64|16|0.966/0.963|0.887/0.887|0.887/0.899|0.934/0.892|108/108|
|Mixed|64|64|0.966/0.964|0.888/0.888|0.888/0.888|0.876/0.881|107/108|
|Mixed|64|256|0.964/0.965|0.887/0.889|0.890/0.891|0.879/0.893|107/108|
|Mixed|1024|1|0.976/0.977|0.881/0.884|0.837/0.887|0.852/0.909|107/107|
|Mixed|1024|4|0.971/0.971|0.896/0.898|0.885/0.899|0.878/0.846|107/108|
|Mixed|1024|16|0.982/0.982|0.919/0.923|0.918/0.927|0.890/0.930|105/107|
|Mixed|1024|64|0.980/0.980|0.920/0.922|0.921/0.923|0.815/0.910|106/108|
|Mixed|1024|256|0.980/0.976|0.918/0.920|0.922/0.924|0.928/0.928|107/108|
|Mixed|8192|1|1.012/0.993|0.796/0.810|0.799/0.816|0.804/0.820|107/108|
|Mixed|8192|4|0.996/0.994|0.820/0.860|0.826/0.865|0.838/0.863|108/108|
|Mixed|8192|16|1.002/0.998|0.928/0.925|0.930/0.922|1.102/0.884|103/107|
|Mixed|8192|64|0.995/0.999|0.933/0.938|0.934/0.939|0.963/0.963|104/103|
|Mixed|8192|256|1.010/1.013|0.942/0.966|0.862/0.968|0.987/0.939|83/82|

### Valid-index reads with a checked external control

Keep the original text_batches reference unchanged. In a separate copy
of the QuickJS-NG 0.18.0 driver (original source SHA-256
2b62a56121e7285bcb8202aae2229ce34678d93df7a61105982d4041fb5337f1),
insert `if (pos >= s->len) return 4;` immediately before the timed
`hash=31*hash+string_get(s,pos);` line. Use the same MSVC flags and
support libraries as for the checked scan driver. This mirrors the
valid-index requirement of the Rust pooled-exact driver's unwrap.
The new control is diagnostic. It does not replace the frozen reference
or establish the cost of an individual instruction.

Shared load, seeds 983339 through 983452 for each case. Cycle the six
permutations of checked NG, Rust and original NG. Discard six warmups,
then retain 108 triplets per case. All digests agreed. The first ratio
compares Rust read time to original NG. All others use checked NG.
Median times and process metrics are paired ratios. P95 and P99 compare
sorted read times at indices 102 and 106. Total sums creation, reading,
comparison and release. Cycles and peak RSS include process startup.
Wins count strictly faster Rust reads out of 108.

|Mode|Units|Read / original|Read / checked|P95|P99|Total|Cycles|Peak RSS|Wins|
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
|Latin-1|8|1.300|1.206|1.201|1.207|0.652|0.691|0.819|0|
|Latin-1|17|1.293|1.221|1.206|1.237|0.690|0.719|0.819|0|
|Latin-1|64|1.062|0.959|0.963|0.935|0.658|0.708|0.834|93|
|Latin-1|1024|0.870|0.831|0.864|0.986|0.295|0.670|0.752|105|
|Latin-1|8192|0.677|0.692|0.633|0.604|0.649|0.789|0.859|107|
|UTF-16|8|1.073|0.986|0.975|0.963|0.677|0.705|0.818|84|
|UTF-16|17|1.079|1.002|1.004|1.012|0.649|0.698|0.819|51|
|UTF-16|64|1.062|0.942|0.946|0.961|0.444|0.639|0.834|104|
|UTF-16|1024|0.887|0.852|0.857|0.785|0.240|0.598|0.761|107|
|UTF-16|8192|0.354|0.310|0.454|0.539|0.118|0.311|0.891|106|
|Mixed|8|1.081|0.992|0.988|0.982|0.697|0.718|0.818|76|
|Mixed|17|1.087|0.992|1.001|1.044|0.648|0.696|0.819|72|
|Mixed|64|0.919|0.925|0.920|0.938|0.480|0.657|0.833|107|
|Mixed|1024|0.844|0.817|0.808|0.805|0.133|0.512|0.774|107|
|Mixed|8192|0.400|0.377|0.645|0.816|0.144|0.385|0.872|104|

The checked control still leads on short Latin-1. Four independent
screens tested capacity filtering, a minimum of physical and logical
lengths, a separate inline byte check, and checked prefix slicing.
Each reduced short Latin-1 time at the expense of UTF-16 reads.
None was adopted. The allocation-free scan API remains separate.

### Operand delivery policy dispatch

Run release diagnostic-general operand_delivery SEED. The six numeric
arms are Wide, Packed and Mixed in order, materialized then direct for
each. Rows give steps, literal quarters, arm, elapsed ns, retained column
bytes and final digest. Every timed row applies 65,536 binary operations
in lists of 4, 32 or 256 steps, with shuffled literal positions. Validation,
initialization and result checks are excluded. Compare every cell bitwise
with a separate numeric array using the same arithmetic primitives and
verify scratch cleanup. This tests delivery, not arithmetic semantics.
Mixed and Packed share their cell encoding here. No register bank is used.

The revised version selects the literal policy once after preflight.
Compare each mode against itself before the change. Only materialized
is the general baseline. No type feedback or operation-specific shortcuts.
This is an internal comparison without a matching QuickJS-NG list API.

Seeds 418531 through 418644, revised executable first on even rounds,
alternating launch order. Discard six warmups, retain 108 paired samples
under shared load. Rotate arm order by seed. All digests and retained
bytes matched. Median process cycles ratio 0.891, peak RSS ratio 1.000.
The probe grew from 197120 to 198656 bytes. P95/P99 divide separately
sorted durations at ranks 102/106 (zero-based). Wins count faster pairs.

|Layout|Mode|Steps|Literal %|Median ratio|P95|P99|Wins|
|---|---|---:|---:|---:|---:|---:|---:|
|Wide|Materialized|4|0|0.977|0.996|0.988|79|
|Wide|Direct|4|0|1.021|1.038|1.051|24|
|Packed|Materialized|4|0|1.000|1.011|0.889|56|
|Packed|Direct|4|0|0.634|0.667|0.744|107|
|Mixed|Materialized|4|0|1.000|1.009|1.029|54|
|Mixed|Direct|4|0|0.628|0.655|0.707|107|
|Wide|Materialized|4|25|0.972|0.988|0.948|88|
|Wide|Direct|4|25|1.006|1.019|0.989|45|
|Packed|Materialized|4|25|1.002|1.007|1.003|51|
|Packed|Direct|4|25|0.647|0.667|0.672|108|
|Mixed|Materialized|4|25|0.997|1.014|1.104|55|
|Mixed|Direct|4|25|0.644|0.663|0.658|108|
|Wide|Materialized|4|50|0.972|0.993|0.983|81|
|Wide|Direct|4|50|1.002|1.003|0.993|52|
|Packed|Materialized|4|50|1.000|1.001|0.995|55|
|Packed|Direct|4|50|0.693|0.688|0.671|108|
|Mixed|Materialized|4|50|1.002|1.006|1.022|49|
|Mixed|Direct|4|50|0.690|0.680|0.673|108|
|Wide|Materialized|4|75|0.976|0.989|1.012|84|
|Wide|Direct|4|75|0.987|1.001|0.994|74|
|Packed|Materialized|4|75|0.999|1.007|1.038|57|
|Packed|Direct|4|75|0.706|0.703|0.697|108|
|Mixed|Materialized|4|75|1.001|0.997|1.032|53|
|Mixed|Direct|4|75|0.713|0.713|0.742|108|
|Wide|Materialized|4|100|0.974|0.998|1.002|87|
|Wide|Direct|4|100|0.978|0.982|0.992|88|
|Packed|Materialized|4|100|1.006|1.004|1.054|47|
|Packed|Direct|4|100|0.733|0.765|0.755|108|
|Mixed|Materialized|4|100|1.000|1.001|0.965|54|
|Mixed|Direct|4|100|0.729|0.762|0.759|108|
|Wide|Materialized|32|0|0.978|0.541|0.510|78|
|Wide|Direct|32|0|1.025|0.476|0.494|28|
|Packed|Materialized|32|0|0.996|1.000|1.090|63|
|Packed|Direct|32|0|0.580|0.611|0.685|107|
|Mixed|Materialized|32|0|0.998|0.996|0.994|57|
|Mixed|Direct|32|0|0.583|0.629|1.041|106|
|Wide|Materialized|32|25|0.977|0.701|0.684|88|
|Wide|Direct|32|25|1.007|0.651|0.572|50|
|Packed|Materialized|32|25|0.996|0.831|0.887|58|
|Packed|Direct|32|25|0.579|0.498|0.492|108|
|Mixed|Materialized|32|25|0.992|0.829|0.807|64|
|Mixed|Direct|32|25|0.589|0.494|0.568|108|
|Wide|Materialized|32|50|0.983|1.376|1.399|77|
|Wide|Direct|32|50|1.000|1.506|0.872|54|
|Packed|Materialized|32|50|1.015|1.206|1.010|38|
|Packed|Direct|32|50|0.629|0.865|0.961|105|
|Mixed|Materialized|32|50|1.016|1.214|1.232|36|
|Mixed|Direct|32|50|0.639|0.879|1.195|104|
|Wide|Materialized|32|75|0.974|0.974|0.983|95|
|Wide|Direct|32|75|0.984|0.986|0.915|76|
|Packed|Materialized|32|75|1.000|0.990|1.083|54|
|Packed|Direct|32|75|0.657|0.651|0.651|108|
|Mixed|Materialized|32|75|0.999|1.002|1.107|56|
|Mixed|Direct|32|75|0.658|0.662|0.692|108|
|Wide|Materialized|32|100|0.973|0.972|0.958|92|
|Wide|Direct|32|100|0.971|0.946|0.947|92|
|Packed|Materialized|32|100|0.950|0.942|0.930|94|
|Packed|Direct|32|100|0.699|0.757|0.769|108|
|Mixed|Materialized|32|100|0.953|0.931|0.968|90|
|Mixed|Direct|32|100|0.697|0.724|0.777|108|
|Wide|Materialized|256|0|0.913|0.684|0.937|97|
|Wide|Direct|256|0|0.972|0.958|1.037|70|
|Packed|Materialized|256|0|1.000|0.989|1.018|54|
|Packed|Direct|256|0|0.763|0.802|0.683|108|
|Mixed|Materialized|256|0|0.999|0.982|0.899|56|
|Mixed|Direct|256|0|0.764|0.748|0.685|107|
|Wide|Materialized|256|25|0.942|0.934|0.884|90|
|Wide|Direct|256|25|0.987|0.978|0.477|66|
|Packed|Materialized|256|25|0.981|0.985|0.934|77|
|Packed|Direct|256|25|0.775|0.803|0.850|108|
|Mixed|Materialized|256|25|0.983|0.997|1.086|71|
|Mixed|Direct|256|25|0.776|0.778|0.764|108|
|Wide|Materialized|256|50|0.972|0.977|0.981|94|
|Wide|Direct|256|50|1.000|1.005|0.721|55|
|Packed|Materialized|256|50|0.982|0.983|1.125|88|
|Packed|Direct|256|50|0.836|0.847|0.874|108|
|Mixed|Materialized|256|50|0.982|0.980|0.974|81|
|Mixed|Direct|256|50|0.835|0.854|0.839|108|
|Wide|Materialized|256|75|0.968|0.969|0.980|91|
|Wide|Direct|256|75|0.973|0.712|0.505|73|
|Packed|Materialized|256|75|0.965|0.980|0.976|90|
|Packed|Direct|256|75|0.831|0.844|0.843|108|
|Mixed|Materialized|256|75|0.976|0.980|0.972|81|
|Mixed|Direct|256|75|0.817|0.835|0.853|108|
|Wide|Materialized|256|100|0.974|0.983|0.969|97|
|Wide|Direct|256|100|0.971|0.954|0.946|69|
|Packed|Materialized|256|100|0.905|0.929|0.927|106|
|Packed|Direct|256|100|0.795|0.800|0.799|108|
|Mixed|Materialized|256|100|0.911|0.927|0.930|106|
|Mixed|Direct|256|100|0.796|0.808|0.825|108|

Repeat system SEED LAYOUT 2048 in separate processes. Two warmups then
24 alternating pairs per layout, original first at seed 331421, revised
first at seed 635124. All 21 rows per process matched except time.
The table shows paired median elapsed ratios for the list-bearing rows.
These combined component timings include object conversion and storage.

|Layout|Mode|NaN stride|Forward|Reverse|
|---|---|---:|---:|---:|
|wide|materialized|0|0.968|0.981|
|wide|direct|0|0.983|0.996|
|wide|materialized|64|0.976|0.993|
|wide|direct|64|0.982|0.999|
|wide|materialized|4|0.987|0.985|
|wide|direct|4|0.989|0.984|
|packed|materialized|0|0.985|0.992|
|packed|direct|0|0.929|0.928|
|packed|materialized|64|0.990|1.001|
|packed|direct|64|0.925|0.926|
|packed|materialized|4|0.994|0.981|
|packed|direct|4|0.924|0.930|
|mixed|materialized|0|1.005|0.995|
|mixed|direct|0|0.925|0.934|
|mixed|materialized|64|0.996|1.014|
|mixed|direct|64|0.922|0.922|
|mixed|materialized|4|1.005|0.992|
|mixed|direct|4|0.921|0.920|

### Value layout comparison after operand policy dispatch

Ordinary release builds with diagnostic-general. The large layout checker
at seed 171371 verified 372 result rows and 17 rejection cases across 53
processes. Run system with 2048 records, seeds 1492201 through 1492314,
rotating all six launch permutations of wide, packed and mixed. Separately
run layout with seeds 1273251 through 1273364, order index round modulo
six. Each series excludes six warmups and retains 108 samples under shared
load. Checksums and work sizes agree across layouts. The original layout
copy and transfer checksums are counts, with separate value checks outside
the timer. W, P, M denote Wide, Packed and Mixed.

|System process|Median CPU cycles|Peak RSS bytes (median)|Peak commit bytes (median)|Median faults|
|---|---:|---:|---:|---:|
|W|290717156|7319552|5464064|4364|
|P|298181467|5738496|3403776|3616|
|M|305418930|6004736|3657728|3947|

The system process includes validation and both literal policies. Without
conflicting NaNs the materialized workload retained about 27% fewer bytes
in either compact layout, at a paired median time cost of 9–11%.
Process memory and retained bytes have different scopes. The arithmetic
probe loads two operands, adds and stores the result. Compact layouts
benefited on sequential data. For heterogeneous transfers through a
register the mixed layout took 4.96 and 4.82 times the wide time at
16384 and 262144 items. It decodes and re-encodes values. Plain copies
between cells avoid this round trip. These data support retaining Wide
for latency-sensitive mixed operations and evaluating Packed for memory
pressure. They do not establish a universal default or a VM result.

Times are ns per reported work unit (batch elapsed divided by work units
and repetitions). P95 and P99 use sorted indices 102 and 106. Ratios are
medians of paired times against Wide. Wins count strictly faster samples.
Retained bytes are median reported capacities with the scope of each probe.

|Case|Layout|Bytes|Median|P95|P99|Ratio|Wins|
|---|---|---:|---:|---:|---:|---:|---:|
|system/copy/2048/nan-stride-0|W|1457642|1.149|1.231|1.265|1.000|-|
|system/copy/2048/nan-stride-0|P|1064362|2.062|2.174|2.245|1.797|0|
|system/copy/2048/nan-stride-0|M|1064370|2.086|2.255|2.339|1.798|0|
|system/transfer/2048/nan-stride-0|W|1457642|2.092|2.295|3.403|1.000|-|
|system/transfer/2048/nan-stride-0|P|1064362|2.845|3.072|3.519|1.339|2|
|system/transfer/2048/nan-stride-0|M|1064370|4.162|4.426|4.558|1.983|0|
|system/roots/2048/nan-stride-0|W|1457642|47.189|50.641|53.986|1.000|-|
|system/roots/2048/nan-stride-0|P|1064362|59.772|63.831|67.621|1.268|0|
|system/roots/2048/nan-stride-0|M|1064370|58.130|62.665|63.342|1.225|0|
|system/materialized/2048/nan-stride-0|W|1457642|542.780|588.385|608.881|1.000|-|
|system/materialized/2048/nan-stride-0|P|1064362|592.099|625.928|649.280|1.093|0|
|system/materialized/2048/nan-stride-0|M|1064370|596.274|637.061|659.723|1.104|1|
|system/direct/2048/nan-stride-0|W|1457642|553.442|605.084|627.014|1.000|-|
|system/direct/2048/nan-stride-0|P|1064362|571.417|616.431|633.984|1.033|12|
|system/direct/2048/nan-stride-0|M|1064370|565.973|602.576|618.298|1.027|20|
|system/transfer-disjoint/2048/nan-stride-0|W|1719786|2.083|2.301|2.677|1.000|-|
|system/transfer-disjoint/2048/nan-stride-0|P|1195434|2.808|3.083|3.185|1.353|1|
|system/transfer-disjoint/2048/nan-stride-0|M|1195442|4.124|4.404|4.704|1.965|0|
|system/transfer-alternating/2048/nan-stride-0|W|1719786|2.081|2.290|2.640|1.000|-|
|system/transfer-alternating/2048/nan-stride-0|P|1195434|2.805|3.057|3.152|1.340|0|
|system/transfer-alternating/2048/nan-stride-0|M|1195442|4.116|4.449|4.606|1.962|0|
|system/copy/2048/nan-stride-64|W|1457642|1.149|1.235|1.297|1.000|-|
|system/copy/2048/nan-stride-64|P|1065994|2.090|2.245|2.411|1.819|0|
|system/copy/2048/nan-stride-64|M|1066002|2.095|2.234|2.280|1.822|0|
|system/transfer/2048/nan-stride-64|W|1457642|2.087|2.199|2.296|1.000|-|
|system/transfer/2048/nan-stride-64|P|1065994|2.879|3.146|3.314|1.373|0|
|system/transfer/2048/nan-stride-64|M|1066002|4.165|4.454|5.293|1.985|0|
|system/roots/2048/nan-stride-64|W|1457642|46.814|50.623|53.546|1.000|-|
|system/roots/2048/nan-stride-64|P|1065994|59.998|64.026|64.685|1.275|0|
|system/roots/2048/nan-stride-64|M|1066002|58.441|63.086|66.852|1.245|0|
|system/materialized/2048/nan-stride-64|W|1457642|541.861|594.220|624.475|1.000|-|
|system/materialized/2048/nan-stride-64|P|1065994|598.917|640.399|653.955|1.104|1|
|system/materialized/2048/nan-stride-64|M|1066002|600.812|643.018|656.598|1.109|1|
|system/direct/2048/nan-stride-64|W|1457642|535.629|587.189|616.241|1.000|-|
|system/direct/2048/nan-stride-64|P|1065994|552.756|588.721|600.421|1.029|18|
|system/direct/2048/nan-stride-64|M|1066002|548.557|590.717|602.020|1.024|17|
|system/transfer-disjoint/2048/nan-stride-64|W|1719786|2.072|2.287|2.619|1.000|-|
|system/transfer-disjoint/2048/nan-stride-64|P|1197834|2.883|3.086|3.098|1.383|0|
|system/transfer-disjoint/2048/nan-stride-64|M|1199378|4.146|4.441|4.572|1.995|0|
|system/transfer-alternating/2048/nan-stride-64|W|1719786|2.061|2.248|2.660|1.000|-|
|system/transfer-alternating/2048/nan-stride-64|P|1197834|2.858|3.094|3.182|1.374|1|
|system/transfer-alternating/2048/nan-stride-64|M|1199378|4.124|4.408|4.541|2.003|0|
|system/copy/2048/nan-stride-4|W|1457642|1.150|1.231|1.242|1.000|-|
|system/copy/2048/nan-stride-4|P|1089034|2.209|2.368|2.385|1.925|0|
|system/copy/2048/nan-stride-4|M|1089042|2.220|2.384|2.432|1.931|0|
|system/transfer/2048/nan-stride-4|W|1457642|2.087|2.239|2.354|1.000|-|
|system/transfer/2048/nan-stride-4|P|1089034|3.232|3.530|3.629|1.543|1|
|system/transfer/2048/nan-stride-4|M|1089042|4.387|5.415|5.557|2.101|0|
|system/roots/2048/nan-stride-4|W|1457642|47.104|56.323|59.271|1.000|-|
|system/roots/2048/nan-stride-4|P|1089034|61.920|73.413|76.984|1.334|0|
|system/roots/2048/nan-stride-4|M|1089042|60.626|68.622|70.306|1.288|1|
|system/materialized/2048/nan-stride-4|W|1457642|548.740|602.197|620.941|1.000|-|
|system/materialized/2048/nan-stride-4|P|1089034|605.139|647.797|660.114|1.105|1|
|system/materialized/2048/nan-stride-4|M|1089042|606.232|657.123|680.109|1.108|2|
|system/direct/2048/nan-stride-4|W|1457642|542.081|586.249|600.970|1.000|-|
|system/direct/2048/nan-stride-4|P|1089034|563.629|602.228|614.594|1.046|9|
|system/direct/2048/nan-stride-4|M|1089042|561.697|606.274|627.637|1.041|7|
|system/transfer-disjoint/2048/nan-stride-4|W|1719786|2.076|2.229|2.334|1.000|-|
|system/transfer-disjoint/2048/nan-stride-4|P|1232394|3.209|3.515|3.844|1.544|0|
|system/transfer-disjoint/2048/nan-stride-4|M|1256978|4.311|4.615|4.713|2.081|0|
|system/transfer-alternating/2048/nan-stride-4|W|1719786|2.075|2.238|2.375|1.000|-|
|system/transfer-alternating/2048/nan-stride-4|P|1232394|3.257|3.538|3.622|1.559|0|
|system/transfer-alternating/2048/nan-stride-4|M|1256978|4.377|4.729|4.817|2.101|0|
|sequential/add/256|W|8240|5.556|6.146|6.678|1.000|-|
|sequential/add/256|P|4120|4.103|4.536|5.018|0.738|108|
|sequential/add/256|M|4144|3.954|4.726|4.907|0.712|107|
|scatter/add/256|W|8240|5.785|6.407|6.944|1.000|-|
|scatter/add/256|P|4120|4.100|4.530|4.929|0.708|108|
|scatter/add/256|M|4144|4.002|4.592|4.868|0.697|107|
|copy/256|W|9264|1.007|1.385|1.651|1.000|-|
|copy/256|P|5144|1.242|1.374|1.497|1.233|16|
|copy/256|M|5168|1.469|1.609|1.766|1.460|1|
|transfer/256|W|9264|1.701|2.077|2.658|1.000|-|
|transfer/256|P|5144|1.877|2.191|2.381|1.102|18|
|transfer/256|M|5168|2.930|3.261|4.312|1.723|0|
|trace/512|W|9264|0.741|0.828|0.891|1.000|-|
|trace/512|P|5144|0.748|0.830|0.890|1.000|54|
|trace/512|M|5168|0.741|0.834|0.944|1.000|54|
|raw-nan/256|W|8240|1.701|2.038|2.822|1.000|-|
|raw-nan/256|P|4312|2.250|2.642|2.892|1.314|2|
|raw-nan/256|M|4528|2.616|2.973|3.161|1.533|2|
|raw-nan-disjoint/256|W|14384|1.469|1.725|1.971|1.000|-|
|raw-nan-disjoint/256|P|8600|2.240|2.591|2.731|1.530|0|
|raw-nan-disjoint/256|M|9008|2.557|2.864|3.086|1.731|0|
|raw-nan-alternating/256|W|14384|1.470|1.714|1.987|1.000|-|
|raw-nan-alternating/256|P|8600|2.337|2.609|2.789|1.582|1|
|raw-nan-alternating/256|M|9008|2.621|3.050|3.462|1.781|0|
|sequential/add/16384|W|524336|5.534|6.222|6.683|1.000|-|
|sequential/add/16384|P|262168|4.067|4.877|4.925|0.735|108|
|sequential/add/16384|M|262192|4.016|4.865|5.136|0.722|108|
|scatter/add/16384|W|524336|5.796|6.421|6.959|1.000|-|
|scatter/add/16384|P|262168|4.400|5.141|5.392|0.764|108|
|scatter/add/16384|M|262192|4.515|5.172|5.563|0.780|107|
|copy/16384|W|655408|1.273|1.487|1.563|1.000|-|
|copy/16384|P|393240|1.397|1.565|1.673|1.076|20|
|copy/16384|M|393264|1.444|1.623|1.812|1.140|2|
|transfer/16384|W|655408|1.993|2.301|2.390|1.000|-|
|transfer/16384|P|393240|2.322|2.631|2.853|1.148|1|
|transfer/16384|M|393264|9.847|11.194|12.130|4.961|0|
|trace/32768|W|655408|2.805|3.173|3.438|1.000|-|
|trace/32768|P|393240|2.130|2.382|2.644|0.756|108|
|trace/32768|M|393264|2.133|2.398|2.564|0.756|108|
|raw-nan/16384|W|524336|2.213|2.586|2.677|1.000|-|
|raw-nan/16384|P|274456|3.053|3.463|3.967|1.398|0|
|raw-nan/16384|M|286768|3.115|3.964|4.340|1.392|0|
|raw-nan-disjoint/16384|W|917552|1.664|1.926|2.007|1.000|-|
|raw-nan-disjoint/16384|P|548888|2.581|3.048|3.413|1.521|1|
|raw-nan-disjoint/16384|M|573488|2.709|3.804|3.960|1.620|0|
|raw-nan-alternating/16384|W|917552|1.666|1.933|2.821|1.000|-|
|raw-nan-alternating/16384|P|548888|2.680|3.792|4.176|1.551|2|
|raw-nan-alternating/16384|M|573488|2.726|3.343|3.743|1.644|2|
|sequential/add/262144|W|8388656|5.733|6.456|6.714|1.000|-|
|sequential/add/262144|P|4194328|4.199|4.955|5.174|0.729|108|
|sequential/add/262144|M|4194352|4.121|4.689|5.300|0.721|107|
|scatter/add/262144|W|8388656|6.317|7.828|8.891|1.000|-|
|scatter/add/262144|P|4194328|6.162|7.191|8.109|0.974|76|
|scatter/add/262144|M|4194352|5.893|7.375|9.297|0.936|98|
|copy/262144|W|9961520|1.991|2.378|2.547|1.000|-|
|copy/262144|P|5767192|1.943|2.271|2.350|0.979|63|
|copy/262144|M|5767216|1.989|2.309|2.625|0.990|60|
|transfer/262144|W|9961520|2.855|3.284|4.257|1.000|-|
|transfer/262144|P|5767192|2.795|3.291|3.945|0.987|60|
|transfer/262144|M|5767216|13.512|15.733|17.310|4.822|0|
|trace/524288|W|9961520|3.184|3.655|3.766|1.000|-|
|trace/524288|P|5767192|2.475|2.723|2.909|0.774|108|
|trace/524288|M|5767216|2.475|2.783|3.157|0.778|107|
|raw-nan/262144|W|8388656|3.359|3.927|4.437|1.000|-|
|raw-nan/262144|P|4390936|3.723|4.193|4.362|1.113|7|
|raw-nan/262144|M|4587568|4.100|5.097|5.835|1.220|2|
|raw-nan-disjoint/262144|W|14680112|2.492|3.004|5.182|1.000|-|
|raw-nan-disjoint/262144|P|8781848|3.579|4.165|4.555|1.443|2|
|raw-nan-disjoint/262144|M|9175088|3.759|4.432|4.858|1.491|2|
|raw-nan-alternating/262144|W|14680112|3.667|5.872|6.710|1.000|-|
|raw-nan-alternating/262144|P|8781848|3.830|4.597|4.704|1.074|45|
|raw-nan-alternating/262144|M|9175088|3.933|5.354|6.260|1.101|33|

A separate screen kept the register load but reused the encoded source
for a mixed store when it held no escaped number. Other stores used the
original path. At 256, 16384 and 262144 items the mixed transfer ratios
to the previous version were 1.341, 1.046 and 1.025. Raw NaN transfer
ratios were 1.447, 1.400 and 1.241. Six warmups and twelve alternating
pairs starting at seed 418332. This change was not retained.

### Ordered numeric reduction block width

Checked sums now walk 32 consecutive cells per block instead of 16.
The accumulator still observes each number in source order. There is
no reassociation, temporary projection array or arithmetic on misses.
The inline packed reduction already used 32 cells and is unchanged.
Masks of numeric offsets, temporary compaction, masked selection and
a finite-block control all showed regressions in screening.

Release diagnostic-general arithmetic SEED COUNT 0 LAYOUT --column
against the previous build and the original QuickJS-NG reference
driver (SEED COUNT 0). Use seeds 682371 + 233*j for j=0..113,
discard the first six triplets, rotate all six reverse permutations of
previous, revised and reference. Within each Rust launch group run
wide, packed and mixed as separate processes. Shared load. All four
checksums matched. At 17389 cells Wide chain time fell 36.6%, versus
3.5% at 32749 and a 0.7% increase at 1009. A separate 12-sample
screen at 2053, 8191, 99991 and 131071 cells had Wide chain ratios
0.995, 0.997, 0.974 and 0.989 to the previous build. The larger gain
is input-size dependent.

Median paired elapsed ratios. P95/P99 compare sorted elapsed times
to NG at indices 102/106. Wins are faster pairs against NG. Process
cycle and peak RSS ratios compare Rust builds only, repeated across
the four rows per process. The external driver runs extra operations.
These measurements concern borrowed column operations only, not
coercion, point API costs or VM throughput.

|Count|Layout|Op|Previous|NG|P95 NG|P99 NG|Wins / 108|Cycles|RSS|
|---:|---|---|---:|---:|---:|---:|---:|---:|---:|
|1009|Wide|nullish|1.004|0.365|0.345|0.409|108|1.004|1.001|
|1009|Wide|add|1.000|0.557|0.648|0.702|108|1.004|1.001|
|1009|Wide|pair|1.000|0.784|0.902|0.823|104|1.004|1.001|
|1009|Wide|chain|1.007|0.939|0.851|0.745|102|1.004|1.001|
|1009|Packed|nullish|1.000|0.436|0.414|0.432|108|1.005|1.001|
|1009|Packed|add|0.999|0.366|0.386|0.433|108|1.005|1.001|
|1009|Packed|pair|1.000|0.584|0.599|0.580|108|1.005|1.001|
|1009|Packed|chain|1.001|0.976|0.962|0.931|79|1.005|1.001|
|1009|Mixed|nullish|1.000|0.436|0.411|0.426|108|1.006|1.001|
|1009|Mixed|add|1.000|0.366|0.356|0.350|108|1.006|1.001|
|1009|Mixed|pair|1.000|0.583|0.552|0.493|108|1.006|1.001|
|1009|Mixed|chain|0.999|0.972|0.925|0.923|81|1.006|1.001|
|17389|Wide|nullish|0.999|0.416|0.416|0.557|108|0.904|1.001|
|17389|Wide|add|1.000|0.213|0.214|0.272|108|0.904|1.001|
|17389|Wide|pair|1.000|0.239|0.237|0.241|108|0.904|1.001|
|17389|Wide|chain|0.634|0.483|0.496|0.485|108|0.904|1.001|
|17389|Packed|nullish|1.000|0.412|0.404|0.417|108|0.988|1.001|
|17389|Packed|add|1.000|0.111|0.114|0.120|108|0.988|1.001|
|17389|Packed|pair|1.000|0.158|0.156|0.158|108|0.988|1.001|
|17389|Packed|chain|0.980|0.497|0.490|0.462|108|0.988|1.001|
|17389|Mixed|nullish|0.995|0.411|0.412|0.411|108|0.993|1.001|
|17389|Mixed|add|1.000|0.111|0.114|0.113|108|0.993|1.001|
|17389|Mixed|pair|1.000|0.159|0.159|0.159|108|0.993|1.001|
|17389|Mixed|chain|0.960|0.494|0.494|0.507|108|0.993|1.001|
|32749|Wide|nullish|1.000|0.423|0.415|0.445|108|0.982|1.001|
|32749|Wide|add|1.000|0.198|0.194|0.198|108|0.982|1.001|
|32749|Wide|pair|1.000|0.195|0.195|0.191|108|0.982|1.001|
|32749|Wide|chain|0.965|0.827|0.859|0.899|105|0.982|1.001|
|32749|Packed|nullish|1.000|0.411|0.400|0.417|108|1.006|1.001|
|32749|Packed|add|1.000|0.103|0.100|0.120|108|1.006|1.001|
|32749|Packed|pair|1.000|0.141|0.140|0.141|108|1.006|1.001|
|32749|Packed|chain|1.012|0.903|0.902|0.887|102|1.006|1.001|
|32749|Mixed|nullish|0.996|0.408|0.401|0.407|108|1.016|1.001|
|32749|Mixed|add|1.000|0.102|0.101|0.102|108|1.016|1.001|
|32749|Mixed|pair|1.000|0.140|0.143|0.139|108|1.016|1.001|
|32749|Mixed|chain|1.014|0.903|0.912|0.935|105|1.016|1.001|

### Point numeric projection screening

Use arithmetic SEED COUNT 0 LAYOUT without the range or fold switches.
Compare the original, candidate and QuickJS-NG in all six process orders
twice, discarding the first cycle. Seeds are 31741 + 233 * round (zero-based).
Both Rust builds run Wide then Packed. All four checksums agreed in each
comparison. These are shared-load paired median time ratios to the original
at 32749 elements. Six pairs are diagnostic only.

|Candidate|Wide add|Wide pair|Packed add|Packed pair|Packed chain|
|---|---:|---:|---:|---:|---:|
|Check escape tag before numeric range|1.002|1.001|1.086|0.412|0.993|
|Check for empty escape table per Packed read|1.003|0.993|1.237|0.618|1.153|
|Zip projected operands|6.656|3.293|1.080|1.008|0.968|

Retain the existing point reader. The first candidate also reduced Packed
pair time at 17389 elements (0.463), but at 1009 elements pair time was
0.977 and add time rose to 1.291. These results do not establish a cause
in instruction selection or predict performance of the separate range API.

### Paired partial shifts

Compare the existing adjacent-word loop with two safe alternatives for
initialized buffers. Shift two low words as a u64 and merge the third
word into the high result. Obtain that word from either a stride-two
iterator or the second lane of a second pair slice starting one word later.
Keep the scalar odd tail and signed rounding. Each alternative passed the
same 35,840 oracle results and all timed checksums. Two intermediate builds
still used the stride iterator and are excluded as duplicate implementations.

Run release diagnostic-general signed_integer SEED --shifts with no extra
option, --spare-words=1024 or --destination. Alternate build order in 26
rounds, discard the first two, and use 28894562 + floor(round/2), starting
at round zero. Repeat with reversed order starting at 59812561. Shared load.
Ratios to existing Rust below show forward/reverse medians for 128 words
shifted by 16 bits. These are screening results, not new engine comparisons.

|Input access|Output|Left|Right|
|---|---|---|---|
|Stride|Pool|2.284/2.284|2.443/2.433|
|Stride|Destination|2.537/2.543|1.142/1.153|
|Overlapping pairs|Pool|1.307/1.311|1.359/1.361|
|Overlapping pairs|Destination|1.378/1.388|0.613/0.615|

Keep the current loop. Overlapping pairs helped a reused right-shift
destination but won only 9/24 and 6/24 pooled cases. Plain owned output
can bypass both changed helpers and is a control.

### Packed point representation controls

Same release point protocol and seeds as the point projection screen.
Every reported build used the same driver and matched all timed checksums.
Bias subtracts the unused singleton payload (BASE + 4) on encode. Reverse
bias subtracts the input from that constant. Tag bias subtracts 0xffff << 48.
All offsets wrap modulo 2^64. Escape-first checks the exceptional tag before
projecting a number. This is a timing screen on non-escaping inputs only.
The unchanged rebuild is a timing control. No alternate layout is adopted.

|Encoding and test order|Count|Nullish|Add|Pair|Chain|Pair vs NG|
|---|---:|---:|---:|---:|---:|---:|
|Unchanged rebuild|1009|1.000|1.020|1.042|1.018|2.430|
|Unchanged rebuild|17389|0.988|0.993|1.016|1.001|1.363|
|Unchanged rebuild|32749|1.001|0.993|0.986|1.001|1.365|
|Bias|1009|1.000|0.958|0.973|0.993|2.340|
|Bias|17389|1.032|1.021|0.969|0.951|1.294|
|Bias|32749|0.986|0.991|0.953|0.934|1.311|
|Bias, escape-first|1009|1.004|1.141|0.831|0.923|1.971|
|Bias, escape-first|17389|0.990|1.090|0.378|0.959|0.539|
|Bias, escape-first|32749|1.012|1.093|0.347|0.970|0.469|
|Tag bias|1009|1.032|1.068|0.963|1.002|2.315|
|Tag bias|17389|1.005|1.051|1.092|0.957|1.493|
|Tag bias|32749|1.011|1.101|1.032|0.970|1.413|
|Tag bias, escape-first|1009|1.000|1.010|0.910|0.944|2.152|
|Tag bias, escape-first|17389|1.003|1.099|1.123|0.919|1.537|
|Tag bias, escape-first|32749|1.005|1.067|1.035|0.944|1.408|
|Reverse bias, escape-first|1009|1.543|1.126|0.840|0.942|1.976|
|Reverse bias, escape-first|17389|1.623|1.090|0.386|0.956|0.539|
|Reverse bias, escape-first|32749|1.523|1.064|0.347|1.004|0.456|

First four metrics are paired candidate/current time ratios. The last
column compares directly with QuickJS-NG. Bias with escape-first reduced
large pair times, but all three add medians regressed and the shortest
pair still took almost twice the reference time. No change to the hole
encoding or raw NaN contract is justified by this screen.

### Borrow once, read individual numbers

Run release diagnostic-general arithmetic SEED COUNT 0 LAYOUT with no
switch and with --reader in the same binary. The latter tries direct_numbers
once before timing. The borrow prevents mutation. Packed and Mixed have no
escape roots for these inputs. Wide and columns with live escape roots
fall back to the checked reader. Nullish and chain retain their ordinary
loops. No precomputed projection, count reduction or sum_numbers is used.
The comparison excludes borrow setup and cannot predict isolated reads
between writes. Differences on Wide reflect control variation including
compiled code layout, not a new Wide access algorithm.

Use SEED = 928501 + 233*j for j=0..113. Repeat the six permutations
of point, reader and native QuickJS-NG 0.18.0 in reverse lexicographic
order, dropping the first cycle. Each Rust arm launches Wide, Packed and
Mixed in that order. Shared load. All four checksums agreed. Point and NG
are paired median reader time ratios. P95/P99 divide separate sorted
elapsed values at indices 102/106 by NG. Wins count faster pairs vs NG.
Cycles and peak RSS compare complete Rust processes to point, repeated
per process. NG performs additional work outside the four timed rows.

|Cells|Layout|Operation|Point|NG|P95 NG|P99 NG|Wins / 108|Cycles|RSS|
|---|---|---|---|---|---|---|---|---|---|
|1009|Wide|nullish|0.998|0.918|0.925|0.924|107|1.008|1.000|
|1009|Wide|add|1.000|0.545|0.548|0.538|108|1.008|1.000|
|1009|Wide|pair|1.000|0.785|0.775|0.773|108|1.008|1.000|
|1009|Wide|chain|1.211|1.652|1.657|1.768|0|1.008|1.000|
|1009|Packed|nullish|0.996|0.445|0.452|0.460|108|0.905|1.000|
|1009|Packed|add|0.296|0.368|0.368|0.370|108|0.905|1.000|
|1009|Packed|pair|0.250|0.589|0.581|0.580|108|0.905|1.000|
|1009|Packed|chain|0.733|1.273|1.333|1.331|0|0.905|1.000|
|1009|Mixed|nullish|0.968|0.445|0.448|0.458|108|0.910|0.998|
|1009|Mixed|add|0.331|0.368|0.368|0.393|108|0.910|0.998|
|1009|Mixed|pair|0.249|0.590|0.579|0.626|108|0.910|0.998|
|1009|Mixed|chain|0.776|1.307|1.325|1.520|0|0.910|0.998|
|17389|Wide|nullish|1.006|1.072|1.056|1.064|4|1.018|0.911|
|17389|Wide|add|1.017|0.217|0.214|0.212|108|1.018|0.911|
|17389|Wide|pair|0.923|0.220|0.218|0.221|108|1.018|0.911|
|17389|Wide|chain|1.048|2.518|2.390|2.346|0|1.018|0.911|
|17389|Packed|nullish|1.009|0.417|0.414|0.416|108|0.391|0.996|
|17389|Packed|add|0.078|0.112|0.112|0.110|108|0.391|0.996|
|17389|Packed|pair|0.111|0.158|0.156|0.157|108|0.391|0.996|
|17389|Packed|chain|0.767|1.997|1.943|1.946|0|0.391|0.996|
|17389|Mixed|nullish|1.010|0.418|0.408|0.418|108|0.410|0.993|
|17389|Mixed|add|0.085|0.112|0.110|0.110|108|0.410|0.993|
|17389|Mixed|pair|0.114|0.158|0.154|0.157|108|0.410|0.993|
|17389|Mixed|chain|0.767|2.161|2.051|2.045|0|0.410|0.993|
|32749|Wide|nullish|0.999|1.058|1.053|1.042|2|1.027|0.921|
|32749|Wide|add|0.999|0.198|0.201|0.200|108|1.027|0.921|
|32749|Wide|pair|1.000|0.194|0.197|0.190|108|1.027|0.921|
|32749|Wide|chain|1.048|1.303|1.247|1.216|0|1.027|0.921|
|32749|Packed|nullish|1.010|0.414|0.424|0.583|108|0.375|0.995|
|32749|Packed|add|0.076|0.102|0.104|0.147|108|0.375|0.995|
|32749|Packed|pair|0.100|0.140|0.145|0.192|108|0.375|0.995|
|32749|Packed|chain|0.848|1.178|1.153|1.097|0|0.375|0.995|
|32749|Mixed|nullish|1.009|0.415|0.424|0.397|108|0.390|0.993|
|32749|Mixed|add|0.080|0.102|0.104|0.100|108|0.390|0.993|
|32749|Mixed|pair|0.102|0.139|0.145|0.167|108|0.390|0.993|
|32749|Mixed|chain|0.852|1.220|1.197|1.274|0|0.390|0.993|

All twelve Packed and Mixed add and pair rows won 108/108 against NG.
All nine chain rows lost every pair. The other two losses by median were
Wide nullish at the two larger sizes. Keep dependent reduction separate
from projection when attributing range API gains.

### Ordered indexed accumulation

Run arithmetic SEED COUNT 0 LAYOUT --indexed against --reader in the
same release diagnostic-general binary and the native QuickJS-NG 0.18.0
reference. Repeat the preceding protocol with SEED = 1381013 + 233*j.
Both Rust modes try the same borrowed reader. Only chain changes algorithm.
The indexed path calls a general index projection once per element in
ascending order, in blocks of 32 and a scalar tail. No projection buffer,
reassociation or addition on misses. The remaining rows control for code
layout and run variation. Shared load. All checksums matched. Reader and NG
are paired median time ratios. P95 and P99 are separate elapsed ranks
102 and 106 relative to NG. Wins count faster pairs out of 108 vs NG.
Cycles and peak RSS compare whole indexed and reader processes.

|Cells|Layout|Operation|Reader|NG|P95 NG|P99 NG|Wins|Cycles|RSS|
|---|---|---|---|---|---|---|---|---|---|
|1009|Wide|nullish|1.003|0.922|0.993|1.105|103|0.997|1.001|
|1009|Wide|add|1.000|0.543|0.565|0.765|108|0.997|1.001|
|1009|Wide|pair|0.993|0.783|0.794|1.004|106|0.997|1.001|
|1009|Wide|chain|0.839|0.949|0.985|0.960|92|0.997|1.001|
|1009|Packed|nullish|1.006|0.450|0.480|0.554|108|1.001|1.001|
|1009|Packed|add|0.998|0.361|0.376|0.475|108|1.001|1.001|
|1009|Packed|pair|1.019|0.599|0.607|0.750|108|1.001|1.001|
|1009|Packed|chain|0.927|0.983|0.998|1.031|75|1.001|1.001|
|1009|Mixed|nullish|1.000|0.447|0.479|0.542|108|0.993|1.001|
|1009|Mixed|add|1.023|0.371|0.393|0.446|108|0.993|1.001|
|1009|Mixed|pair|1.004|0.589|0.618|0.680|108|0.993|1.001|
|1009|Mixed|chain|0.919|0.997|1.068|1.174|57|0.993|1.001|
|17389|Wide|nullish|0.995|1.059|1.057|1.049|3|0.621|1.001|
|17389|Wide|add|0.987|0.218|0.223|0.217|108|0.621|1.001|
|17389|Wide|pair|1.081|0.239|0.243|0.233|108|0.621|1.001|
|17389|Wide|chain|0.203|0.479|0.485|0.471|108|0.621|1.001|
|17389|Packed|nullish|0.986|0.411|0.411|0.407|108|0.849|1.006|
|17389|Packed|add|0.993|0.114|0.116|0.114|108|0.849|1.006|
|17389|Packed|pair|1.003|0.159|0.162|0.155|108|0.849|1.006|
|17389|Packed|chain|0.560|0.532|0.591|0.684|108|0.849|1.006|
|17389|Mixed|nullish|0.985|0.411|0.411|0.412|108|0.855|1.006|
|17389|Mixed|add|1.002|0.115|0.117|0.114|108|0.855|1.006|
|17389|Mixed|pair|1.002|0.159|0.161|0.155|108|0.855|1.006|
|17389|Mixed|chain|0.551|0.522|0.569|0.627|108|0.855|1.006|
|32749|Wide|nullish|1.000|1.061|1.058|1.058|1|0.830|1.001|
|32749|Wide|add|1.000|0.198|0.196|0.195|108|0.830|1.001|
|32749|Wide|pair|0.997|0.195|0.195|0.194|108|0.830|1.001|
|32749|Wide|chain|0.690|0.829|0.857|0.879|108|0.830|1.001|
|32749|Packed|nullish|0.986|0.410|0.411|0.414|108|0.969|1.001|
|32749|Packed|add|0.993|0.102|0.101|0.105|108|0.969|1.001|
|32749|Packed|pair|1.003|0.140|0.140|0.140|108|0.969|1.001|
|32749|Packed|chain|0.943|0.908|0.917|0.919|103|0.969|1.001|
|32749|Mixed|nullish|0.985|0.409|0.409|0.412|108|0.963|1.001|
|32749|Mixed|add|1.001|0.103|0.102|0.104|108|0.963|1.001|
|32749|Mixed|pair|1.002|0.140|0.141|0.141|108|0.963|1.001|
|32749|Mixed|chain|0.943|0.904|0.924|0.973|104|0.963|1.001|

### Wide nullish count block width

Run release diagnostic-general arithmetic SEED COUNT 0 LAYOUT --column
for both Rust builds and SEED COUNT 0 for native QuickJS-NG 0.18.0.
Same rotation and layouts as the borrowed-reader comparison above, with
SEED = 740171 + 233*j and arms previous, revised, NG. Shared load.
All timed checksums agreed. Only Wide range counting changed, from 16
to 32 cells per block. Integer flags sum in u8 before widening. Packed
and Mixed keep their contiguous scan. Unchanged operations are controls.
Point and --indexed loops remain separate. This result does not establish
a speedup for an individual nullish_at call.

Old and NG are median paired elapsed ratios. P95 and P99 compare
separate sorted times at indices 102 and 106 against NG. Wins count
faster pairs out of 108 against NG. Process cycles and peak RSS compare
the two Rust builds and repeat across the four rows in a process.

|Cells|Layout|Operation|Old|NG|P95 NG|P99 NG|Wins|Cycles|RSS|
|---|---|---|---|---|---|---|---|---|---|
|1009|Wide|nullish|0.808|0.300|0.304|0.312|108|0.994|1.000|
|1009|Wide|add|1.000|0.556|0.544|0.732|108|0.994|1.000|
|1009|Wide|pair|1.000|0.786|0.796|0.827|106|0.994|1.000|
|1009|Wide|chain|1.001|0.925|0.923|0.710|108|0.994|1.000|
|1009|Packed|nullish|1.000|0.437|0.420|0.298|108|0.997|1.000|
|1009|Packed|add|0.999|0.371|0.356|0.386|108|0.997|1.000|
|1009|Packed|pair|1.003|0.591|0.581|0.456|108|0.997|1.000|
|1009|Packed|chain|0.998|0.980|0.975|0.821|74|0.997|1.000|
|1009|Mixed|nullish|1.000|0.437|0.430|0.299|108|0.991|1.000|
|1009|Mixed|add|0.998|0.370|0.356|0.319|108|0.991|1.000|
|1009|Mixed|pair|1.003|0.591|0.597|0.455|108|0.991|1.000|
|1009|Mixed|chain|1.003|0.966|0.964|0.735|86|0.991|1.000|
|17389|Wide|nullish|0.831|0.345|0.336|0.335|108|0.999|1.000|
|17389|Wide|add|0.987|0.216|0.221|0.227|108|0.999|1.000|
|17389|Wide|pair|1.085|0.239|0.238|0.236|108|0.999|1.000|
|17389|Wide|chain|1.017|0.483|0.496|0.496|108|0.999|1.000|
|17389|Packed|nullish|0.990|0.412|0.402|0.400|108|0.998|1.004|
|17389|Packed|add|1.000|0.114|0.115|0.118|108|0.998|1.004|
|17389|Packed|pair|1.002|0.158|0.154|0.154|108|0.998|1.004|
|17389|Packed|chain|1.004|0.510|0.566|0.636|108|0.998|1.004|
|17389|Mixed|nullish|0.990|0.412|0.402|0.407|108|0.994|1.004|
|17389|Mixed|add|1.000|0.114|0.116|0.123|108|0.994|1.004|
|17389|Mixed|pair|1.002|0.158|0.154|0.167|108|0.994|1.004|
|17389|Mixed|chain|0.960|0.514|0.559|0.573|108|0.994|1.004|
|32749|Wide|nullish|0.821|0.348|0.346|0.322|108|0.990|1.000|
|32749|Wide|add|1.000|0.197|0.196|0.172|108|0.990|1.000|
|32749|Wide|pair|1.000|0.194|0.194|0.203|108|0.990|1.000|
|32749|Wide|chain|0.989|0.827|0.883|0.782|107|0.990|1.000|
|32749|Packed|nullish|0.990|0.410|0.420|0.433|108|1.012|1.000|
|32749|Packed|add|1.000|0.103|0.103|0.101|108|1.012|1.000|
|32749|Packed|pair|1.002|0.139|0.140|0.131|108|1.012|1.000|
|32749|Packed|chain|1.010|0.904|0.910|0.806|103|1.012|1.000|
|32749|Mixed|nullish|0.990|0.410|0.415|0.564|108|1.002|1.000|
|32749|Mixed|add|1.000|0.103|0.105|0.134|108|1.002|1.000|
|32749|Mixed|pair|1.002|0.139|0.140|0.189|108|1.002|1.000|
|32749|Mixed|chain|1.005|0.901|0.914|0.852|101|1.002|1.000|

The 32-cell build won all 36 median and elapsed percentile comparisons
against NG, but only 34 rows won at least 98 pairs. The two exceptions
were Packed and Mixed chain at 1009 cells. This is a range API result,
not a replacement for the checked point measurements.

A separate 17389-cell Wide check ran the six permutations in forward
order with seed 1740171 + 233*j and the same warmup. Count time was
0.832 of the 16-cell build. Unchanged pair time was 1.086, exceeding
1.03 in 105/108 pairs. A 64-cell alternative also measured 1.085
(104/108 above 1.03). The regression is repeatable for these binaries.
The cause is unresolved. Do not infer a direct slowdown of the addition
operation from this change to a different function.

### Launch controls for the Wide pair discrepancy

The Wide vector pair loop had identical instructions and relative addresses
in both binaries. Repeat the forward 17389-cell check above with byte-identical
copies of both binaries in sibling directories whose names have the same
length. Repeat again assigning the previous directory name to the revised
executable and vice versa under a common parent. Keep the file name, argument
order, seeds and 108 retained pairs fixed. All checksums and executable
digests matched the original run.

|Launch condition|Count revised/old|Pair revised/old|Pair over 1.03|
|---|---|---|---|
|Original|0.832|1.086|105|
|Equal length|0.825|1.000|4|
|Exchanged directory names|0.837|0.922|2|

The apparent pair regression reversed with the launch condition. The
counter improvement persisted. This isolates launch sensitivity but does
not identify a particular allocator, alignment or cache effect. Match
launch path lengths and cross over names before attributing a regression
to code in an unchanged loop.

### Shared shapes and private dictionaries on one build

Release diagnostic-general, FIELD_GLOBAL_LIMITS=1, ordinary checked heaps,
--split-delete, no prebuilt scan or held write sessions. A separate NG
launch supplies the atom base. Use 82131 + 373*j for j=0..113, dropping
the first six rounds. Rotate NG, dictionary Wide/Packed/Mixed and shared
shapes Wide/Packed/Mixed by j positions, reversing odd rounds. Alternate
equal-length executable paths every seven rounds. Shared load. All six
checksums matched at each width and stride. Rows are native component
comparisons against QuickJS-NG 0.18.0. The C scan reads an atom token
directly. Rust validates the key against its heap and fetches the token.
Both digest 32 passes over unchanged fields. Timings include these
different contracts. Do not interpret scan ratios as lookup ratios.

Median of 34 paired median ratios per phase. Wins count ratios below
one. Stable counts also require at least 98 of 108 pairs faster. Tail
counts compare elapsed ranks 102 and 106. Cycles and peak RSS are
whole-process paired ratios, including setup and verification.

|Storage|Phase|Median|Wins|Stable|P95 wins|P99 wins|Worst width/stride|Worst ratio|
|---|---|---:|---:|---:|---:|---:|---|---:|
|Dictionary/Wide|build|0.946|20|8|14|16|1/7919|3.900|
|Dictionary/Wide|first|0.777|28|17|27|25|17/7919|1.217|
|Dictionary/Wide|second|0.800|29|13|21|19|17/7919|1.082|
|Dictionary/Wide|later|0.478|34|34|34|34|3001/7919|0.815|
|Dictionary/Wide|scan|2.235|0|0|0|0|1/1|2.529|
|Dictionary/Wide|read|0.964|20|10|25|19|3001/7919|1.782|
|Dictionary/Packed|build|0.951|19|11|14|15|1/7919|6.273|
|Dictionary/Packed|first|0.798|27|17|26|23|17/7919|1.227|
|Dictionary/Packed|second|0.821|23|14|22|19|17/7919|1.091|
|Dictionary/Packed|later|0.497|33|32|34|34|3001/7919|1.017|
|Dictionary/Packed|scan|2.217|0|0|0|0|17/1|2.814|
|Dictionary/Packed|read|1.035|12|1|20|22|3001/1|1.746|
|Dictionary/Mixed|build|0.974|18|11|15|16|1/7919|6.182|
|Dictionary/Mixed|first|0.772|26|17|25|22|17/7919|1.250|
|Dictionary/Mixed|second|0.818|23|13|19|18|17/1|1.087|
|Dictionary/Mixed|later|0.503|34|32|34|34|3001/7919|0.976|
|Dictionary/Mixed|scan|2.222|0|0|0|0|17/7919|2.813|
|Dictionary/Mixed|read|1.038|12|1|17|17|3001/7919|1.719|
|Shape/Wide|build|2.026|0|0|0|0|1/7919|16.136|
|Shape/Wide|first|2.507|9|7|8|8|3001/1|10.019|
|Shape/Wide|second|2.748|10|9|11|12|4096/1|8.041|
|Shape/Wide|later|1.798|0|0|0|0|3001/1|17.170|
|Shape/Wide|scan|1.699|0|0|0|0|1/7919|2.925|
|Shape/Wide|read|1.020|15|4|22|21|5/7919|1.302|
|Shape/Packed|build|1.814|0|0|0|0|1/7919|9.348|
|Shape/Packed|first|2.534|9|7|7|13|3001/1|9.955|
|Shape/Packed|second|2.716|10|8|10|12|4096/1|7.898|
|Shape/Packed|later|1.817|0|0|0|0|3001/1|18.042|
|Shape/Packed|scan|1.784|0|0|0|0|1/7919|3.265|
|Shape/Packed|read|1.122|7|5|9|15|13/7919|1.321|
|Shape/Mixed|build|1.755|0|0|0|0|1/7919|9.900|
|Shape/Mixed|first|2.575|9|6|9|8|3001/1|9.576|
|Shape/Mixed|second|2.762|10|8|10|9|4096/1|8.019|
|Shape/Mixed|later|1.817|0|0|0|0|3001/1|17.989|
|Shape/Mixed|scan|1.876|0|0|0|0|1/1|3.270|
|Shape/Mixed|read|1.121|7|6|9|18|5/7919|1.304|

|Storage|Cycles|Peak RSS|Peak commit|
|---|---:|---:|---:|
|Dictionary/Wide|0.982|0.807|0.832|
|Dictionary/Packed|0.937|0.726|0.693|
|Dictionary/Mixed|0.938|0.725|0.689|
|Shape/Wide|1.825|2.627|3.023|
|Shape/Packed|1.846|2.546|2.933|
|Shape/Mixed|1.860|2.546|2.924|

### Shared transitions and interleaved dictionary links

The earlier object matrix remains a separate measurement. Here each
layout has its own serial run with five arms in this initial order
(QuickJS-NG 0.18.0, prior Shape, revised Shape, prior Dictionary,
revised Dictionary). Use Release with `diagnostic-general`, the ordinary
checked atom heap, `FIELD_GLOBAL_LIMITS=1` and `--split-delete`. Keep the
same atom base from a separate reference launch. Use seed
`82131 + 373*j` for rounds 0 through 105. Drop the first six rounds.
Start with arm `j mod 5` and reverse direction every five rounds.
Alternate equal-length executable paths. Validate all six digests
before counting a round. Each case covers a batch of receivers. The
scan includes 32 passes with checked atom resolution in Rust and a
stored token in C. The drivers and the token handling are unchanged.

Shared shapes keep the first layout of each width in a dense directory.
Alternate orders use open addressing and exact key comparison on digest
ties. Single transitions remember the changed position. The layout
store and receiver arena can be borrowed separately through publication.
An interior deletion still preserves the previous key slice and index.
Private dictionaries keep a predecessor and a two-step successor per
field. A pair of cursors follows alternating links in insertion order.
The extra cursor position costs one additional slot number per receiver.

Ratios below one favor the revision. Prior means the same storage type
before these changes. Each phase contains 102 width, stride and layout
combinations. Each ratio is the median of per-case paired medians.
The six-phase total adds times within the same round before comparison.
It excludes the extra digests between phases. The all row counts phases
separately. Repeat wins require at least 91 of 100 pairs faster than NG.
All results are shared-load diagnostics.

|Store|Phase|Revision / prior|Faster than prior|Revision / NG|Prior wins vs NG|Revised wins vs NG|Repeat wins vs NG|
|---|---|---:|---:|---:|---:|---:|---:|
|Shape|all|0.659|502/612|1.238|85|208|159|
|Shape|build|0.593|100/102|1.061|0|45|30|
|Shape|first|0.524|102/102|1.383|28|37|34|
|Shape|second|0.490|102/102|1.398|28|37|30|
|Shape|later|0.499|102/102|0.940|0|61|50|
|Shape|scan|0.996|63/102|1.771|0|0|0|
|Shape|read|1.080|33/102|1.165|29|28|15|
|Shape|total|0.558|102/102|0.992|0|54|45|
|Dictionary|all|1.000|243/612|0.928|358|366|245|
|Dictionary|build|0.987|59/102|0.842|67|67|50|
|Dictionary|first|1.000|24/102|0.724|78|82|54|
|Dictionary|second|1.000|6/102|0.858|70|68|38|
|Dictionary|later|1.015|19/102|0.499|100|100|94|
|Dictionary|scan|0.918|72/102|1.961|0|0|0|
|Dictionary|read|0.999|63/102|1.015|43|49|9|
|Dictionary|total|0.988|60/102|0.565|78|87|83|

The matrix sum gives each case its measured batch time, so a long phase
contributes more than a short one. Each entry below compares paired
sums across the 34 cases in a single layout. CPU cycles and peak RSS
cover the entire child process, including preparation and checks.
The last column excludes rounds in which a compiler was observed at
any arm launch. This subset is a sensitivity check. No round is excluded
from the main table.

|Store|Layout|Sum / prior|Sum / NG|Cycles / prior|Peak RSS / prior|Rounds without detected builds|Subset sum / prior|
|---|---|---:|---:|---:|---:|---:|---:|
|Shape|wide|0.659|1.226|0.703|0.992|43|0.658|
|Shape|packed|0.677|1.273|0.721|0.990|100|0.677|
|Shape|mixed|0.679|1.285|0.721|0.991|100|0.679|
|Dictionary|wide|0.847|0.808|0.864|1.001|43|0.844|
|Dictionary|packed|0.914|0.820|0.924|0.999|100|0.914|
|Dictionary|mixed|0.912|0.821|0.927|1.000|100|0.912|

The historical layout contract still makes repeated interior deletions
expensive on wide shared objects. The private store avoids retaining
those layouts. Converting an existing receiver at its first interior
deletion was screened separately on Wide. Rebuilding a private index and
copying live entries made the first deletion costly. Direct private
construction took less total time in all 34 cases in that eight-round
screen. The median ratio of automatic migration to direct private
construction was 1.355. Storage selection remains explicit.

Dictionary scans improved overall but some short rows and individual
updates regressed. The measured retained capacity per receiver increased
by eight bytes for private dictionaries on this target. Shared layouts
increased by a median of 97 bytes per receiver. Shared Packed and Mixed
random reads both had a median time ratio of 1.097 against their prior versions.
A candidate that sliced the layout keys when borrowing a receiver
recovered much of the Packed read cost in a short screen but increased
scan time and the Packed batch sum. The current representation keeps
the descriptor borrow. Narrow timing differences and shared-load tails
need independent confirmation.

## Flexible receivers

The `flexible` probe uses the same field driver, operands, handle checks,
clock boundaries and six ordered digests as `field_mutation` and
`dictionary`. It models own data fields with non-index atom and symbol keys.
It does not implement JavaScript property descriptors or prototype lookup.
The stable-prefix and private dictionary stores remain separate controls.

Set `FIELD_INLINE` **at build time** to 0, 1, 2 or 4. The receiver stores that
many actual layout cells locally before spilling. The zero variant keeps a
vector for every nonempty receiver and is the control for this comparison.
Changing the setting recompiles the probe. Preserve distinct binaries for
each capacity. The number of edits held locally is a separate policy.

```sh
FIELD_INLINE=4 cargo build --locked --offline --release -p foundation-probe \
  --features diagnostic-general --bin flexible --bin field_mutation --bin dictionary
python -B ../tools/differential.py --suite field-mutation --layout all \
  --dictionary --flexible --bin-dir "$BIN" --reference-dir "$REFERENCE"
python -B ../tools/property_samples.py --bin-dir "$BIN" --reference-dir "$REFERENCE" \
  --mode split-delete --seed 1943079 --rounds 24 --layout wide \
  --global-limits --flexible --flexible-scan linear --output "$OUT/flexible.csv"
```

Omit `--flexible` and `--flexible-scan` for the original shared store.
Repeat with `packed` and `mixed`, and with a separate scatter-miss sample.
The sampler rotates three arms per run. Preserve the raw results and
executable hashes. Use a separate output file for each combination.

Direct scans use the ordinary checked iterator. Linear scans include
one pass over the receiver arena to compact gaps in the order logs and
rebuild the inverse ranks, followed by 32 ordered passes. No value or
resolved atom is cached. Every visit still resolves a checked atom in
Rust. The C control reads the token it already stores. Interpret scan
numbers as end-to-end field workload costs, not isolated slot bandwidth.

The split workload times construction after receiver creation, two
individual edits, 511 further edits, scans and reads. There are 32 to
128 receivers per width. The default edit sequence reinserts the same
names. It exercises reordering and does not measure a stream of entirely
new keys. The C control has its own private shape before timing. Its
retained byte count cannot identify an automatic transition threshold.
Compare per-receiver retained capacities separately from process peak
resident memory, which includes the diagnostic runtime and input data.

### Paired diagnostic results

These are shared-load measurements, not an acceptance verdict. Each layout
ran 100 measured rounds after six warmups, with 34 width and stride pairs
per round. The initial seed was 1943079, advancing by 373 each round,
including warmups. The run used ordinary release builds with
`diagnostic-general`, common global limits, the checked atom heap and a
single CPU affinity. A serial rotation compared the prior shared and
dictionary stores, QuickJS-NG 0.18.0 and all four inline capacities. The
four candidates used the timed linear scan. The controls used their ordinary
scans. The shared store retained immutable layout history. The private
dictionary did not. No layout was chosen based on the result of a case.

| Layout | Shared ms | Dictionary ms | QuickJS-NG ms | Flexible N=4 ms | Flexible / shared | Flexible / QuickJS-NG | Flexible / N=0 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Wide | 152.45 | 99.36 | 122.21 | 109.38 | 0.711 | 0.893 | 0.950 |
| Packed | 154.93 | 97.96 | 119.94 | 112.30 | 0.731 | 0.942 | 0.951 |
| Mixed | 156.07 | 97.46 | 117.69 | 111.06 | 0.720 | 0.942 | 0.952 |

Times are medians of the sum of the six phases over all 34 cases.
Ratios are medians of paired sums. Concurrent compiler processes were
observed. The subsets without a compiler at sampled process starts had
23, 25 and 48 rounds respectively. Their paired ratios to QuickJS-NG
were 0.903, 0.947 and 0.943. Sampling cannot establish exclusive access.
The Mixed batch P99 for N=4 reached 325.62 ms versus 257.89 ms for the
shared control and 194.94 ms for QuickJS-NG. Recheck tails in isolation.

| Median peak process working set (MiB) | Shared | Dictionary | QuickJS-NG | Flexible N=4 |
| --- | ---: | ---: | ---: | ---: |
| Wide | 32.21 | 9.95 | 12.30 | 8.70 |
| Packed | 31.34 | 8.95 | 12.30 | 7.59 |
| Mixed | 31.35 | 8.95 | 12.30 | 7.68 |

Across 102 cases, N=4 had lower median paired total time in 84 against
the shared control, 84 against QuickJS-NG and 17 against the dictionary.
Relative to QuickJS-NG, construction led in 81 cases, first edit in 67,
second edit in 54, later edits in 90, scan in zero and reads in 18.
Relative to the prior shared store, the median case scan ratio was 1.166
and the read ratio was 1.001. The new store is not a universally faster
replacement for either control.

Among widths 1 through 4 the median construction ratio for N=4 against
N=0 was 0.185, but the median six-phase ratio was 0.987. For one field,
a Wide receiver retained 130 bytes at N=4 versus 98 bytes at N=2.
The 3001-field batch of later edits went from 8.514 ms to 0.686 ms,
with a 0.584 ms QuickJS-NG reference. At 4096 fields these medians
were 10.323, 0.807 and 0.781 ms. The corresponding Rust retained
capacities fell from 723351 to 68070 bytes and 865453 to 79591 bytes
per receiver. These are medians across layouts and strides.

A separate 12-round comparison used identical N=4 executables for
both scan policies. Counting the order compaction, the median case scan
ratios to the direct iterator were 0.796, 0.820 and 0.799 in Wide, Packed
and Mixed. All 102 cases had a lower median scan time after compaction.
This improves repeated traversal within the flexible store. It does
not eliminate the gap to the other stores.

### Workload sensitivity

A separate 20-round scatter-miss series used independent queries and
25% missing names. N=4 took 0.738, 0.747 and 0.749 of the prior shared
batch time for Wide, Packed and Mixed. The corresponding ratios to
QuickJS-NG were 0.929, 0.955 and 0.964. Random reads in isolation had a
median case ratio of 1.197 to QuickJS-NG. These rounds overlapped other
compiler processes.

A second diagnostic changed both native drivers to delete the oldest
key and append a previously unused key on each edit. For width n and
stride s, assign atom numbers (i * s) modulo 16384 for positions 0
through n + 512. Build the first n positions, then replace position t
with position n + t for t from 0 through 512. Read from the final window
starting at position 513. Preserve all six digests, the same row counts
and the scan preparation charge. This is separate from the unmodified
QuickJS-NG driver results.

In 20 shared-load rounds per layout, the N=4 batch ratios were
0.866, 0.839 and 0.824 to the shared control and 0.986, 1.011 and
1.014 to QuickJS-NG. Only 24 of 102 case totals beat the prior shared
store despite the lower batch sums. A few wide cases carry substantial
weight. First and second replacements were 4.627 and 3.839 times the
QuickJS-NG time at the median case. The cost to allocate a private
suffix is visible here. Two additional screens tried a short private
name list and a spare slot with larger initial reservations. Neither
consistently improved both the aggregate and lookups. Keep private
dictionaries available for frequent name changes.

### Private suffix allocation and lookup

The first two live private names fit in the edit overlay, alongside one
free cell index. An empty receiver still has no private allocation.
A third private name promotes the list to a table. Buckets hold one-based
entry indices, so growing the entry vector alone preserves the existing
probe result. Growing the bucket array or removing order gaps still
requires reindexing. A failed write cannot publish a key or consume a
free slot. Capacity reserved before the error can remain available.

With four inline values and the fresh-name sequence above, the first
replacement at widths of two or more requested one metadata allocation
per receiver instead of four. The second requested zero instead of one.
Both skipped table construction. Later edits across 10,746 receivers
required 627,408 table initializations or rebuilds, down from 1,050,534.
These are instrumented path counts from one seed per layout. They exclude
value growth, numeric escapes and the storage for extra free indices.
Deleting the only field clears a receiver and follows a separate path.

For repeated lookups, a borrowed field view resolves the representation
once and keeps the private names and buckets as slices. Scans fetch two
positions together, then decode and visit them one at a time. A failing
visitor still stops before the next value is decoded. All comparisons
use full key identity. An empty bucket maps to an out-of-range index
rejected by the same slice check as a key outside a visible prefix.

#### Isolating the cost of lookups

Separate diagnostics compared the original checked scan against a
fixture-only reconstruction of sequential atom tokens. A second
diagnostic precomputed cell positions for the original query stream.
Both replayed the same checksums. Preparation of the synthetic input was
excluded, so neither timing is a substitute for a checked implementation.
Across layouts the median paired scan ratio was 0.691–0.698 and the
prelocated read ratio was 0.398–0.408 in nine shared-load samples. These
controls isolate the cost of resolving names and finding positions.
They do not establish an exact breakdown of CPU cycles.

The instrumented scan encountered complete indexed orders, empty
move lists or lists covering the entire prefix. None of the 306
inputs tested a nonempty partial exclusion list in the scan loop.
Removing a membership check on that path would not explain these
results. The read driver borrowed one view per receiver, so repeatedly
validating a receiver handle was also not on the measured path.

The same-name sequence probed the shared prefix 5,895,168 times.
After repeated fresh-name edits, the prefix was empty for 5,305,344
of those queries. A first attempt to borrow only the private index
improved fresh-name reads but slowed all 102 same-name read cases
at their median. The field view now also binds the visible prefix
once, reusing its bounds and the shared index for each query.

The optimized fresh-name diagnostic took 0.688–0.789 of checked scan
time with synthetic tokens and 0.404–0.412 of checked read time with
prelocated slots. Both ranges are medians of nine paired observations
per layout. The C reference reads an existing atom token. The measured
Rust scan resolves the name on every visit. Retaining key validation
leaves an important difference in work even with identical outputs.

#### Retained capacity

An independent replay measured retained bytes immediately after each
of the first two fresh-name edits as well as after all 513 edits.
In the 96 cases with two or more fields, the first two measurements
fell by 28 and 44 bytes per receiver respectively. After all edits,
90 cases retained four bytes more and six retained 44 bytes less.
The six one-field cases were unchanged. The estimate includes shared
storage divided by the number of receivers and rounded up. It is
distinct from whole-process peak working set.

#### Checked comparison

All three executables ran serially on the same logical CPU. The order
rotated and reversed. Each process replayed 17 widths with two key
sequences. Each layout used four inline value slots. Both Rust snapshots
used the release profile with `diagnostic-general`. The C reference
used QuickJS-NG 0.18.0. Each layout ran 100 measured rounds after six
warmups for each replacement sequence, and 30 after one warmup for
independent queries with 25% misses. All six digests matched across
the three executables for all 23,460 measured inputs.

Times are median milliseconds for the sum of the six phases over all
34 cases. This includes preparation for 32 scan passes. The last three
columns give median process peak working set in MiB, including the
driver and inputs. Other processes shared the machine.

| Sequence | Layout | Before | Current | NG | Before MiB | Current MiB | NG MiB |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Fresh | Wide | 132.15 | 126.07 | 134.14 | 9.05 | 9.08 | 12.40 |
| Fresh | Packed | 139.40 | 132.46 | 137.84 | 8.21 | 8.19 | 12.40 |
| Fresh | Mixed | 130.92 | 123.11 | 128.62 | 8.21 | 8.20 | 12.40 |
| Same | Wide | 120.54 | 116.38 | 133.99 | 8.71 | 8.72 | 12.40 |
| Same | Packed | 118.63 | 108.63 | 124.77 | 7.57 | 7.57 | 12.40 |
| Same | Mixed | 127.87 | 119.35 | 134.78 | 7.63 | 7.63 | 12.40 |
| 25% misses | Wide | 123.79 | 118.42 | 130.96 | 8.92 | 8.93 | 12.54 |
| 25% misses | Packed | 123.58 | 113.02 | 122.61 | 7.86 | 7.86 | 12.55 |
| 25% misses | Mixed | 129.24 | 120.94 | 136.58 | 7.85 | 7.86 | 12.55 |

Case ratios below give every width, stride and layout equal weight.
A ratio is the median of the 102 per-case medians of paired times.
Wins require a ratio below one for the individual case. They do not
imply statistical significance.

| Sequence | Phase | Current / before | Wins vs before | Current / NG | Wins vs NG |
| --- | --- | ---: | ---: | ---: | ---: |
| Fresh | Build | 0.985 | 60 | 0.681 | 77 |
| Fresh | First | 0.371 | 99 | 2.093 | 7 |
| Fresh | Second | 0.176 | 98 | 0.651 | 54 |
| Fresh | Later | 0.999 | 54 | 0.869 | 72 |
| Fresh | Scan | 0.977 | 65 | 2.272 | 0 |
| Fresh | Read | 0.885 | 99 | 1.067 | 24 |
| Fresh | Total | 0.972 | 86 | 0.919 | 69 |
| Same | Build | 1.000 | 44 | 0.709 | 78 |
| Same | First | 1.000 | 14 | 0.490 | 66 |
| Same | Second | 0.971 | 59 | 0.635 | 56 |
| Same | Later | 0.974 | 92 | 0.785 | 91 |
| Same | Scan | 0.920 | 86 | 1.863 | 0 |
| Same | Read | 0.924 | 96 | 1.118 | 23 |
| Same | Total | 0.963 | 95 | 0.841 | 90 |
| 25% misses | Build | 0.989 | 67 | 0.746 | 72 |
| 25% misses | First | 1.000 | 38 | 0.469 | 71 |
| 25% misses | Second | 0.970 | 74 | 0.591 | 58 |
| 25% misses | Later | 0.966 | 94 | 0.794 | 90 |
| 25% misses | Scan | 0.922 | 88 | 1.866 | 0 |
| 25% misses | Read | 0.999 | 54 | 1.230 | 31 |
| 25% misses | Total | 0.960 | 96 | 0.860 | 89 |

The two biggest changes were in the first two fresh-name edits.
The median case time for the later 511 edits barely changed despite
fewer index rebuilds. The scan remained slower than QuickJS-NG in every
fresh-name case. The highest first-edit ratio was 7.25 at eight fields
in Packed with stride 7919. At one field, deleting the final name
does not use the new overlay.

For fresh names the 99th percentile of total batch milliseconds rose
from 188.97 to 201.38 in Wide, 181.22 to 182.35 in Packed and 155.41 to
167.84 in Mixed. These are nearest-rank percentiles. Compiler activity
was detected in 181 of the 300 rounds. In the other 119 rounds, the
paired total ratios to the original ranged from 0.947 to 0.963 across
layouts. Launch-time sampling does not establish exclusive access.
There is no demonstrated improvement in tail latency.

Compiler activity overlapped all 300 same-name rounds and 89 of the
90 scattered-query rounds. Same-name reads recovered to a median case
ratio of 0.924 to the original. Scattered reads were effectively flat
at 0.999. The gains in aggregate time do not extend to every operation
or every case. No VM or language-level speedup is implied.

## Native power measurements

Build the same `benchmarks/types/powers.rs` against both versions with
`cargo build --release --offline --locked -p foundation-probe --features diagnostic-general --bin powers`
from this workspace. Snapshot each executable before building the next one.
The comparison uses materialized inputs and no parser, bytecode, or VM.
For the Windows reference, compile `benchmarks/reference/powers.c` with MSVC
`/O2 /MD /std:c11 /experimental:c11atomics /DNDEBUG /DWIN32_LEAN_AND_MEAN`.
Use QuickJS-NG 0.18.0 as the include directory and compile its `dtoa.c`,
`libregexp.c`, and `libunicode.c` alongside the driver. Link with
`ws2_32.lib bcrypt.lib advapi32.lib user32.lib`. The driver includes
`quickjs.c` directly to access `js_bigint_pow` and `js_math_pow`.
Do not compile a second copy of that translation unit.

Run `python ../tools/power_pairs.py BEFORE CURRENT NG --rounds 24` with the
three executable paths. Each pair uses a shuffled case and process order,
then its reverse. Each case starts with three untimed calls. Report the
median of the per-round ratios for each case and the median across cases.
A ratio below one favors the numerator. Keep the per-engine medians as
separate values. Batch percentiles describe variability between batches.

The default `owned` comparison includes construction and release of each
BigInt result. QuickJS-NG retains its own allocator and a live context.
For storage diagnostics, repeat with `--mode pool` (two spares),
`--mode direct` (one reusable destination, no spares), or
`--mode destination` (one destination and two spares). The spare budget
is 1,024 words. These modes change Rust ownership only. Their reference is
the same native QuickJS-NG result lifetime. The retained column measures
Rust result and pool capacities after each batch. It excludes stack space,
inputs, allocator overhead and internal engine caches. A zero for the C
driver means that it relinquished the result.

To compare the host block allocator with ordinary owned results, pass
`--mode blocks`. Only the candidate uses the block policy. Both other
executables receive `owned`. All three release each result inside the
timing loop. The candidate clears its idle bins before each BigInt input
and warms them with the same three untimed calls. Its retained column
includes the idle allocation headers but excludes the fixed bin pointers.
The `owned` mode still calls the original allocator in both Rust builds.

The driver checks the reported result of each BigInt batch against Python
integer exponentiation.
Number rows record binary64 results, with NaNs grouped and signed zeros
distinct. Compare these separately from BigInt. Native math libraries can
disagree near underflow and for very large exponents near a base of one.

### Power results

Ordinary release, `diagnostic-general`, x86-64 Windows, rustc 1.95.0,
QuickJS-NG 0.18.0, baseline `380e096`. Each matrix has 24 rounds with
alternating order. The runs were serial and pinned to one logical processor.
No compiler process was detected at the recorded round boundaries.
A win counts a case whose paired median time ratio is below one.
Small differences around one are inconclusive.

| Type and ownership | Cases | Current / previous | Wins vs previous | Current / NG | Wins vs NG |
| --- | ---: | ---: | ---: | ---: | ---: |
| BigInt owned | 32 | 0.863 | 28 | 0.722 | 24 |
| BigInt pooled | 32 | 0.759 | 27 | 0.493 | 32 |
| BigInt destination with spares | 32 | 0.766 | 24 | 0.457 | 30 |
| BigInt destination without spares | 32 | 0.830 | 29 | 0.482 | 25 |
| Number | 26 | 1.005 | 6 | 0.868 | 19 |

For the owned BigInt comparison, the remaining cases at or above the
reference are shown below. Ratios are medians of paired ratios, so their
direction can differ from the ratio of the separate time medians.

| Expression | Previous ns | Current ns | NG ns | Current / NG | Faster rounds vs NG |
| --- | ---: | ---: | ---: | ---: | ---: |
| 37^43 | 343.3 | 330.6 | 179.8 | 1.839 | 0/24 |
| (2^128 + 19)^3 | 187.1 | 197.0 | 109.0 | 1.810 | 0/24 |
| (2^96 - 1)^2 | 82.9 | 79.8 | 45.9 | 1.760 | 0/24 |
| 13^255 | 833.7 | 724.2 | 532.5 | 1.353 | 0/24 |
| 4^1400 | 168.9 | 168.3 | 139.2 | 1.234 | 0/24 |
| 97^127 | 756.8 | 666.3 | 616.4 | 1.098 | 1/24 |
| (-13)^255 | 827.9 | 714.2 | 671.1 | 1.065 | 2/24 |
| (2^512 - 1)^2 | 279.9 | 229.0 | 229.5 | 1.012 | 11/24 |

The 129-bit cube regressed by 5.0% for owned results. Both destination
modes regressed by 10–13% on 4^1400, about 2 ns. Repeating the same
pool across operations changes the costs significantly. In the pooled
comparison, 31 cases beat the reference in every round and one won 23/24.
The Number operator was unchanged. The slower Number rows were positive
and negative one to infinity, 13^256, (-13)^255, 3^(-5), 3.75^(-0.125)
and 10^pi. Three Number results differed from NG after treating all
NaNs as equivalent. At 2^(-1075), ties-to-even gives zero and NG returned
the smallest positive subnormal. For the binary64 predecessor of one raised
to positive and negative 10^18, NG differed by 49 and 32 ulps respectively
from the high-precision results. Both Rust builds returned the rounded
reference in all three cases.

### Isolating the cost of consecutive squares

For BigInt 13^256 the input word counts for the eight squares are
1, 1, 1, 1, 2, 4, 8 and 15. The first four results fit inline. The exact
budget remains 390 work units and 30 output words. In a separate 18-round
comparison, the baseline owned path took 534.7 ns, replacing the multiply
with symmetric paired-limb squaring took 459.2 ns, and using two heap-only
work buffers took 623.8 ns. Two alternating banks with 128 inline bytes
each took 229.3 ns. The final version took 230.0 ns. Writing directly into
a destination without spares reduced the median from 260.5 to 183.1 ns.
With two spares the incremental benefit was smaller, 195.2 to 185.2 ns.
The small two-digit square also reduced the median of paired-width times
in a separate sweep of 15 input widths from 65 to 128 bits. None of the
algorithms inspect a particular base or exponent from the benchmark.

| 13^256 | Matrix median ns | Isolated median ns | Isolated P99 ns |
| --- | ---: | ---: | ---: |
| Previous owned | 522.8 | 553.6 | 587.9 |
| Current owned | 221.6 | 256.0 | 272.5 |
| Current pooled | 179.2 | 181.1 | 191.3 |
| Current destination without spares | 184.0 | 181.7 | 191.7 |
| Current destination with spares | 183.7 | 183.6 | 196.1 |
| QuickJS-NG | 379.4 | 378.8 | 425.8 |

The isolated run used 100 rounds of 6,900 calls per batch. P99 is the
nearest-rank batch mean. Allocator state and batch size differ from the
mixed matrix. Only compare values within a column.

A separate allocation observation excluded materialized inputs, stacks
and allocator rounding. For 13^256 the owned path went from four heap
allocations and 180 peak requested bytes to one allocation and 120 bytes.
NG peaked at 188 requested bytes including headers, 180 bytes for limbs.
The pooled path retained 240 bytes before and 120 after warmup. The
destination with spares retained 360 bytes before and 120 after warmup.
None of the 32 owned cases increased peak requested storage. Six used
less. Two inline scratch banks add up to 256 bytes of local limb storage
for consecutive squaring. Whole-process peak working-set medians for the
matrix were 3,712 KiB before, 3,716 KiB after and 4,540 KiB for NG.
Process footprints include different executable and runtime costs.

## Carrying intermediate magnitudes across the full BigInt power chain

The baseline here is the consecutive-square implementation in the previous
section, rebuilt alongside the new implementation. Both use the same
inputs, release settings and native drivers. The 24-round matrix ran
serially on one logical processor on x86-64 Windows with rustc 1.95.0,
`diagnostic-general` and QuickJS-NG 0.18.0. Each adjacent pair reversed
both the input and implementation order. No compiler process was observed
at the recorded round boundaries. Each time is a median of batch means.
A win requires a paired median time ratio below 1. The ratios below are
medians across cases. Small differences around 1 are inconclusive.

The comparable independent-result paths include disposal on both sides.
The Rust recycling pool and reusable destinations have different ownership
contracts. Their NG column uses the same independent-result reference.

| Native path | Cases | New / previous | Wins over previous | New / NG | Previous wins over NG | New wins over NG |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| BigInt independent | 32 | 0.981 | 21 | 0.578 | 25 | 29 |
| BigInt recycled | 32 | 0.931 | 27 | 0.377 | 32 | 32 |
| BigInt destination without spares | 32 | 0.939 | 29 | 0.382 | 25 | 30 |
| BigInt destination with spares | 32 | 0.945 | 29 | 0.388 | 30 | 30 |
| Number independent | 26 | 1.009 | 4 | 0.904 | 19 | 19 |

### Eight previously slower independent results

Peak bytes count requested heap memory during one call, excluding inputs,
allocator rounding and stack storage. NG includes object headers. Each
scratch bank has 128 bytes of inline limb capacity. The two banks alternate
across squares and multiplies. A final write can use the destination or
take the inactive buffer. A possible carry at the word limit is resolved
before the result is published.

| Expression | Previous ns | New ns | NG ns | Faster rounds vs NG | Previous peak B | New peak B | NG peak B |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 37^43 | 296.1 | 111.9 | 169.3 | 24/24 | 60 | 32 | 68 |
| 13^255 | 649.3 | 240.3 | 493.0 | 24/24 | 240 | 120 | 252 |
| (-13)^255 | 650.3 | 242.0 | 613.5 | 24/24 | 240 | 120 | 252 |
| 97^127 | 598.6 | 222.6 | 572.5 | 24/24 | 212 | 108 | 228 |
| (2^512 - 1)^2 | 203.3 | 191.5 | 208.9 | 18/24 | 128 | 128 | 212 |
| (2^96 - 1)^2 | 70.7 | 68.8 | 42.4 | 0/24 | 24 | 24 | 56 |
| (2^128 + 19)^3 | 175.5 | 126.3 | 98.2 | 0/24 | 88 | 52 | 100 |
| 4^1400 | 149.4 | 149.0 | 128.2 | 2/24 | 352 | 352 | 356 |

The first four rows each used one allocation, down from 4, 8, 8 and 8.
An intermediate implementation using the two banks with scalar product
rows also removed most of the elapsed time on those four inputs. In
an 18-round run, 13^255 took 645.1 ns before, 236.7 ns with those banks
and 242.9 ns in the final build. The shared paired-limb multiplier mainly
helps wider operands.

A separate 64-round check with larger batches confirmed all four changes
in every round against both references. The 512-bit square already beat
NG in the rebuilt baseline. Its new / previous ratio was 1.002 in the
repeat. Only four of the five wins can be attributed to clear improvements.
The three slower independent results had repeat ratios of 1.583, 1.290
and 1.141 against NG. Each needs one result allocation and each beat NG
with recycling. The 96-bit square has no intermediate product and
4^1400 places one bit directly. The 129-bit cube reduced allocations from
two to one. Both destination modes also trailed NG on 0^0 and 0^7.
The largest relative independent regression was (-37)^1, up about
0.3 ns in both runs. For 3^4096 a 3.5% increase fell to 0.4% in the repeat.

In a separate 100-round run of 6,900 calls per batch, BigInt 13^256 took
231.7 ns before, 228.9 ns after and 343.7 ns in NG. The corresponding
nearest-rank P99 batch means were 244.1, 238.5 and 368.2 ns. Reusing a
destination without spares took 165.2 ns before and 156.7 ns after.

### Memory and correctness

Across one independent call per BigInt case, new allocations fell from
61 to 26 and reallocations rose from zero to two. NG made 183 allocations
and 105 reallocations. Seven Rust peaks decreased and 25 stayed unchanged.
The largest single-call peak was 2,048 bytes for both Rust builds and
3,092 bytes for NG. The sum of retained capacities across separately
warmed pools fell from 8,244 to 7,624 bytes. With two destination spares
it fell from 10,180 to 8,540 bytes. Both modes performed zero allocations
after warmup in the matrix. Without destination spares the corresponding
allocation count fell from 48 to 5. Median process peak working sets were
3,712 KiB before, 3,716 KiB after and 4,566 KiB for NG, including unrelated
executable and runtime costs.

All BigInt outputs matched independent integer arithmetic, including 500
additional signed power inputs and 648 ordinary product inputs per Rust
storage mode. Number code and result bits were unchanged. The three
previously documented differences from NG persisted. This measurement
covers native arithmetic only and makes no VM or Test262 claim.

A separate 32-round multiplication check overlapped a compiler workload.
Treat it as a screening result only. For independent results, two by three
and three by three 32-bit words took 5.7% and 6.4% longer than before.
The corresponding ratios at 32 by 32 and 129 by 129 words were 0.598
and 0.496. This check is excluded from every power comparison above.

### Independent result allocation and replacement

This follow-up uses the two-bank implementation above as its baseline
(`power.rs` SHA-256 `da256d083a06d363f9a2ca305a0bb34a1aba9471a305f4a0d83e35aa45b593b1`).
The release configuration, native inputs and NG 0.18.0 reference are
unchanged. Each primary comparison uses 24 paired rounds. The runs shared
the machine with functional checks. No compiler was detected at the sampled
round boundaries. Timing values are batch means in ns per operation.

| Ownership | Cases | Before wins vs NG | After wins vs NG | After / before | After / NG |
| --- | ---: | ---: | ---: | ---: | ---: |
| BigInt independent | 32 | 29 | 30 | 1.002 | 0.571 |
| BigInt pooled | 32 | 32 | 32 | 1.016 | 0.391 |
| BigInt destination with spares | 32 | 30 | 32 | 0.976 | 0.378 |
| BigInt destination without spares | 32 | 30 | 32 | 0.973 | 0.373 |
| Number | 26 | 18 | 19 | 1.000 | 0.839 |

Only the independent comparison gives both sides a fresh result to
release. The independent median was nearly unchanged. Overwriting two
inline limbs directly reduced the no-spare cost of `0^0` from 12.78 to
7.56 ns and `0^7` from 12.94 to 8.02 ns. A 64-round repeat confirmed
both improvements. The same repeat saw a 6.3% increase on pooled `0^7`.
The largest independent regression in the main matrix was 2.4% on the
1,024-bit square. In 100 separate batches of 6,900 operations, independent
`13^256` went from 226.2 to 230.2 ns (P99 batch mean 242.6 to 247.7 ns).
NG measured 336.7 ns with a P99 of 363.4 ns.

| Independent power | Before | After | NG | After / NG | Repeat wins vs NG |
| --- | ---: | ---: | ---: | ---: | ---: |
| (2^96 - 1)^2 | 66.17 | 67.39 | 39.68 | 1.703 | 0/64 |
| (2^128 + 19)^3 | 121.21 | 123.87 | 93.48 | 1.325 | 0/64 |
| 4^1400 | 140.80 | 9.64 | 122.80 | 0.078 | 64/64 |

The first two results still require an owned vector. Their 64-round
ratios were 1.721 and 1.332. Both also trailed with 8 and 64 independent
results held live before release. With a reusable destination and no
spares they took 24.95 and 66.99 ns in the main comparison.

#### What the allocation counts measure

A separate observer counted one warm operation per BigInt input. For the
square and cube the Rust result required one allocation of 24 and 52 bytes
respectively. NG made two allocations and one resize for the square,
three allocations and two resizes for the cube. Neither input needed a
backing allocator call in NG. Its small-block arena reused existing pages.
Across 32 inputs NG made 183 logical allocations and 105 resizes, but
only 8 allocations and 5 resizes reached the backing allocator. Rust went
from 26 allocations and 2 resizes to 25 and 2. These observations exclude
input construction and runtime startup. A backing allocator can itself
reuse memory.

In a separate 24-round control, bypassing the NG small-block arena raised
the square from 39.76 to 187.98 ns and the cube from 93.17 to 348.99 ns.
Recycling the Rust result reduced those costs from 68.20 to 26.64 ns
and 125.88 to 70.73 ns. Reserving and dropping an empty Rust vector with
the same capacities cost about 38 ns. Zero initialization brought those
totals to 40 and 42 ns. The allocator controls change lifetime or policy
and are excluded from the primary comparison.

For `4^1400` a fresh NG arena page requested 3,880 backing bytes. Holding
one additional allocation in the same size class reduced NG from 120.23
to 17.86 ns. Rust now uses a 16 KiB immutable table for single-bit indices
64 through 4095, up from 8 KiB. This removes a 352-byte allocation for
this input. Across sampled indices 2048 through 4095 the median went
from 98.9 to 9.8 ns. Higher indices retain the allocation path. A fitting
writable destination can still be reused.

#### Storage alternatives

In the 18-round component comparison, routing independent results through
an initially empty destination increased the median paired ratio to 1.038.
Skipping first-row clearing gave 1.007 and preparing short squares in local
storage gave 1.001. Neither initialization change established a general win.

Inlining three through six limbs reduced the square to 24.86 ns but grew
each BigInt from 32 to 40 bytes on this target. On 12 additional powers
spanning three to six result limbs the prototype beat NG in all 12 by
median time. It could not hold the 13-limb cube. A three-limb limit kept
the 32-byte size and won 5 of 12, the same count as the baseline.

| 8,192 mixed results | Live bytes | Replace ns | Read ns | Swap ns |
| --- | ---: | ---: | ---: | ---: |
| Baseline | 385,640 | 64.68 | 0.82 | 1.81 |
| Three-limb limit | 377,444 | 55.30 | 1.23 | 1.88 |
| Six-limb limit | 404,064 | 41.98 | 1.54 | 2.52 |

This diagnostic cycles through widths 0, 1, 1, 1, 2, 3, 4, 5, 6, 7, 9
and 12. It measures constructing squares while replacing the previous
batch, reading normalized lengths and top limbs, and swapping pairs.
Live bytes include the result vector and limb capacities. The additional
inline variants remain experimental because of the read and storage costs.

Eight alternating rounds of 16,447,104 independent BigInt operations per
process gave the following medians. CPU time includes the driver and has
coarse timer resolution. Working sets include runtime and executable pages.

| Build | Timed operations ms | Process CPU ms | Peak working set KiB | Peak commit KiB |
| --- | ---: | ---: | ---: | ---: |
| Before | 528.42 | 539.06 | 3,732 | 788 |
| After | 533.33 | 539.06 | 3,740 | 788 |
| NG | 1,338.99 | 1,335.94 | 4,580 | 1,160 |

The largest per-operation observed heap request footprint was 2,048 bytes
in both Rust builds and 3,092 logical bytes in NG, including its BigInt
headers. The independent integer checks covered 1,340 additional signed
and boundary inputs. Number results were unchanged, including the three
differences from NG described above. The seven Number cases behind NG
were both signs of one raised to infinity, `13^256`, `(-13)^255`, `3^(-5)`,
`3.75^(-0.125)` and `10^π` using binary64 π. These are native kernel
measurements only.

## Independently owned BigInt result blocks

The allocator targets repeated small heap allocations. The hypothesis was
that repeated requests to the system allocator dominated two short powers
even though the reference requested more logical objects. The experiment
keeps the same multiplication, squaring, sign, work limits and normalization.
It changes where a final result is written and what happens on release.
It adds no operand or exponent recognition. Shared powers, narrow inline
values, oversized results and intermediate scratch retain their old paths.

The baseline uses ordinary owned integers. The candidate calls
`power_with` with a thread-local `Blocks` cache. The control calls the
original `binary` entry in the candidate executable. QuickJS-NG 0.18.0
keeps its native context and allocator. The comparison uses x86-64 Windows,
Rust 1.95 release with `diagnostic-general` and the MSVC reference settings
above. Inputs are materialized. Each result is constructed and released
within the timed loop. No VM participates.

### Independent results

The main suite uses 24 rounds in shuffled and reverse order on one logical
CPU. Ratios are medians of paired times, summarized with equal weight for
each input. Below one is faster. The separate 100-round confirmation uses
three times the repetitions per batch and reports medians in ns per power.
The last column is the candidate's 99th percentile of batch means.

| BigInt input | Before | Blocks | QuickJS-NG | Blocks / NG | Faster than NG | Blocks P99 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `(2^96 - 1)^2` | 68.13 | 28.23 | 39.95 | 0.700 | 100/100 | 30.19 |
| `(2^128 + 19)^3` | 123.95 | 75.13 | 93.47 | 0.806 | 100/100 | 79.94 |
| `13^256` | 219.22 | 148.71 | 327.62 | 0.455 | 100/100 | 156.88 |

| 24-round suite | Compared with same mode before | Compared with NG | Faster than NG |
| --- | ---: | ---: | ---: |
| Before, independent | 1.000 | 0.555 | 29/32 |
| Control, independent | 1.023 | 0.598 | 29/32 |
| Blocks vs independent | 0.797 | 0.393 | 32/32 |
| Explicit spare pool | 0.996 | 0.381 | 32/32 |
| Reused destination | 1.024 | 0.380 | 32/32 |
| Destination with spares | 1.003 | 0.383 | 32/32 |
| Number | 1.001 | 0.859 | 19/26 |

The control still trailed on both short powers. The baseline also narrowly
trailed on `(2^512 - 1)^2` at 1.002 in the main suite and led on that case
in the separate 64-round repeat. Blocks were faster than the baseline for
23 of 32 cases. Two of the nine slower cases exceeded 5% in the main suite,
`7^12` (+11.2%) and `(-19)^13` (+9.3%). Both stayed inline with zero heap
requests in either version. The control also slowed on them. These results
do not isolate an allocator cost for those cases. The probe executable
grew from 289,280 to 326,656 bytes including both allocator modes.

All 17 cases in the longer repeat and all 60 extra signed width cases beat
NG by paired median with blocks. The width sweep used exponents 2, 3 and 5
and bases of magnitude `2^floor((32w - 3) / exponent) + 19` with a negative
sign for odd w. Widths used 1 through 13, 16, 17, 21, 24, 31, 32 and 33.
A separate differential check matched 2,090 signed and boundary cases
against integer exponentiation. The Number code and results did not change.
The seven slower Number cases and three rounding differences listed in
the previous section persisted.

### Allocations and live results

One cold and one warm operation were observed separately per input, outside
the timing run. Across 32 BigInt cases the baseline made 25 allocations
and two reallocations in each pass. The candidate made 25 and two cold,
then seven and two warm. The maximum observed requested heap footprint
was 2,048 bytes in both Rust builds. NG peaked at 3,092 logical bytes
including its object headers. Its 183 allocation and 105 resize requests
go through its allocator, which can serve them from existing pages. These
counts cannot be compared directly to calls to the system allocator.

The two short powers required one fresh allocation each before the change
and none after warmup. The live allocations grew from 24 to 48 bytes and
from 52 to 80 bytes, including the header and unused capacity. The owning
BigInt stayed at 32 bytes. An empty default cache costs 408 fixed bytes
per host instance on this target. It retains up to 4,080 additional bytes
across the four classes.

A separate driver kept 1, 8 or 64 results alive, consumed their low limbs
and released the entire group. It used three warmup groups, 16 paired
rounds and 16,384 operations per input. The larger host uses
`BlockCache<64, 64, 64, 64>` in place of `Blocks`. This costs 2,080 fixed
bytes and can retain up to 34,816 bytes if all four classes fill. Neither
configuration reserves the result allocations in advance.

| 64 live results, ns per power | Before | Blocks | 64 slots per class | NG |
| --- | ---: | ---: | ---: | ---: |
| `(2^96 - 1)^2` | 84.81 | 56.79 | 32.32 | 42.00 |
| `(2^128 + 19)^3` | 140.92 | 164.07 | 78.29 | 95.58 |

With one or eight live results both caches led NG in all six cases. With
64 live results the default cache led on four. Its 24 and 12 small slots
left 40 and 52 new allocations per warm group, respectively. Increasing
the capacities removed those requests and led on all six cases. For these
two inputs the larger cache retained 3,072 and 5,120 bytes after release
instead of 1,152 and 960. The additional four inputs were `(2^89 + 17)^2`,
`13^32`, `13^256` and `4^1400`. A larger cache trades memory for fewer
allocations when lifetimes overlap.

### CPU and process memory

Eight rounds per build ran 16,447,104 independent BigInt operations per
process, using the 32 input counts multiplied by 48. The elapsed column
sums timed batches. CPU time includes process setup and has coarse
resolution. Peak working set includes executable and runtime pages.

| Build | Elapsed ms | CPU ms | Peak working set KiB | Peak commit KiB |
| --- | ---: | ---: | ---: | ---: |
| Before | 501.78 | 500.00 | 3,740 | 788 |
| Blocks | 390.21 | 398.44 | 3,770 | 778 |
| NG | 1,308.52 | 1,320.31 | 4,580 | 1,160 |

Six separate process samples per input measured process cycles divided
by calls, including startup. The median paired BigInt cycle ratios were
0.866 against the baseline and 0.431 against NG. For the short square
the three medians were 170.88, 80.41 and 118.00 cycles in table order.
For the cube they were 310.29, 199.48 and 256.21. These measurements
apply to native operations with the indicated lifetimes and host policy.

## Independent integer results

The [Rust driver](../benchmarks/types/integers.rs) measures signed integer
operations with materialized operands. Build it from this workspace with
`cargo build --locked --offline --release -p foundation-probe --features diagnostic-general --bin integers`.
Compile the [C driver](../benchmarks/reference/integers.c) with the QuickJS-NG
0.18.0 sources and MSVC options listed under [Native power measurements](#native-power-measurements).
Use isolated build directories and keep separate copies of the binaries.
For a baseline without the host API, omit the Rust driver's trailing
`mod cache` and the two match arms that call it. Leave the timed loop intact.

Use [integer_pairs.py](../tools/integer_pairs.py) with three executable paths.
The baseline uses ordinary owned results by default. The candidate's `--mode` can be
`owned`, `pool` (explicit recycling), `blocks` (default host cache) or
`batch` (64 idle slots in each bin).

```text
python -B ../tools/integer_pairs.py BEFORE CURRENT NG --mode blocks --rounds 20 --scale 2
python -B ../tools/integer_pairs.py BEFORE CURRENT NG --mode blocks --rounds 12 --seed 112988
python -B ../tools/integer_pairs.py BEFORE CURRENT NG --mode blocks --rounds 10 --live 8
python -B ../tools/integer_pairs.py BEFORE CURRENT NG --mode batch --rounds 10 --live 64
```

### Scope and timing

Each operation covers 16 widths from 1 to 128 unsigned 32-bit limbs.
One case uses a positive left operand and equal widths. The other uses
a negative left operand and a roughly half-width right operand. The
right operand's sign alternates by width. Shift counts are 13 and 32.
There are 32 cases per operation. Repetitions are fixed per input across
builds and reduced for wide multiply, divide and remainder. Each case
starts with an empty host cache and three untimed groups. Timed groups
include result creation, a low-word checksum and release. The driver
checks the entire signed magnitude against Python outside the timer.

The following Windows x86-64 release measurements used Rust 1.95,
`diagnostic-general` and native QuickJS-NG 0.18.0 with its arena enabled.
Processes ran serially on one logical CPU. Each shuffled round was paired
with its reverse. The primary run included the owned and explicit pool
controls in the rotation. Ratios are medians of paired elapsed times for
each input, then medians across inputs. A win is a ratio below 1.
Counts include close calls and do not imply statistical significance.

| Operation | Blocks / before | Wins vs before | Blocks / NG | Wins vs NG | Fresh allocations before → warm |
| --- | ---: | ---: | ---: | ---: | ---: |
| add | 0.431 | 26 | 1.067 | 14 | 28 → 2 |
| sub | 0.427 | 26 | 0.901 | 17 | 28 → 2 |
| mul | 0.579 | 28 | 0.748 | 23 | 30 → 4 |
| div | 1.030 | 12 | 0.264 | 32 | 16 → 2 |
| rem | 0.736 | 26 | 0.279 | 32 | 25 → 1 |
| neg | 0.372 | 26 | 0.679 | 31 | 28 → 2 |
| and | 0.508 | 26 | 1.265 | 10 | 26 → 2 |
| or | 0.501 | 27 | 1.322 | 10 | 27 → 1 |
| xor | 0.465 | 26 | 1.425 | 10 | 28 → 2 |
| not | 0.386 | 26 | 1.123 | 12 | 28 → 2 |
| shl | 0.455 | 26 | 1.279 | 11 | 30 → 4 |
| shr | 0.404 | 25 | 1.308 | 11 | 27 → 2 |
| all | 0.479 | 300 | 0.907 | 213 | 321 → 26 |

With one live result and seed 74461, the original owned implementation
won 131 of 384 against NG. The new host policy won 213. Seed 112988
gave 132 and 212. Of the 171 slower cases in the primary run, 170 also
lost on the second seed. Bitwise operations and shifts accounted for 128
of the 171. In both runs 39 cases took over 5% longer than the original
owned implementation. In 38 of those cases the cache saved no allocation.

On the same executable the median ratio against ordinary owned results
was 0.471. Against explicit `Buffers<2>` with space for 1,024 words it was
1.292, with 39 wins. Explicit recycling remains useful when the caller
can return every result. The host policy allows arbitrary release order.

The C shift kernel accepts a decoded count. Rust accepts a BigInt.
For a separate 20-round check at four times the base operation counts,
compile the C driver with `/DMEASURE_SHIFT_COUNT` to include count decoding.
In that run the median left shift ratio changed from 1.274 to 1.234 and
the right shift ratio from 1.341 to 1.299. Both versions gave 20 Rust
wins over 64 shift cases. These results describe native calls only.

### Allocation and overlap

The allocation column counts new requests for one group per case in
separate instrumented runs. A cold cache made 321 requests, the same as
the baseline. After one warm group it made 26. Of the 295 cases with
fewer requests, 291 sped up. Among the other 89, nine sped up. The
maximum incremental peak storage for a single operation was 1,024 bytes
for both Rust versions. This counts requested heap payloads, including
block headers and spare capacity, excluding inline values, the cache's
fixed storage, input operands, the holder and allocator metadata.

Separate NG instrumentation bypassed the arena to count logical requests
including integer headers and scratch space. It reported 512 allocations,
112 resizes and a maximum of 1,048 bytes in one group. Logical counts
cannot be interpreted as system allocations of the timed NG binary.

| Live values | Host slots per bin | Blocks / before | Blocks / NG | Wins vs NG | Fresh requests before → warm | Max idle bytes per case |
| ---: | --- | ---: | ---: | ---: | ---: | ---: |
| 1 | 24/12/8/3 | 0.479 | 0.907 | 213 | 321 → 26 | 272 |
| 8 | 24/12/8/3 | 0.340 | 0.935 | 199 | 2,568 → 338 | 1,152 |
| 8 | 64 each | 0.302 | 0.896 | 217 | 2,568 → 208 | 2,176 |
| 64 | 24/12/8/3 | 1.011 | 2.827 | 124 | 20,544 → 15,974 | 1,152 |
| 64 | 64 each | 0.327 | 0.885 | 235 | 20,544 → 1,664 | 17,408 |

The default cache can retain 4,080 bytes plus 408 fixed bytes. The
larger cache can retain 34,816 bytes plus 2,080 fixed bytes. The observed
maxima above represent one input at a time. A stream mixing size classes
can retain more. Both policies keep `BigInt` at 32 bytes on this target.

### Process measurements

Eight rounds used 6,702,720 operations per process with one live result,
five times the base counts. Reported values are medians. Workload totals
weight each input by repetitions and cost. They answer a different
question from the equally weighted ratios above. Timed batches exclude
input setup. Process CPU and cycles include startup and validation.
Working set includes code and runtime pages. The Rust candidate contains
both cache policies and the controls.

| Build | Timed ms | CPU ms | Cycles / op | Peak working set KiB | Peak commit KiB |
| --- | ---: | ---: | ---: | ---: | ---: |
| Before | 384.38 | 390.63 | 133.47 | 3,758 | 784 |
| Blocks | 212.85 | 218.75 | 75.05 | 3,868 | 816 |
| QuickJS-NG | 367.77 | 375.00 | 128.44 | 4,448 | 1,576 |

### Independent results with matched storage

Use `--before-mode blocks --mode blocks` to compare two revisions with
the same default host policy. The baseline mode defaults to `owned` for
the original comparison above. All timed Rust builds and QuickJS-NG 0.18.0
use the same numeric inputs, repetitions and live-result count.

```text
python -B ../tools/integer_pairs.py BEFORE CURRENT NG --before-mode blocks --mode blocks --rounds 20 --seed 74461 --scale 2
python -B ../tools/integer_pairs.py BEFORE CURRENT NG --before-mode blocks --mode blocks --rounds 12 --seed 600477 --scale 2
python -B ../tools/integer_pairs.py BEFORE CURRENT NG --before-mode blocks --mode blocks --rounds 10 --live 8
python -B ../tools/integer_pairs.py BEFORE CURRENT NG --before-mode blocks --mode blocks --rounds 10 --live 64
```

The baseline already had 32-byte integers and a bounded host cache.
The revised implementation shares the equal-width logic writer across
initialized storage, handles pairs of limbs for 64-bit addition and
subtraction, and extends paired multiplication to short rows. Both shift
directions check inline operands before dispatch. Right shifts that leave
at most two source limbs now round directly in a register, including the
carry into a third limb. Left shifts compute the final width once and
write to a reserved slice for partial-word shifts.

For short logic results, only the low 64 bits and sign extension
are needed. A negative value with two zero low words needs a third
word. A lease binds the active release callback and initializes the
visible slice in one capacity dispatch. The provider can return a
block from a different cache, so the callback is rebound on every loan.

The independent allocation probe can be run with
`cargo test --locked --offline -p ruvex-magnitude --release --features diagnostic-general --lib magnitude_block_stages -- --ignored --nocapture --test-threads=1`.
It measures eight widths across the four size classes, alternating stage
order. A fresh request bypasses the host cache but still uses a warm system
allocator. Each writing variant calls the same single-factor multiplication
routine. Allocation, binding and release stages have different observable
work and their timings do not add up to an operation latency.

The following results use Windows x86-64 release builds with
`diagnostic-general`. Measurements ran serially on one logical CPU
under shared load with concurrent functional builds. Treat small
differences as provisional. The primary sample used 20 mirrored rounds
and included intermediate builds, explicit recycling and ordinary
owned controls. A second operand seed used 12 rounds with only the three
principal builds. Each ratio is the median across cases of the paired
per-round time ratios. A ratio below 1 favors the revision.

| Operation | Revised / previous | Revised / NG | Previous wins vs NG | Revised wins vs NG |
| --- | ---: | ---: | ---: | ---: |
| add | 0.950 | 0.981 | 14/32 | 18/32 |
| sub | 0.949 | 0.870 | 17/32 | 18/32 |
| mul | 0.953 | 0.686 | 24/32 | 24/32 |
| div | 1.003 | 0.265 | 32/32 | 32/32 |
| rem | 1.001 | 0.280 | 32/32 | 32/32 |
| neg | 0.988 | 0.668 | 30/32 | 32/32 |
| and | 0.904 | 1.197 | 9/32 | 14/32 |
| or | 0.918 | 1.204 | 10/32 | 14/32 |
| xor | 0.961 | 1.305 | 10/32 | 10/32 |
| not | 0.972 | 1.084 | 12/32 | 12/32 |
| shl | 0.945 | 1.158 | 11/32 | 13/32 |
| shr | 0.976 | 1.211 | 10/32 | 12/32 |
| all | 0.966 | 0.865 | 211/384 | 231/384 |

On the second seed the revision won 317/384 against the previous build
and 230/384 against NG. In both samples 151 cases remained at
or above NG's time. In the primary sample 53 cases slowed down and
one tied. None slowed by more than 5%. Four-word equal-width division
and 15-word equal-width negation slowed by over 2% on both seeds.
The median case ratio of batch P95s was 0.949 against the previous
build. These percentiles describe mean costs across batches.

| Live results | Cache | Revised / NG | Wins vs NG | Warm allocations | Maximum idle bytes |
| ---: | --- | ---: | ---: | ---: | ---: |
| 1 | blocks | 0.865 | 231/384 | 26 | 272 |
| 8 | blocks | 0.916 | 211/384 | 338 | 1,152 |
| 8 | batch | 0.871 | 223/384 | 208 | 2,176 |
| 64 | blocks | 2.743 | 123/384 | 15,974 | 1,152 |
| 64 | batch | 0.848 | 248/384 | 1,664 | 17,408 |

The 8- and 64-result samples used ten rounds. For identical
host limits, the measured allocation counts and peak requested bytes
were unchanged. The larger batch cache trades retained memory for fewer
allocations when many results are live. The default limits are unchanged.

An initial eight-run process sample overlapped a memory-pressure event.
Its medians were 244.3291 ms, 219.1445 ms and
425.5814 ms in table order. A separate 12-run repeat with at least
3,419 MiB of available physical memory at process boundaries used
6,702,720 operations per sample, weighted by the driver's repetition counts. CPU time and cycle
counts include process setup and checking. Working set and commit are
process peaks. The following medians are specific to this workload.

| Build | Timed ms | CPU ms | Cycles / op | Peak working set KiB | Peak commit KiB |
| --- | ---: | ---: | ---: | ---: | ---: |
| Previous | 218.00 | 226.56 | 77.25 | 3,866.00 | 804.00 |
| Revised | 203.64 | 203.12 | 72.26 | 3,882.00 | 804.00 |
| QuickJS-NG | 373.81 | 375.00 | 131.29 | 4,466.00 | 1,584.00 |

The revised build won all 12 paired intervals on timed work and cycles.
The median per-pair time ratio was 0.934. Peak working set increased by
16 KiB compared with the previous build. Measured process values include
the harness and code pages.

The small-block probe measured median warm lease round trips of
6.51–6.89 ns, compared with 42.23–45.15 ns for fresh leases across
eight widths. The binding and release cost still matters on short
operations. Rewriting all bitwise operations as one chain of two input
borrows and an output carry slowed two screening samples by 29–31%.
The revision retains contiguous bulk logic with low-prefix correction.
The 48 equal-width AND, OR and XOR cases had a median time ratio of
0.815 against the previous build, versus 0.954 on mixed widths.

The C shift kernels use predecoded shift counts in the main table.
In a separate 16-round sample with four times the operation counts,
including NG count decoding changed the median left-shift ratio from
1.153 to 1.146 and the right-shift ratio from 1.193 to 1.256. The
direction of such small differences can vary under shared load.
The tests exercise native integer operations only. No engine execution
or ECMAScript conformance score is inferred from these timings.
