# Reusable storage

See [runtime collections](COLLECTIONS.md) for the vector interfaces and retained-access results.

## Evaluation contract

Freeze the independent workspace at `948b3ea`. Test the hypothesis that
shared idle bytes cover bursts better than fixed bin counts without requiring
large permanent bins. Measure the cost of growing and probing metadata. Keep
the independent owner contract and the 32-byte signed value. Never lend
scoped pages to results that may outlive their owner.

Use general diagnostics and locked offline builds. Compare predeclared
[copy and stream groups](RUNTIME.md), 12 alternating rounds each. Also
measure the signed 384-case mix at seeds 74461 (12 rounds) and 391889
(10 rounds), scale 3, one live result. Stress 64 live results separately
at scale 2 for eight rounds. Compare the frozen default and batch controls,
the extracted implementation, adaptive retention and QuickJS-NG 0.18.0.
Use the [existing thresholds](../../docs/evaluation.md#core-optimization-policy).
Track multiply, divide and remainder separately. Treat operation counts,
allocator ownership, build scope and cold costs as part of every decision.

## Contracts and substitution boundaries

The initial storage audit identified 30 source files with
70 fallible reserve calls. A call site alone does not imply duplication.
Share capacity arithmetic, not the rules that make an object visible.

| Component | Reusable boundary | Where it stops |
| --- | --- | --- |
| [Allocation](../runtime/memory/src/allocation.rs) | Absolute reservation, checked geometric growth, fallible single-element box, payload and metadata counts | Logical limits are in elements. Allocator bookkeeping and live external objects are separate. |
| [Adaptive pool](../runtime/memory/src/adaptive.rs) | Power-of-two classes, one shared idle-byte ceiling, lazy directory and bins | Recycling is best effort. A miss at capacity can release other classes, largest first. A hit returns initialized but potentially dirty storage. Always initialize the visible prefix. |
| [Scratch](../runtime/memory/src/scratch.rs) | One scoped slice or two disjoint slices under a combined length bound | Small requests use a local array. Overflow is reset before reuse and returned on unwinding. The callback cannot retain a borrow. |
| [Sequences](../runtime/sequence/src/vector.rs) | Generic append and checked indexed reads for fixed, inline-to-heap, paged and pooled vectors | Only contiguous owners expose one slice. A frozen vector retains capacity without shrinking. Freezing an inline prefix copies it once. |
| [Compact index](../runtime/table/src/compact.rs) | Trusted identity mixing, load bound, one-based positions, prefix probe | [Positions](../runtime/table/src/positions.rs) handles deletion repair. The caller owns equality, shape transitions and ordering. Do not hash arbitrary text with the identity mixer. |
| [Bitmap](../runtime/table/src/bitmap.rs) | Fixed universe, constant-time test and update, ordered enumeration of set bits | Suitable for dense bounded membership. Sparse keys remain a separate choice. |
| [Cache](../runtime/table/src/cache.rs) | Bounded direct mapping, full key and epoch checks, targeted invalidation | Supply the domain in the key, advance the epoch on mutation and clear before reuse. A cache miss has no semantic effect. Stale entries remain owned until evicted or cleared. |
| [Column](../types/value/src/column.rs) | Checked bulk read into a caller-owned slice for all three layouts | Raw NaN payloads survive decoding. Escape ownership, tags and liveness stay in the value layer. |

Use the smallest contract a caller needs. An append-only consumer can take
`&mut impl Growable<T>`. An algorithm requiring adjacent data takes a slice.
A long-lived result owns its allocation. Temporary work may borrow a scratch
slice. The [combined test](../benchmarks/src/runtime_storage.rs) drops and reuses
construction buffers before checking UTF-16 units, array elements, object
keys and decoded numbers. None of the libraries requires a runtime engine.

## Reproduction

Use the [storage protocol](RUNTIME.md#reproduction). Build the same driver
against each independent library tree. Use the same general feature and
release settings. In addition to the original configurations use these
[retention driver](../benchmarks/runtime/retention.rs) options.

| Configuration | Dependency and contract |
| --- | --- |
| adaptive | ruvex_memory, 1 MiB shared idle budget, known length |
| inline_vec, paged_vec | ruvex_sequence, four inline elements or 32-element pages, stream |
| small, small_stream | smallvec 1.16.7, default features, four inline elements |
| thin, thin_stream | thin-vec 0.2.21, default std feature |
| reference, stream_ng | [C control](../benchmarks/reference/retention.c), compile with STREAM for the second variant only |

The C stream adapter uses the QuickJS-NG reallocator with initial capacity
four and doubling. It measures this growth policy with that allocator.
It does not implement JS array operations. External Rust libraries are
benchmark inputs only. Build smallvec with edition 2018 and thin_vec with
edition 2024, both with rustc -O, and pass the resulting rlibs via --extern.
The Rust standard library is prebuilt.

For [component substitution](../benchmarks/runtime/substitution.rs), link ruvex_kernel
and ruvex_text built with the general diagnostic feature. Run once against
each library version and also compile the candidate with --cfg bulk.
Use 12 alternating rounds. Each process checks 30 rows at widths 8, 128
and 1024, including three value layouts, a sparse array lookup, a permutation
of the dense indices, and unpaired UTF-16 surrogates. Each row visits
524,288 logical items plus any per-group work. Object setup is outside
the interval. The bulk arm writes exactly the same output slice as the
per-element column reader. Compare all checksums across executables.

For the [signed driver](../benchmarks/types/complement/src/main.rs), build adaptive-cache as
a separate option with a 32 KiB idle limit including directory storage.
The fixed batch control uses the original batch-cache feature. Run all
three lifetime groups with the same independent-result interface.

## Results and decisions

Windows x64, ordinary optimized builds, Rust 1.95.0 and QuickJS-NG 0.18.0.
The processes ran serially on one logical CPU. Other builds were active
during sampling. These are shared-load observations. Small changes need
independent replication. Each time is the median of process means for
storage or the median of summed intervals for the other groups. Ratios
use the median of paired measurements, so dividing two displayed times
may give a different result. Cycles, CPU time, peak working set and peak
commit cover whole processes, including setup. CPU accounting has coarse
resolution. Memory includes executable and runtime costs. Each group used
fixed input order within a pair and checked executable digests before
and after measurement.

### Buffer lifetime

| Operation | Storage | ns/result | M cycles | CPU ms | Peak working KiB | Peak commit KiB |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Copy | AdaptivePool | 13.69 | 126.61 | 46.88 | 3712 | 836 |
| Copy | Buffers | 54.65 | 473.41 | 203.12 | 3696 | 840 |
| Copy | Direct | 18.09 | 164.59 | 62.50 | 3800 | 916 |
| Copy | Frozen Direct | 17.56 | 160.00 | 78.12 | 3816 | 928 |
| Copy | QuickJS-NG allocator | 29.94 | 267.02 | 109.38 | 4436 | 1216 |
| Copy | SmallVec | 80.24 | 689.44 | 296.88 | 3726 | 848 |
| Copy | Vec | 69.72 | 600.89 | 265.62 | 3644 | 796 |
| Copy | ThinVec | 104.39 | 894.93 | 390.62 | 3788 | 920 |
| Stream | Builder | 45.66 | 397.05 | 171.88 | 3808 | 936 |
| Stream | Vec | 267.41 | 2273.76 | 984.38 | 3696 | 836 |
| Stream | InlineVec | 249.66 | 2123.75 | 921.88 | 3712 | 838 |
| Stream | PagedVec | 261.06 | 2220.57 | 968.75 | 3640 | 796 |
| Stream | Frozen Builder | 45.68 | 397.43 | 171.88 | 3748 | 860 |
| Stream | SmallVec | 234.09 | 1991.82 | 867.19 | 3712 | 848 |
| Stream | QuickJS-NG allocator | 287.74 | 2447.53 | 1062.50 | 4280 | 1000 |
| Stream | ThinVec | 249.45 | 2121.88 | 921.88 | 3696 | 830 |

AdaptivePool reduced paired time by 22.57% and cycles by 20.78% versus
frozen Direct. It won 55 of 56 copy cases against frozen Direct and 49
against the C allocator. It fits known lengths when dirty storage can be
fully initialized and an external limit already covers live payloads.
It does not enforce the live allocation contract of Direct. Keep Direct
when that contract is required. Keep Builder for repeated streams.
Standalone InlineVec avoids a pool dependency at the call site, while
PagedVec avoids relocating prior elements. Neither displaced Builder.

### Components and signed results

| Group | Storage | ms/group | M cycles | CPU ms | Peak working KiB | Peak commit KiB |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Components | Bulk reads | 59.37 | 147.39 | 62.50 | 3930 | 1052 |
| Components | Scalar reads | 66.54 | 164.25 | 70.31 | 3934 | 1172 |
| Components | Frozen | 64.57 | 159.56 | 62.50 | 4036 | 1204 |
| Main | AdaptivePool | 147.12 | 357.01 | 156.25 | 3736 | 808 |
| Main | Batch bins | 131.45 | 320.91 | 140.62 | 3716 | 776 |
| Main | Default bins | 131.86 | 321.60 | 140.62 | 3726 | 792 |
| Main | QuickJS-NG | 261.86 | 624.69 | 265.62 | 4448 | 1596 |
| Main | Frozen bins | 131.51 | 321.05 | 140.62 | 3740 | 806 |
| Holdout | AdaptivePool | 145.09 | 352.01 | 156.25 | 3732 | 798 |
| Holdout | Batch bins | 130.16 | 317.54 | 140.62 | 3740 | 802 |
| Holdout | Default bins | 127.97 | 313.04 | 140.62 | 3738 | 804 |
| Holdout | QuickJS-NG | 257.40 | 613.59 | 265.62 | 4444 | 1594 |
| Holdout | Frozen bins | 129.45 | 315.08 | 140.62 | 3708 | 776 |
| 64 live | AdaptivePool | 109.59 | 289.79 | 125.00 | 3854 | 944 |
| 64 live | Batch bins | 98.71 | 264.02 | 117.19 | 3860 | 968 |
| 64 live | Default bins | 211.75 | 530.75 | 234.38 | 3814 | 880 |
| 64 live | QuickJS-NG | 155.39 | 411.22 | 187.50 | 4586 | 1740 |
| 64 live | Frozen bins | 211.26 | 530.08 | 234.38 | 3844 | 918 |

The first compact probe increased total object-read time by about 8%.
Removing repeated table-shape checks while keeping bounded probing brought
the paired difference to +4.64%. The scalar component group still costs
3.01% more time and 2.85% more cycles. The bulk API cut column time by
36.87%, reducing the entire group by 7.74% in time and 7.45% in cycles.
This benefit requires a consumer that actually needs a contiguous output.
Object access remains slower even in the bulk group.

Keep fixed bins for single signed results. Their paired time moved by
+0.03% on the main group and −0.57% on the holdout. The default won
250 and 252 of 384 cases against QuickJS-NG. Median case ratios to that
reference were 0.615 for multiplication, 0.301 for division and 0.250 for
remainder on the main group. Adaptive retention cost 11.87% more time and
11.33% more cycles than the frozen default. Leave it opt-in.

At 64 live results, the default was 35.54% slower than QuickJS-NG and
lost the multiplication advantage (1.095). The existing batch policy
won 283 cases and restored all three critical advantages (0.600, 0.507,
0.245). It cut time by 53.59% and cycles by 50.34% versus the frozen
default. Observed maximum returned bytes were 1,024 for default,
16,384 for batch and 17,552 for adaptive. Only the adaptive counter
includes dynamic metadata. The adaptive policy also improved the group
but regressed by 28.64% on the equal-width 128-word negation case.

An initial 64-live run showed a 1.735 ratio to frozen on equal-width
128-word OR. A 12-round repeat gave 1.099 and the final eight-round group
gave 0.899. Early slow samples were real. Their cause is unresolved.
No individual case in the final default, Direct, Builder or component
groups exceeded the 15% tolerance. This does not extend to optional
storage substitutions.

### Cost of reuse

| Copy probe | Build ms | Executable code bytes |
| --- | ---: | ---: |
| Frozen Direct | 1155 | 107561 |
| Direct | 989 | 107561 |
| AdaptivePool | 643 | 102677 |
| Vec | 400 | 96917 |
| SmallVec | 759 | 98981 |
| ThinVec | 877 | 99669 |
| QuickJS-NG allocator | 12550 | 565132 |

Rust numbers are medians of three explicit library and executable builds
without incremental compilation. The standard library row compiles only
the driver. The C row includes the full QuickJS-NG translation unit and
support libraries in one build. Code size is the linked PE text section.
Build scopes differ. These data cannot establish a compiler speed ranking.

A lexical count across library source files, excluding drivers, blank lines,
comments and trailing inline test modules, grew from 16,305 to 16,844 lines.
Occurrences of if, for, while, loop, match and switch rose from 1,662 to
1,707. These counts approximate maintenance cost, not cyclomatic complexity.
The memory, sequence and table modules grew from 393, 1,274 and 231 lines
to 634, 1,436 and 388. The adaptive pool itself accounts for 129 lines.
For scale, the full smallvec and thin-vec library entry files had 1,805
and 2,797 non-comment lines, including optional code. The QuickJS-NG
allocator excerpt had 330. The prebuilt standard library source was
unavailable. Scope differences preclude ranking maintainability by line
count alone. No external library was added to the runtime dependency graph.
