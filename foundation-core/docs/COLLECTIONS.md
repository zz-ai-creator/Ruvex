# Runtime collections

[Components](../README.md) · [Runtime storage](RUNTIME.md) · [Consumer migration](CONSUMERS.md)

## Picking storage

Choose from the lifetime, required operations and expected size distribution.
Use a slice if the caller already owns all elements. Keep growth policy in
[ruvex-sequence](../runtime/sequence/src/lib.rs). All implementations use
safe Rust with `no_std` and `alloc`.

| Owner | Preferred operations | Trade-off |
| --- | --- | --- |
| [StdVec](../runtime/memory/src/standard.rs) | Adopt or release a raw allocation with `from_vec` and `into_vec` | Transparent owner. The caller controls the budget. |
| [BoundedVec](../runtime/sequence/src/owned.rs) | Adopt a standard owner with `from_standard`, enforce length and transfer via `take` | One additional length limit. Failed adoption returns the input. |
| [ReusableVec](../runtime/sequence/src/owned.rs) | Use `with_scratch` across calls. Clear on return or unwind. Discard oversized capacity on clear. | One exclusive borrower. `trim` releases an empty buffer explicitly. |
| [FixedVec](../runtime/sequence/src/vector.rs) | Copy bounded data into initialized array storage. Adopt and recover full arrays. | No spill. Only the initialized live prefix is visible. |
| [InlineVec](../runtime/sequence/src/vector.rs) | Keep short values local, spill once and retain capacity on truncation. Use `try_reinline` at a phase boundary. | A larger owner and a representation check. |
| [PooledVec](../runtime/sequence/src/pooled.rs) | Check out once via `copy_in`. Drop returns storage, `into_vec` detaches it and `finish` can transfer a spill into a branded pool. | Holds an exclusive borrow of the pool. |
| [PagedVec](../runtime/sequence/src/vector.rs) | Reserve missing pages before publishing a batch via `try_append_pages`, then use `chunks` or `chunks_mut`. | Existing pages stay put on growth. Indexed access has an extra lookup. |

[Sequence](../runtime/memory/src/capabilities.rs) provides logical limits, capacity
and indexed access. `Growable` adds checked push, pop, truncate and clear.
`Contiguous` exposes slices. Reservation, bulk copy, segmentation, trimming,
freezing and consuming transfer have separate bounds.
A paged owner deliberately exposes chunks. Fixed and inline vectors use
`Copy` elements. A failed batch does not publish a partial prefix.
A logical element limit bounds length, including for zero-sized elements.
Standard allocation can have excess capacity. Charge actual retained bytes
separately. Only an idle buffer is subject to the idle byte cap.

```rust
use ruvex_sequence::{BulkWrite, Error, ReusableVec, StdVec};

fn write(dst: &mut impl BulkWrite<u8>, data: &[u8]) -> Result<usize, Error> {
    dst.try_extend_from_slice(data)?;
    Ok(dst.len())
}

let mut scratch = ReusableVec::new(4096, 512);
assert_eq!(scratch.with_scratch(|v| write(v, b"abc")), Ok(3));
let mut owner = StdVec::new();
assert_eq!(write(&mut owner, b"abc"), Ok(3));
assert_eq!(owner.into_vec(), b"abc");
```

## Historical replacement evidence

See the [current comparison](SEQUENCES.md) for the capability split. In the
following measurements the bounded wrapper was called `StdVec`. Its current
name is `BoundedVec`. Reproduce those measurements using the corresponding
historical drivers.

The frozen control is `36267c4`. Timings below are descriptive measurements
on shared Windows x86-64 with Rust 1.95. Native component probes ran serially.
Other work could affect scheduling. Process cycles and peak working sets
include startup and warmup. Elapsed time covers timed operations only.
The two matrices have different units. Neither measures JavaScript execution.

### Operator storage

The [conversion driver](../benchmarks/runtime/collections.rs) covers decimal
parsing, exact comparison, BigInt formatting through string addition and
string root collection. Seeds 47549, 8123 and 513239 ran 12 rounds each with
alternating order. Each ratio pairs a case with its control in one round.
The table reports medians across case medians. Smaller is faster.

| Operation | Cases | Default / frozen | Caller scratch / frozen | Default range |
| --- | ---: | ---: | ---: | ---: |
| [Number parsing](../ops/src/parse.rs) | 6 | 0.698 | 0.577 | 0.617–0.983 |
| [BigInt comparison](../ops/src/compare.rs) | 6 | 0.729 | — | 0.564–1.001 |
| [Decimal formatting](../ops/src/lib.rs) | 5 | 0.869 | — | 0.582–0.967 |
| [Text roots](../ops/src/symbols.rs) | 4 | 0.918 | 0.578 | 0.753–1.035 |

Only parsing and root collection take external scratch. Comparing the same
complete mix, paired elapsed ratios were 0.829 and 0.736, cycle ratios
0.838 and 0.749 and CPU time ratios 0.857 and 0.750 for default and external.
Median peak working sets were 3936, 3940 and 3950 KiB in frozen, default and
external order. Differences of this size do not establish a memory saving.
The single-root default took 3.5% longer. The 1024-digit comparison was flat.

An independent repeat with the public runner produced overall ratios of
0.811 and 0.691. In both runs 19 of 21 default cases were faster by point
estimate. At 1024 digits the second run put parsing at 1.043 and comparison
at 1.025. The 16-word formatting case in the external build reached 1.041
although it uses the same formatting code. Treat close results as unresolved.

An initially inline parser spilled and took 1.508 times control at 1024 digits.
Use inline scratch for short or uncertain input, a standard owner for known
long input and a bounded reservation after excluding a radix prefix. An
iterator hint never authorizes consuming more input. Format decimal chunks
in groups of nine digits. The formatting measurement includes this algorithm
change. A symbol registry still needs ordered insertion and retains its Vec.

An isolated trial wrapped the dense array, collection words and value column
with the same underlying allocation and exact growth rules. Across ten rounds
the median wrapped / frozen ratios were 0.992 for array, 0.968 for map, 0.995
for object and 0.997 for column. Checksums and reported map payloads matched.
The extra owner word has no demonstrated general payoff. Keep these fields
unchanged. A separate indexed u64 trace showed paged reads at 1.14–1.42
times raw Vec. Use paging when stable growth is worth this cost.

### Unknown-length construction

The [stream driver](../benchmarks/runtime/retention.rs) uses one push per
word, widths 8, 16, 32, 64, 96, 128 and mixed, 1/8/64/128 live results and
batch or rolling release. Each case constructs 65,536 results. The table
uses ten rounds, medians of 56-case means and whole-process counters.
The final two arms reuse cleared owners across results. Compare them with
one another. The other arms release each result. The C arm uses
[QuickJS-NG allocation functions](../benchmarks/reference/retention.c)
with a native growing word buffer. It does not implement a JS Array.

| Storage | ns/result | Cycles/result | CPU ms/process | Peak KiB | Driver build ms | PE code KiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Frozen InlineVec | 244.6 | 567 | 906 | 3700 | 1870 | 96.5 |
| InlineVec | 262.2 | 608 | 969 | 3724 | 1127 | 96.5 |
| StdVec retained | 572.3 | 1322 | 2109 | 3708 | 1237 | 95.5 |
| Standard Vec | 270.8 | 628 | 1016 | 3724 | 1128 | 95.5 |
| SmallVec 1.16.7 | 240.3 | 557 | 883 | 3704 | 1431 | 97.0 |
| ThinVec 0.2.21 | 255.0 | 591 | 938 | 3720 | 1594 | 97.0 |
| QuickJS-NG 0.18.0 | 293.1 | 680 | 1086 | 4280 | 17190 | 553.5 |
| ReusableVec | 58.0 | 137 | 219 | 3624 | 1216 | 97.5 |
| Standard Vec reused | 37.7 | 90 | 141 | 3676 | 931 | 97.0 |

The new InlineVec lost about 7% here. Keep the result visible when choosing
an unhinted builder. ReusableVec pays for fallible writes and retention checks.
In a separate four-round layout control, holding an extra word alongside raw
Vec increased 313.4 to 614.9 ns. Keeping StdVec took 624.6 ns and consuming
it at construction with `into_vec` took 305.5 ns. The largest difference
was at one live result. This implicates retained layout in this allocator
and workload. It does not isolate a particular allocator implementation detail.
Use transfer where subsequent bounded growth is unnecessary.

Driver builds include the required library source and one executable, median
of three serial invocations. Standard Rust libraries were prebuilt. The C
build includes the runtime and support sources. PE code covers the entire
linked probe. These scopes and shared load limit cross-language comparisons.

### Build and maintenance costs

Three alternating development builds used fresh target directories with
`-j1 --offline --locked --features diagnostic-general`, selecting the
sequence, text and operator libraries together. Median milliseconds follow.

| Build | Frozen | Current |
| --- | ---: | ---: |
| Cold | 8390 | 9363 |
| No change | 129 | 130 |
| Sequence edit with dependents | 499 | 648 |
| Operator edit | 355 | 383 |
| Sequence edit alone | 226 | 289 |

Sequence edits rebuilt the same three packages. The API increased compile
cost. The source inventory counts nonblank lines after stripping comments
and occurrences of `if`, `match`, `while`, `for`, `loop` and `switch`.
These are maintenance indicators, not cyclomatic complexity.

| Source scope | Lines | Control tokens |
| --- | ---: | ---: |
| Frozen sequence | 1436 | 127 |
| Current sequence | 1890 | 163 |
| Frozen operators | 1241 | 137 |
| Current operators | 1247 | 134 |
| SmallVec src | 3040 | 196 |
| ThinVec src | 2797 | 215 |
| Native C control driver | 66 | 19 |
| Rust retention driver, all configurations | 339 | 21 |

For a narrower integration comparison, the stream construction adapters in
the Rust probe use one push loop each for Vec, StdVec, InlineVec, SmallVec
and ThinVec. Reuse adds checkout and return to both standard and bounded
owners. The C adapter implements its own capacity test, doubling, reallocation
and allocation failure branch in the word loop. This comparison excludes
the common timing harness.

The standard library shipped precompiled and has no separate build charge
or source count here. The four QuickJS-NG C translation units span 63,707
lines including unrelated engine functionality. Neither scope is a measure
of the complexity of a vector alone.

## Reproduction

Use separate release dependency directories for the control and current
workspace. Build `ruvex-ops`, `ruvex-kernel` and `ruvex-sequence` with
`--lib --release --features diagnostic-general -j1 --offline --locked`.
Compile the same [operator probe](../benchmarks/runtime/collections.rs)
with `rustc --edition=2024 -O`, `-L` for the corresponding release deps
directory and `--extern` for the identity, magnitude, number, object, ops,
sequence, text and value rlibs. Name the control `original`, the new default
`migrated` and the new build with `--cfg scratch` `external`.
[collections_pairs.py](../tools/collections_pairs.py) verifies matching
work and digests. A separate invocation measures indexed access only.

For [retention_pairs.py](../tools/retention_pairs.py) follow the
[storage build](RUNTIME.md). Build each Rust arm with its own `--cfg` matching
the binary name. Use `inline_vec` with the frozen libraries for `frozen_inline`.
Current sequence arms are `inline_vec`, `wrapped`, `transferred` and
`reusable`. Standard arms are `growing`, `padded` and `reused_std`.
Use the matching external crates for `small_stream` and `thin_stream`.
Build `ng_stream` with MSVC /O2 and STREAM defined. The runner includes
both extra layout controls. It validates row counts, checksums and binary
hashes. Collect process counters independently of case timings.
Run the following from the repository root with BIN pointing to the executables.

```sh
python -B foundation-core/tools/collections_pairs.py "$BIN" --rounds 12
python -B foundation-core/tools/retention_pairs.py "$BIN" --collections --rounds 10
```
