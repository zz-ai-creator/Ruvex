# Sequence storage and replacement evidence

[Components](../README.md) · [Owner APIs](COLLECTIONS.md) · [Consumer boundaries](CONSUMERS.md)

[Scoped writers and matched controls](WRITERS.md)

## Storage contracts

Use a borrowed slice for an existing range and an array for a fixed extent.
Dynamic vector owners in Runtime, Types and Ops use the
[Sequence contracts](../runtime/memory/src/capabilities.rs). The lowest layer
defines the traits and [StdVec](../runtime/memory/src/standard.rs) so that
allocator code can use them without a cycle. The
[sequence package](../runtime/sequence/src/lib.rs) re-exports the contracts
and provides the policy owners. No additional dependency or virtual dispatch
is required. Existing pool leases, boxed slices and branded spill handles
can retain their ownership protocols.

| Need | Contract | Typical choice |
| --- | --- | --- |
| Indexed reads and edits | Sequence | StdVec for a dense column with its own budget |
| Adjacent input | Contiguous or a borrowed slice | Pass only the initialized prefix |
| Add or remove a single item | Growable | InlineVec for short digits, BoundedVec for an owner-enforced length limit |
| Preflight growth | Reservable | Reserve additional elements before publishing a layout change |
| Generate a bounded batch | Writable | Use try_writer to admit once, then fill_with or stop after a prefix |
| Copy a complete batch | BulkWrite | FixedVec with a hard ceiling or a contiguous owner with room to grow |
| Exclusive repeated work | Reusable | ReusableVec with an idle byte limit, use try_refill for whole batches |
| Scoped checkout and return | PooledVec | Use copy_in or transfer an overflow allocation at finish |
| Stable previous pages | Segmented | PagedVec with chunk iteration |
| Transfer a contiguous allocation | Transferable | Return a StdVec and hand off through into_vec at the standard boundary |
| Read-only result | Freezable | Freeze InlineVec once, moving a spill or copying its local prefix |

StdVec uses the standard allocation layout and has no embedded limit word.
The owner accounts for growth. Operations ending in `_reserved` require
sufficient capacity and assert that invariant. Use checked reservation or
fallible growth with untrusted lengths. Conversion to a boxed slice requires
a full allocation for nonzero-sized items. Never expose a mutable standard
vector through a slice borrow. BoundedVec enforces its own logical ceiling.
ReusableVec separates the live limit from the idle byte cap. Returning a
scratch buffer clears it even on unwind. Refill reserves before replacement
and preserves the old prefix on failure.

The [module check](../tools/modules.py) scans production sources in all three
layers. It rejects direct vector names, common import aliases, vector macros
and slice-to-vector calls outside the standard backend. It skips test modules
and independent controls. This is a source check with no macro expansion.
The [workflow](../../.github/workflows/sequences.yml) also runs contract tests,
the module graph, both build profiles, 28 standalone driver configurations
and Clippy.

## Selection and coverage

| Area | Choice and reason |
| --- | --- |
| Memory, identity and storage | StdVec for independently movable backing stores with existing capacity accounting. Keep branded pages and leases under Runtime ownership. |
| Tables, array, ordered collections, object and value columns | Preserve contiguous indexed storage with StdVec. Extra per-owner limits duplicate the column or table budget. |
| Magnitude and signed words | Keep inline limbs and independent leases. Use StdVec for overflow, scratch and returned dynamic sequences. |
| Strings and typed data | Preserve fixed output blocks, exact-sized payloads and reusable overlap snapshots. Use StdVec for dynamic staging and metadata. |
| Operators | Keep short comparison and formatting limbs local. Use input-budgeted standard or inline storage according to the input hint. Permit caller-owned scratch for repeated parsing and root collection. Keep the sorted symbol registry contiguous. |

The control is the pre-split collections workspace, including the bounded
standard wrapper, scratch API and inline conversion paths. A 264-file snapshot
was checked by content hash. In production source, direct standard vector
identifiers fell from 239 across 40 files to five in the sole backend.
The count includes declarations and imports. It does not count allocations.

## Earlier unknown-length append comparison

The following measurements through the build audit cover the original
Sequence migration. For the subsequent writer changes and the new
matched-policy controls, see [scoped writers](WRITERS.md).

Windows x86-64, Rust 1.95, optimized native drivers, SmallVec 1.16.7,
ThinVec 0.2.21 and QuickJS-NG 0.18.0. Ten rounds alternated shuffled order
and its reverse. Each process measured 56 cases of 65,536 constructions
after warmup. Word counts were 8, 16, 32, 64, 96, 128 and a varying pattern.
Live counts were 1, 8, 64 and 128, with grouped and rolling release.
InlineVec and SmallVec had four local words. The shortest input was five
words, so this matrix exercises overflow. The QuickJS-NG
[allocator control](../benchmarks/reference/retention.c) uses js_realloc_rt
with geometric growth. These are native storage comparisons only.

Each row is the median of process-level means. CPU cycles per construction
and process CPU milliseconds include startup and warmup. WS and commit are
process peaks in KiB. The build column is the median of three optimized
driver builds including source dependencies, with an already compiled Rust
standard library. The C build includes the engine sources. Code is the PE
SizeOfCode field for the linked driver in bytes. Background builds were
present in all 110 measured processes. Treat small differences as uncertain.

| Owner | ns | Cycles | CPU ms | WS | Commit | Build ms | Code |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Frozen bounded wrapper | 277.92 | 644.45 | 1031 | 3700 | 840 | 1301 | 97792 |
| StdVec | 270.97 | 627.97 | 1008 | 3682 | 832 | 1176 | 97792 |
| Rust Vec | 275.55 | 638.56 | 1023 | 3680 | 832 | 453 | 97792 |
| Frozen InlineVec | 270.50 | 626.77 | 1000 | 3708 | 852 | 1550 | 98816 |
| InlineVec | 263.50 | 610.79 | 977 | 3716 | 856 | 1235 | 98816 |
| SmallVec | 248.47 | 576.16 | 922 | 3684 | 828 | 878 | 99328 |
| ThinVec | 258.01 | 597.99 | 953 | 3716 | 844 | 999 | 99328 |
| QuickJS-NG allocator | 303.39 | 703.08 | 1125 | 4272 | 996 | 15489 | 566784 |
| Frozen ReusableVec | 59.33 | 139.89 | 227 | 3684 | 804 | 1661 | 99840 |
| ReusableVec | 59.60 | 140.77 | 219 | 3684 | 806 | 1307 | 99840 |
| Reused Rust Vec | 39.22 | 93.68 | 148 | 3672 | 816 | 593 | 99328 |

The standard wrapper changed from a bounded owner to a transparent owner
with a separate budget option. On this target the header dropped from 32
to 24 bytes. This comparison includes the change in policy. The paired
elapsed ratios against each predecessor were 0.980 for StdVec, 0.967 for
InlineVec and 0.999 for ReusableVec. Routing a full heap through bulk append
cost 12.5% at 128 words. Keeping single-item growth on the heap path gave
0.939 at 128 words and 1.015 at eight.

Reusing raw Vec led bounded ReusableVec in every streaming case. The latter
also checks a length ceiling and releases oversized idle storage. A separate
ten-round comparison with known slices measured 58.21 ns for checked pushes
and 12.73 ns for try_refill. The corresponding standard controls took 37.99
and 11.30 ns. Batch input can avoid repeated per-item checks. An unknown
stream cannot assume the same benefit.

A separate four-round owner comparison measured 121.68 ns for FixedVec
with 128 initialized slots, 299.71 for InlineVec, 291.99 for PagedVec with
32-word pages, 503.63 for pooled construction and branded handoff, and
309.06 for the plain vector. A fixed owner reserves 512 payload bytes even
when almost empty. Use it only when this bound and footprint are acceptable.
The handoff includes two ownership domains and final recycling. The extra
work is useful for independent lifetimes and did not pay off in this stream.

## Consumer results

Ratios below are medians of paired current / control elapsed times by
input, then medians across input shapes. Values below one favor the new
configuration. The two native probes covered 66 shapes over ten rounds,
matching result digests and reported payload sizes. The contiguous
[consumer probe](../benchmarks/runtime/consumers.rs) used 36 shapes.
The [layout probe](../benchmarks/runtime/substitution.rs) used 30.

| Consumer | Cases | Median | Worst |
| --- | ---: | ---: | ---: |
| Array | 9 | 0.987 | 1.002 |
| Object | 9 | 1.000 | 1.020 |
| Column | 9 | 1.001 | 1.044 |
| Map | 3 | 0.983 | 0.997 |
| UTF-16 text | 3 | 0.980 | 1.001 |
| Flat construction | 3 | 0.998 | 1.161 |
| Overlapping typed conversion | 3 | 0.971 | 0.986 |
| Sparse | 3 | 0.941 | 0.982 |
| Bitmap | 3 | 0.991 | 1.009 |
| Scan | 3 | 0.988 | 1.051 |
| Page growth | 3 | 1.017 | 1.025 |
| Plain vector control | 3 | 0.995 | 0.997 |
| Hot / cached hot | 3 each | 1.004 / 0.998 | 1.016 / 1.003 |
| Walk / cached walk | 3 each | 1.005 / 1.031 | 1.015 / 1.060 |

The 4,096-unit flat case at 1.161 measured 0.987 over 20 more rounds.
Retain both observations. The consumer process median moved from 128.84 to
127.61 ms, 307.36 to 303.86 million cycles and 4,374 to 4,340 KiB peak WS.
The layout medians moved from 59.72 to 59.87 ms, 147.30 to 147.72 million
cycles and 4,036 to 3,932 KiB.

The [operator probe](../benchmarks/runtime/collections.rs) used three seeds
and twelve paired rounds per seed. Default elapsed and cycle ratios were
1.000 and 0.998. Caller-owned scratch gave ratios of 0.909 and 0.908
against the frozen default. Scratch already existed in the control.

| Operation | Cases | Default vs default | Scratch vs frozen default | Scratch vs frozen scratch |
| --- | ---: | ---: | ---: | ---: |
| Parse | 6 | 1.007 | 0.810 | 0.994 |
| Compare | 6 | 0.997 | 1.006 | 0.992 |
| Format | 5 | 1.006 | 1.010 | 1.014 |
| Text roots | 4 | 1.003 | 0.636 | 1.008 |

Only parsing and root collection explicitly request scratch. These savings
come from reuse. With 16 to 65,536 retained elements, random reads through
StdVec took 0.996–1.000 times the raw vector time, spilled InlineVec
1.000–1.095 and PagedVec 1.250–1.725. Prefer a contiguous owner for this
access pattern.

### Signed integer guard

The [integer control](../tools/integer_pairs.py) checked 384 inputs per
seed against exact results. Each run used twelve operations, sixteen widths
and two operand patterns. Eight paired rounds used twice the default repeat
count, one live result and seeds 74461 and 391889. A third group kept 64
results live. The QuickJS-NG arm here computes integer results.

| Group | Paired time vs frozen | Cycles vs frozen | Time vs NG | Cycles vs NG | WS KiB frozen / current / NG |
| --- | ---: | ---: | ---: | ---: | ---: |
| Single | 0.995 | 0.996 | 0.507 | 0.524 | 3740 / 3740 / 4468 |
| Holdout | 0.995 | 0.998 | 0.510 | 0.525 | 3740 / 3740 / 4464 |
| 64 live | 0.992 | 0.993 | 1.390 | 1.314 | 3826 / 3868 / 4576 |

Single-result multiply, divide and remainder took 0.612, 0.308 and 0.252
times the reference time. With 64 live results those ratios were 1.097,
0.652 and 0.457. Multi-result allocation remains a cost. In the stress
group three 128-word mixed inputs exceeded 1.15 against the frozen build.
Complement, xor and subtraction measured 1.246, 1.193 and 1.179. A
14-round reverse-order run at three times the default repeat count gave
1.016, 1.006 and 1.002. A twelve-round independent seed gave 1.002,
1.021 and 1.009. Repeating the original scale in reverse order for twelve
rounds gave 1.022, 1.138 and 1.007. The remaining xor cost warrants tracking.
No benchmark-specific branch was added.

## Source and build costs

Counting nonblank lines after stripping comments and occurrences of
`if`, `match`, `while`, `for`, `loop` and `switch` gives a maintenance
proxy. The counts include source-level tests and trait implementations.
They are sensitive to source boundaries and do not measure executed branches.

| Source scope | Lines | Control tokens |
| --- | ---: | ---: |
| Runtime before / after | 5569 / 5912 | 503 / 540 |
| Types and Ops before / after | 12831 / 12833 | 1293 / 1293 |
| Sequence package before / after | 1890 / 1949 | 163 / 183 |
| Memory package before / after | 1389 / 1670 | 131 / 148 |
| Rust 1.95 alloc vector sources including raw storage | 3231 | 251 |
| SmallVec sources | 3040 | 196 |
| ThinVec sources | 2797 | 215 |
| QuickJS-NG engine, Unicode, RegExp and conversion C sources | 63707 | 9934 |

The external libraries have different scope and build systems. The Rust
standard library ships precompiled. Its driver time excludes compiling Vec. The source count covers the
vector modules from the matching Rust source distribution.
QuickJS-NG includes substantially more code than its allocator.

### Incremental compilation

Four pairs alternated the build order with separate output trees, locked
offline development libraries and one Cargo job. The targets were sequence,
ops, text, kernel and bigint. Each edit added a public function to a copy
of the named library. The package-only edits followed the dependent builds.
Times are medians in milliseconds. Ratios use paired times.

| Step | Frozen | Current | Ratio | Rebuilt artifacts in either tree |
| --- | ---: | ---: | ---: | ---: |
| Cold | 8686 | 8605 | 0.991 | 19 |
| Warm, unchanged | 119 | 239 | 1.855 | 0 |
| Sequence with consumers | 480 | 775 | 1.373 | 3 |
| Ops with consumers | 270 | 405 | 1.418 | 1 |
| Sequence alone | 214 | 290 | 1.189 | 1 |
| Ops alone | 443 | 620 | 1.120 | 2 |
| Memory with consumers | 2018 | 2746 | 1.275 | 16 |

An earlier three-pair run during concurrent compilation gave 11,023 and
14,044 ms cold and 138 and 185 ms warm. The repeat found no change to
rebuild scope. Incremental wall times regressed in both sets. Warm runs
rebuilt nothing and also varied significantly. The timings include Cargo
startup, filesystem and scheduling costs. They do not isolate compiler
work or establish a compile-time improvement.

## Reproducing the comparison

Use separate source and output directories for the frozen and current builds.
Run the locked offline [module checks](MODULES.md) with
`diagnostic-general`. The [operator commands](COLLECTIONS.md#reproduction)
use the new driver for default comparisons. To compare scratch to scratch
compile each revision's own driver with `--cfg scratch`.
The [consumer commands](CONSUMERS.md#reproduction) use the corresponding
source revision for each arm. Keep native timing serial, check every output,
record background activity and preserve the full case matrix.

Compile [retention.rs](../benchmarks/runtime/retention.rs) with
`rustc --edition=2024 -O` and the chosen cfg. Compile the three frozen arms
with the earlier driver and its libraries. Strip the `frozen_` prefix from
their executable names to obtain the cfg, mapping `frozen_inline` to
`inline_vec`. Use the new driver for `inline_vec`, `wrapped`, `reusable`,
`growing`, `reused_std`, `small_stream`, `thin_stream`, `refill` and
`refill_std`. The optional owner run also uses `fixed_vec`, `paged_vec` and
`handoff`. Follow the [storage setup](RUNTIME.md) for library search paths,
the external crates and `ng_stream` with STREAM defined. Run from the root
with BIN set to the executable directory and OUT to a temporary directory.

```sh
python -B foundation/tools/retention_pairs.py "$BIN" --sequences --rounds 10 > "$OUT/streams.csv"
python -B foundation/tools/sequence_report.py "$OUT/streams.csv" > "$OUT/pairs.csv"
python -B foundation/tools/retention_pairs.py "$BIN" --refill --rounds 10 > "$OUT/refill.csv"
python -B foundation/tools/retention_pairs.py "$BIN" --owners --rounds 4 > "$OUT/owners.csv"
```

The [paired report](../tools/sequence_report.py) checks coverage, executable
identity within the input and positive samples. It compares each shape with
its corresponding fresh or reusable standard control. Selection remains a
static design decision based on the consumer's lifetime and budget.
