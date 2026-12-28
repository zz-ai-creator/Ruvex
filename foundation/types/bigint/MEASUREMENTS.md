# Native integer comparison

The [standalone probes](README.md) measure independently owned results on Windows x64.
C is the strongest candidate here. It used 2.8% less time and 2.8% fewer cycles
than A by median paired ratios in the mixed workload. B used 4.1% more time
and 4.2% more cycles. The existing sign-and-magnitude implementation remains
unchanged. These measurements cover twelve operators. They do not establish a
full BigInt replacement, engine speed or a new ECMAScript conformance score.

## Matched inputs

The control is the previously measured sign-and-magnitude source, including the
block cache. The SHA-256 hashes of its main integer file and block allocator are
`af4fca786db78227319f9e3222727fa2ad5180faf179f187bf05a51b3cd89b40` and
`e88535142a272117f7e5da790b46ce37e2d953b62cfe038b4160043c043b22fd`.
The three Rust executables use the same driver and block lifetime. A ten-round
control found a 0.997 median time ratio for the rebuilt baseline against the
preserved executable. The C source is QuickJS-NG 0.18.0 with `quickjs.c`
SHA-256 `4b34e47580807d436ecf848c68d5d1e332de8e8fb14700b1b02a6dd296b2c248`.
NG uses u32 two's complement limbs. Its measured shifts include count decoding.
Predecoding decreased the reference cost by about 3% in the shift control.

The [input generator](../../tools/integer_pairs.py) uses 16 widths from 1 to 128
32-bit magnitude words, equal and mixed widths, and 12 operations. Width and
sign vary together in this matrix. A width comparison cannot isolate sign cost.
A sample warms up for three groups, times construction, low-word consumption
and destruction, and separately verifies the full result. Each arm runs in a
fresh process. The order of arms and cases reverses on every second round.

The main sample used 24 rounds with seed 74461 and three times the base counts.
A second sample used seed 904019 for 16 rounds. No compiler processes were
observed at their sampling boundaries. Earlier runs overlapping functional
builds are excluded from these tables. The figures are specific to this target
and input distribution.

## One live result

Each ratio is the median of per-case medians of paired times. Smaller is faster.
The win count is the number of cases strictly below NG, without a significance
threshold. The last columns compare directly with A. Ratios of medians need
not reproduce these paired measurements.

| Operation | A / NG | B / NG | C / NG | B / A | C / A |
| --- | ---: | ---: | ---: | ---: | ---: |
| Add | 1.001 | 1.004 | 0.920 | 0.986 | 0.918 |
| Subtract | 0.896 | 1.003 | 0.922 | 0.986 | 0.918 |
| Multiply | 0.700 | 0.662 | 0.627 | 0.946 | 0.923 |
| Divide | 0.268 | 0.287 | 0.316 | 1.091 | 1.014 |
| Remainder | 0.277 | 0.262 | 0.275 | 0.996 | 0.879 |
| Negate | 0.680 | 0.806 | 0.791 | 1.132 | 1.103 |
| AND | 1.229 | 1.099 | 1.130 | 0.913 | 0.907 |
| OR | 1.216 | 1.041 | 1.031 | 0.896 | 0.884 |
| XOR | 1.298 | 1.155 | 1.122 | 0.921 | 0.915 |
| NOT | 1.144 | 1.273 | 1.283 | 1.168 | 1.193 |
| Shift left | 1.148 | 1.227 | 1.138 | 1.000 | 1.002 |
| Shift right | 1.290 | 1.243 | 1.211 | 0.907 | 0.952 |
| All 384 | 0.883 | 0.933 | 0.875 | 0.994 | 0.957 |
| Wins over NG | 225 | 221 | 235 | | |
| Second seed wins over NG | 226 | 218 | 238 | | |
| Wins over NG on both seeds | 222 | 216 | 235 | | |

Multiplication won 24, 24 and 25 of 32 cases for A, B and C. Each build won
all 32 quotient and remainder cases on the first seed. B lost two quotient
cases on the second seed. C won all 64 quotient and remainder cases again.
C's equal-width quotient ratio to A was 1.022 and its mixed-width ratio was
0.956. At 128 versus 64 words, C took 1,810 ns and A took 3,829 ns.
C still lost seven short multiplications against NG at widths 1, 3, 4 and 5.
Most other deficits were in bitwise operations and shifts. C regressed by
over 15% against A in 83 individual cases despite its mixed-workload gain.

An additional sensitivity check used eight fresh seeds with six rounds each.
Some functional builds overlapped this check. Across 256 case/seed pairs per
operation, C beat NG 203 times for multiplication and 256 times each for
quotient and remainder. B won 190, 239 and 252 times. The median B quotient
was slower at mixed widths 15 and 17. The direction of the small difference
at width 32 varied. These observations give no reason to encode specific
operand lengths in the execution path.

## Process and allocation costs

Each row is the median of twelve processes with 6,702,720 timed operations
per process, one live result, five times the base counts and mirrored order.
The timed column sums measured intervals. CPU time, process cycles and peak
memory include process startup, input conversion, warmup and result checks.
Process CPU time is coarsely quantized. The cycle count is more useful for
nearby builds. No compilers were observed at the process boundaries. Relative
changes in the introduction use medians of paired ratios, not division of
the independently aggregated columns.

| Build | Timed ms | CPU ms | Process cycles / op | Peak working set KiB | Peak commit KiB |
| --- | ---: | ---: | ---: | ---: | ---: |
| A | 206.18 | 218.75 | 73.24 | 3,784 | 774 |
| B | 213.37 | 218.75 | 75.78 | 3,708 | 772 |
| C | 201.38 | 203.13 | 71.61 | 3,706 | 774 |
| NG | 374.13 | 390.63 | 131.49 | 4,448 | 1,596 |

Separate allocation counters measured one cold group followed by one warm
group per case. These totals count requested heap allocations across 384 cases.
They exclude fixed inline bytes and stack scratch. With one live result the
maximum requested payload including concurrent temporaries was 1,024 bytes
for A, B and C. The NG observer bypasses its arena and sees 512 logical requests,
112 resizes and a maximum of 1,048 bytes. These logical counts cannot be used
as a count of platform allocations in the timed NG run.

| Live results | A cold / warm | B cold / warm | C cold / warm | A / NG | B / NG | C / NG |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 321 / 26 | 279 / 32 | 285 / 32 | 0.883 | 0.933 | 0.875 |
| 8 | 2,554 / 338 | 2,218 / 386 | 2,224 / 396 | 0.905 | 0.944 | 0.924 |
| 64 | 20,418 / 15,974 | 17,730 / 14,454 | 17,736 / 14,536 | 2.207 | 2.075 | 1.949 |

The 8- and 64-result runs used ten rounds at twice the base counts. The default
bins retain 24, 12, 8 and 3 blocks for payloads of 32, 64, 128 and 256 bytes.
A separate twelve-round experiment kept 64 live results and changed only
the bin limits to 64 each in isolated builds. The table shows observed
maximum idle bytes for one case, not total capacity if all bins are full.

| Build | Default / NG | Enlarged / NG | Multiply / NG default → enlarged | Idle bytes default → enlarged |
| --- | ---: | ---: | ---: | ---: |
| A | 2.222 | 0.862 | 1.206 → 0.679 | 1,152 → 17,408 |
| B | 2.039 | 0.906 | 1.111 → 0.630 | 1,024 → 16,384 |
| C | 1.941 | 0.870 | 1.143 → 0.606 | 1,024 → 16,384 |

The default retained capacity matters more than word width for this batch.
The larger cache remains a control. No production limit was increased.

## Machine code and source scope

PE `.text` is the entire executable section's virtual size. The symbol estimate
sums deduplicated MSVC map spans to the next symbol or section contribution
end for selected operations and support functions. It includes alignment
and named cleanup, misses code inlined into callers, and cannot isolate
unrelated paths compiled inside a shared function. The NG executable links
a broader runtime. Its signed-count probe and map rebuild had identical
`.text` hashes. Neither column gives an exact standalone kernel size.

| Build | Whole .text bytes | Selected symbol span bytes | Operation lines | With support | Functions | Control keywords |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 215,240 | 66,960 | 1,120 | 1,471 | 58 | 209 |
| B | 148,072 | 24,688 | 433 | 566 | 44 | 79 |
| C | 149,336 | 25,696 | 397 | 535 | 42 | 73 |
| NG | 766,780 | 5,136 | 478 | 578 | 31 | 87 |

The source inventory counts nonblank, noncomment lines in selected functions,
including dispatch and word operations. Support adds storage, normalization,
budgets and shift adapters. The final two columns refer to this supported scope.
Control counts include conditions, loops, matches, switches and C ternaries.
Match arms and Rust error propagation are excluded. This is a maintenance
indicator, not cyclomatic complexity or a hardware branch count. It excludes
test and driver code, imports, export formatting, unrelated APIs, standalone
power routines, idle cache management and platform allocation. Shared A
functions still contain branches for other storage policies. Both candidates
together require 588 supported lines, plus 60 lines of idle-cache functions.
Different support requirements and compilers limit cross-language comparisons.

## Interpretation

Keep C as the next x64 research candidate and B as a portable comparison.
The architecture retains one slice implementation per operation and keeps
temporary and result allocation outside arithmetic loops. The owner callback
still supports independent, cross-thread destruction. The measurements do
not isolate instruction-cache misses or the cost of the callback itself.
Adoption requires separate evidence for heavily retained results, short
products, negation, NOT and other targets. No VM integration was performed.
