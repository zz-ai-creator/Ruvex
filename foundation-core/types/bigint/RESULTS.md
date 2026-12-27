# Independent signed integer operators

This [standalone comparison](README.md) follows the [core optimization policy](../../../docs/evaluation.md#core-optimization-policy).
C is the primary candidate. B is the narrower control. A is the long-term
sign-and-magnitude reference. Previous B and C use the frozen sources from
the [original comparison](MEASUREMENTS.md). The external reference is
QuickJS-NG 0.18.0 with signed shift counts. This scope excludes JavaScript
execution, power, parsing, GC, integration and Test262.

The operations share one result path that trims redundant sign words and
calculates the magnitude budget together. Cancellation copies a fixed inline
block only when an allocated result shrinks to fit. Sign guards on import
use an existing spare half-word where possible. The host chooses how many
released blocks it can retain. Changing these limits does not change a
kernel, the lifetime of a live result or the 32-byte Rust value size on x64.

## Decision

Keep C for standalone work on x64, retain B for comparison, and leave
the default idle capacity unchanged. The time and cycle ratios relative
to previous C are consistent with parity. The main measurable benefits
are lower input retention and fewer allocations when an application opts
into the batch cache. Under the default single-result workload, multiplication,
division and remainder stay ahead of QuickJS-NG across the three input sets.
The most consistent losses are shifts and complement. When many results
remain live, the cache policy has a larger effect than the choice of word size.

All seven drivers, including the batch build, passed 12,288 signed cases
each against Python integer results. Both current word widths also passed
7,120 boundary cases each. Debug and release tests cover limits, independent
release, canonical signs, cancellation, and quotient and remainder order.
The audit covered the driver, result ownership, signed operations and
unsigned kernels. There is no per-case dispatch or operand fingerprint.

## Mixed workload

Windows x64 release builds used the same logical CPU, serialized fresh
processes and reversed order within each pair of rounds. Every case used
three warmup groups. The timed loop builds, consumes and releases independent
results. Each of 16 rounds included 6,702,720 measured operations per build.
CPU time, process cycle counts and peak working set include setup, warmup
and I/O. CPU time is coarse. Cycles per operation divide process cycles by
measured operations. No peak difference alone identifies the allocator.

| Build | Timed ms | CPU ms | Cycles/op | Peak working set KiB | Peak commit KiB |
| --- | ---: | ---: | ---: | ---: | ---: |
| A (sign and magnitude) | 207.81 | 218.75 | 73.14 | 3,776 | 768 |
| Previous B | 213.61 | 218.75 | 75.30 | 3,718 | 778 |
| B (u32) | 213.43 | 218.75 | 75.38 | 3,738 | 804 |
| Previous C | 203.15 | 203.12 | 71.60 | 3,708 | 770 |
| C (u64) | 202.29 | 218.75 | 71.51 | 3,736 | 802 |
| QuickJS-NG | 376.07 | 390.62 | 131.26 | 4,442 | 1,588 |

The following ratios use the median of **paired** C / reference totals,
which can differ from the ratio of the separate medians above. The pointwise
95% percentile intervals use 10,000 resamples of complete rounds (seed
391889). No simultaneous or suite-wide inference is made.

| Reference | Time ratio [interval] | Process cycle ratio [interval] |
| --- | ---: | ---: |
| Previous C | 1.0028 [0.9907, 1.0078] | 1.0010 [0.9905, 1.0093] |
| B (u32) | 0.9492 [0.9442, 0.9528] | 0.9517 [0.9439, 0.9578] |
| A (sign and magnitude) | 0.9778 [0.9700, 0.9825] | 0.9783 [0.9694, 0.9829] |
| QuickJS-NG | 0.5390 [0.5353, 0.5411] | 0.5447 [0.5422, 0.5474] |

### Shared load and replication

These are shared-host results. An incomplete run stopped for low available
memory and contributed no observations. Two complete 16-round process
batches followed. At process start, build tools were detected in 10 of 96
samples in the first batch and 52 of 96 in the full repeat used above.
Both batches are retained. The first gave time and cycle ratios of 1.0036
and 1.0058 against previous C, and 0.5364 and 0.5429 against NG. The paired
median CPU time ratio against previous C was 1.0 in both. Separate medians
can differ by a timer tick. No claim of reduced CPU time versus previous C
is justified.

The three shorter one-result runs had no compiler detections at sampled
process boundaries. Their paired time ratios against previous C were
1.0090, 1.0026 and 1.0002. Cycle ratios were 1.0092, 1.0018 and 0.9976.
All were inside the 5% budget. Process sampling cannot establish isolation.
The first run of the third seed overlapped builds and was repeated in
full. Its case medians were 0.9956 versus previous C and 0.8583 versus NG.

## Operations

Ratios below one favor C. Each case uses its paired median. Each operator
uses the median of 32 case ratios. The last row weights all 384 cases
equally. It answers a different question than the repetition-weighted mix.
The three input sets use seeds 74461, 391889 and 971723 with 24, 16 and 16
rounds at scale 3. The third seed was reserved for the final implementation.
The last column counts observed faster cases on the first seed only.

| Operation | C / previous | Replication | Fresh inputs | C / NG | Replication | Fresh inputs | Faster than NG |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| add | 0.9994 | 0.9951 | 0.9950 | 0.8929 | 0.9209 | 0.9156 | 22 |
| sub | 0.9978 | 0.9944 | 0.9919 | 0.8988 | 0.9053 | 0.9087 | 22 |
| mul | 1.0275 | 1.0190 | 1.0222 | 0.6423 | 0.6494 | 0.6543 | 25 |
| div | 1.0135 | 1.0072 | 1.0045 | 0.3110 | 0.3142 | 0.3162 | 32 |
| rem | 1.0045 | 0.9996 | 1.0000 | 0.2679 | 0.2741 | 0.2722 | 32 |
| neg | 1.0474 | 1.0305 | 1.0317 | 0.8048 | 0.8143 | 0.8260 | 30 |
| and | 0.9939 | 0.9890 | 0.9771 | 1.0763 | 1.0892 | 1.0880 | 15 |
| or | 0.9886 | 0.9811 | 0.9772 | 0.9960 | 1.0099 | 1.0034 | 16 |
| xor | 0.9916 | 0.9811 | 0.9792 | 1.1028 | 1.1123 | 1.1128 | 11 |
| not | 1.0050 | 0.9905 | 1.0040 | 1.2408 | 1.2603 | 1.2689 | 10 |
| shl | 1.0608 | 1.0575 | 1.0557 | 1.1659 | 1.1749 | 1.2279 | 11 |
| shr | 1.0360 | 1.0325 | 1.0423 | 1.1961 | 1.2229 | 1.2416 | 11 |
| all | 1.0064 | 1.0009 | 1.0019 | 0.8446 | 0.8745 | 0.8506 | 237 |

The 5% alert with at least 75% slower pairs flagged 49, 38, 41 cases
respectively. 32 were flagged on all three sets. The per-case maxima
against previous C were 1.1018, 1.0919, 1.1012.
The repeated alerts comprised 16 left shifts, seven right shifts, six
negations and three multiplications. Their primary median paired cost
increase was 1.91 ns per operation, with a maximum of 2.66 ns. No case
crossed the 15% review threshold. The slowest relative result versus NG
was `shr-5-mixed` at 2.024 times NG. These costs remain visible even
though the overall and critical-operator budgets were met.

Observed comparisons are diagnostics. They are not verified individual
speedup claims. Equal and mixed widths also vary signs. The results cannot
isolate a sign effect.

## Independent result lifetimes

With 8 or 64 results live, each of 16 mirrored rounds used scale 2 and seed
74461. The optional batch cache holds up to 64 idle blocks in each of the
same four bins. The host clears its idle cache at each case boundary.

| Live | Build | Timed ms | Cycles/op | Peak working set KiB | Time / NG | Multiplication / NG | Division / NG | Remainder / NG |
| ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 8 | Previous C | 94.01 | 86.69 | 3718 | 0.7107 | 0.6424 | 0.4874 | 0.2871 |
| 8 | C (u64) | 95.06 | 87.88 | 3738 | 0.7073 | 0.6465 | 0.5005 | 0.2788 |
| 8 | C with batch cache | 84.34 | 78.29 | 3742 | 0.6404 | 0.6365 | 0.5107 | 0.2695 |
| 8 | QuickJS-NG | 132.74 | 121.50 | 4444 | 1.0000 | 1 | 1 | 1 |
| 64 | Previous C | 197.57 | 183.46 | 3856 | 1.4137 | 1.1456 | 0.6869 | 0.4587 |
| 64 | C (u64) | 194.09 | 180.64 | 3858 | 1.3946 | 1.1559 | 0.6797 | 0.4581 |
| 64 | C with batch cache | 93.86 | 92.03 | 3870 | 0.6682 | 0.6152 | 0.5299 | 0.2717 |
| 64 | QuickJS-NG | 139.52 | 136.79 | 4584 | 1.0000 | 1 | 1 | 1 |

The first and repeat 8-result batches gave batch / default time ratios
of 0.9127 and 0.8945. With 64 results the ratios were 0.4746 and 0.4711.
The cycle ratio at 64 was 0.5013 on repeat. Both pairs of batches had
build overlap. These are aggregate time ratios. The equal-weight case
median for 8 results was 1.0041 on repeat, so larger bins do not improve
every lifetime or operation. With 64 results, default C was slower than
NG and also lost on multiplication, as did previous C. The batch cache
restored the multiplication lead for this stress workload.

Allocation counts are separate untimed observations over one warm group
per case after a cold group. They exclude parsing, the harness retention
array and process startup. NG logical requests have different boundaries
from Rust allocator calls and are not compared as allocator counts.

| Live results | C allocations | Batch allocations | C peak idle B | Batch peak idle B | Maximum live result storage B |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 32 | 32 | 256 | 256 | 1,024 |
| 8 | 396 | 256 | 1,024 | 2,048 | 8,192 |
| 64 | 14,536 | 2,048 | 1,024 | 16,384 | 65,536 |

Previous C had the same allocation counts as default C. The per-case idle
maxima differ from the sum of all four capacities. Maximum idle payload
is 3,328 bytes by default and 30,720 bytes for the bulk configuration.
Metadata grows by 209 pointer slots per cache. Both retain only released
results. Keep the larger cache optional.

The import check used inputs of repeated 32-bit words with value 123 and
both signs. For 8, 16 and 32 words, retained C payload fell from 64, 128
and 256 bytes to 32, 64 and 128 bytes. With 64 and 128 words it fell from
264 and 520 bytes to 256 and 512 bytes. A high sign bit can still require
extra space. This change is outside the timed arithmetic loop.

## Complexity

The [original counting scope](MEASUREMENTS.md#machine-code-and-source-scope)
is unchanged. Operation and support lines count selected function bodies
without comments or blank lines. Support includes normalization, allocation
and budget checks. It excludes the 60 lines of shared idle-cache functions
in B and C, the drivers and import/export. Control keywords are a structural
proxy. Map spans miss inlined code and include padding. The C driver links
a larger runtime. Neither byte measure isolates the exact instruction cost
of a single operator.

| Build | Operation lines | Including support | Functions | Controls | Whole text bytes | Selected map spans B |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A (sign and magnitude) | 1120 | 1471 | 58 | 209 | 215,240 | 66,960 |
| Previous B | 433 | 566 | 44 | 79 | 148,072 | 24,688 |
| B (u32) | 433 | 566 | 43 | 80 | 147,976 | 24,496 |
| Previous C | 397 | 535 | 42 | 73 | 149,336 | 25,696 |
| C (u64) | 397 | 530 | 41 | 73 | 149,368 | 25,456 |
| QuickJS-NG | 478 | 578 | 31 | 87 | 766,780 | 5,136 |

The final extraction reduced the selected map spans by 240 bytes compared
with previous C and by 2,688 bytes compared with the intermediate inline
version. The whole executable text grew by 32 bytes over previous C. This
misses the exploratory goal of reducing both size measures. Extracting the
entire result finalizer instead reduced code further but cost about 11%
in the development mix and was rejected.

The intermediate inline version measured 0.9960 and 0.9972 versus previous
C on mixed time and cycles. Its whole text was 152,248 bytes, its selected
span was 28,144 bytes, and 47 cases triggered the 5% alert on both initial
seeds. The final version keeps a single helper for moving shrinking results
inline. The choice favors code size over a sub-percent timing difference.

## Counterexample and repeatability

The ordinary generator orders magnitudes so that division always has a
nonzero quotient. A separate 96-case test covers a smaller dividend with
equal input width, close and distant values, and either dividend sign.
Removing the pre-comparison increased median division and remainder times
to 2.18 and 1.63 times previous C in a diagnostic run. Keep the shared
pre-comparison. Avoiding unnecessary scratch also limits the cost of zero
quotients. The final repeat uses 16 rounds, seed 528199 and scale 1.

The resulting C / previous ratios are 1.0200 for division and 0.9688 for remainder.

Each variant must use a separate Cargo target and build directory. During
exploration two different source trees produced a reused library. Those
comparisons were discarded and the variants rebuilt separately. Rebuilding
the two frozen controls reproduced their measured text hashes.

Use the [build instructions](README.md#reproduction) and the same QuickJS-NG
driver. For the primary, replication and fresh runs, add the two controls
in the order shown. For the retained groups prepend the batch control.
Keep the executables on the same logical CPU. Process counters require
host instrumentation. The CSV driver measures the timed loop and validates
the full result against Python. For the mixed workload use seed 74461,
scale 5 and 16 rounds with one result. For the other retention stress
group change the live count from 64 to 8.

```text
python -B ../../tools/signed_compare.py A B C NG --control previous-c OLD_C --control previous-b OLD_B --control batch BATCH_C --check --seed 952681
python -B ../../tools/signed_compare.py A B C NG --control previous-c OLD_C --control previous-b OLD_B --seed 74461 --rounds 24 --scale 3
python -B ../../tools/signed_compare.py A B C NG --control previous-c OLD_C --control previous-b OLD_B --seed 391889 --rounds 16 --scale 3
python -B ../../tools/signed_compare.py A B C NG --control previous-c OLD_C --control previous-b OLD_B --seed 971723 --rounds 16 --scale 3
python -B ../../tools/signed_compare.py A B C NG --control batch BATCH_C --control previous-c OLD_C --control previous-b OLD_B --seed 74461 --rounds 16 --scale 2 --live 64
```
