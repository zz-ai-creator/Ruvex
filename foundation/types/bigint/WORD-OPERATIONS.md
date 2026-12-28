# Signed shifts, bitwise operations and result lifetime

Keep the u64 two's complement implementation (C) and the existing default
cache. The [previous C](RESULTS.md) and the [earlier C](MEASUREMENTS.md)
are separate frozen controls. B builds the same kernels with u32 words.
The external reference is QuickJS-NG 0.18.0 with signed shift counts.
This [standalone experiment](README.md) measures native BigInt operations.
It excludes JavaScript execution, powers, VM integration and Test262.

## Decision under the [optimization policy](../../../docs/evaluation.md#core-optimization-policy)

* **P0**. All timed outputs matched Python integers. [Boundary tests](tests/word_contracts.rs)
  also exercise signed count reversal, saturation, cancellation, sign guards
  and dirty recycled storage. Both word sizes retain independent result
  ownership, 32-byte values on x64 and the same magnitude budgets.
* **P1**. [Signed operations](src/words.rs) share adjacent word pairs for
  both shift directions. Addition, subtraction and binary logic split the
  common range from one sign-extended tail. Negation stops propagating
  carry at the first nonzero word. [Count decoding](src/lib.rs) reads
  the sign and direction once. [Storage](../../runtime/memory/src/owned.rs) allows the
  compiler to inline destruction across crate boundaries. Allocation
  stays outside the arithmetic kernels.
* **P2**. The paired median fell 4.89% for elapsed time and 4.88% for
  process cycles. Both improved in all 16 pairs.
* **P3**. Multiply, divide and remainder remained faster than QuickJS-NG
  on all four ordinary input sets. The separate high-retention result
  for multiplication is below.
* **P4**. The primary matrix has 22 slower cases against previous C. The
  largest increase was 2.80% for `not-4-mixed`. No case crossed 15%.
* **P5**. The 64-result workload still favors a larger cache. Its retention
  cost makes that choice appropriate only when the host opts in.
* **P6**. No width-specific dispatch, literal-specific cases or new
  allocation classes were added. Separate logic dispatch and broader
  inlining of cache operations lost time in screening and were discarded.

## Persistent regressions

The previous comparison flagged 32 cases across seeds 74461, 391889 and
971723. An alert requires a median ratio above 1.05 and slower results in
at least 75% of pairs. A persistent alert must repeat on all three seeds.
Only 17 of the 32 reproduced when both frozen controls ran again. Timing
variation accounts for some uncertainty in the original list.

All 32 improved against previous C on each matched seed, with at least
75% of pairs faster per seed. All 32 also improved by median on the new
seed 3913971. Across the three matched seeds, the median case ratio was
0.9147 against previous C and 0.9705 against earlier C. Relative to earlier
C, 29 were faster. The remaining ratios were 1.006 for `mul-7-mixed`,
1.007 for `mul-7-equal` and 1.003 for `shl-7-mixed`. None of the 384
cases triggered persistent alerts against either frozen control. The
multiplication kernel itself did not change.

## Primary matrix

Each operator has 32 cases. A ratio below one favors the numerator.
Take the median of paired elapsed ratios per case, then the median across
cases. The last two columns count cases with a ratio below one.

| Operation | C / previous C | Previous C / NG | C / NG | Faster than previous C | Faster than NG |
| --- | ---: | ---: | ---: | ---: | ---: |
| add | 0.9682 | 0.9167 | 0.8834 | 31 | 25 |
| sub | 0.9661 | 0.8971 | 0.8832 | 32 | 24 |
| mul | 0.9846 | 0.6434 | 0.6278 | 29 | 26 |
| div | 0.9773 | 0.3127 | 0.3066 | 26 | 32 |
| rem | 0.9699 | 0.2692 | 0.2511 | 31 | 32 |
| neg | 0.9011 | 0.8115 | 0.7262 | 32 | 32 |
| and | 0.9621 | 1.0799 | 1.0364 | 31 | 16 |
| or | 0.9590 | 1.0044 | 0.9496 | 32 | 17 |
| xor | 0.9679 | 1.0961 | 1.0711 | 30 | 11 |
| not | 0.9771 | 1.2429 | 1.2443 | 24 | 10 |
| shl | 0.9159 | 1.2048 | 1.1268 | 32 | 13 |
| shr | 0.9078 | 1.2231 | 1.1365 | 32 | 13 |
| all | 0.9644 | 0.8451 | 0.8146 | 362 | 251 |

C still trails NG on 133 cases. The widest gap was `shr-5-mixed` at 2.035
times NG. Complement had the largest operator median gap. Across the four
seeds, C was faster than NG on 246 to 251 cases, up from 233 to 235 for
previous C. A case count is diagnostic and gives every case equal weight.

## Mixed workload

Each process makes 6,702,720 measured calls across the same 384 cases.
The elapsed total sums timed loops with the original repetition counts.
CPU time, cycles and memory cover the process including setup and I/O.
Cycles per call divide those process cycles by measured calls. Windows
CPU time has coarse resolution. Each column shows independent medians.

| Build | Timed ms | CPU ms | Cycles per call | Peak working set KiB | Peak commit KiB |
| --- | ---: | ---: | ---: | ---: | ---: |
| Previous C | 204.99 | 218.75 | 72.39 | 3,724 | 792 |
| C | 194.28 | 203.12 | 68.67 | 3,732 | 796 |
| B | 207.53 | 218.75 | 73.10 | 3,736 | 800 |
| A | 208.52 | 218.75 | 73.52 | 3,776 | 770 |
| QuickJS-NG | 386.43 | 398.44 | 134.78 | 4,470 | 1,576 |

Pairing each round before taking the median yields C / NG ratios of
0.5063 for time and 0.5128 for cycles. C / previous C was 0.9511 for
time and 0.9512 for cycles. The respective 95% bootstrap intervals were
0.9425–0.9624 and 0.9421–0.9662 over 10,000 resamples of paired rounds.
The 8 KiB working set increase is too small to claim a memory change.

The host was shared. Build activity was detected at 93 of 96 process
starts. The intervals describe sampling variability within this run and
cannot account for systematic scheduling effects. Four separate scale 3
runs also favored C over previous C on time and cycles.

## Retention and boundary checks

The table uses paired process ratios, with identical cache settings before
and after. Allocation counts are separate untimed measurements of one
warm group per case, summed over all 384 cases. Both C versions produced
identical counts within each policy.

| Live | Policy | Time / previous | Cycles / previous | Time / NG | Cycles / NG | Warm allocations |
| ---: | --- | ---: | ---: | ---: | ---: | ---: |
| 1 | Default | 0.9511 | 0.9512 | 0.5063 | 0.5128 | 32 |
| 8 | Default | 0.9590 | 0.9622 | 0.6912 | 0.6972 | 396 |
| 8 | Batch | 0.9508 | 0.9557 | 0.6388 | 0.6499 | 256 |
| 64 | Default | 0.9814 | 0.9807 | 1.3773 | 1.3008 | 14,536 |
| 64 | Batch | 0.9602 | 0.9649 | 0.6399 | 0.6493 | 2,048 |

At 64 live results, default multiplication took 1.100 times NG, compared
with 1.148 previously. Division and remainder took 0.654 and 0.463 times
NG. Batch multiplication took 0.605 times NG. The existing batch policy
can retain 30,720 idle payload bytes versus 3,328 by default. The largest
observed idle payload after one 64-result group was 16,384 versus 1,024
bytes. Peak live result payload reached 65,536 bytes with either policy.
NG allocator events have different semantics. Process memory is reported
above for comparison.

The [boundary generator](../../tools/signed_compare.py) covers signed and oversized counts,
whole words, uneven lengths, cancellation and sparse values. Of 540 cases,
518 and 513 were faster than previous C on seeds 517331 and 185501.
The respective median ratios were 0.9545 and 0.9584 against previous C,
and 1.0968 and 1.0977 against NG. The separate 96 smaller-dividend cases
had a median of 0.9710 against previous C. The largest increase there
was 13.18% for `rem-64-1-near`. It warrants monitoring.

## Code cost

| Build | Kernel lines | With support | Functions | Control keywords | Whole .text bytes | Selected symbol spans in bytes |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Previous C | 397 | 530 | 41 | 73 | 149,368 | 25,456 |
| C | 408 | 541 | 42 | 75 | 147,704 | 23,856 |
| B | 445 | 578 | 44 | 82 | 146,216 | 22,976 |
| QuickJS-NG | 478 | 578 | 31 | 87 | 766,780 | 5,136 |

C adds one shared helper and 11 source lines. Whole executable text fell
1.11% and selected symbol spans fell 6.29%. Counts follow the
[previous scope](RESULTS.md), excluding comments, blanks, import and
export code, drivers and 60 shared cache lines. Support includes budget
checks, normalization and allocation. Control keywords are a proxy for
complexity. Map spans include alignment and miss inlined code. The NG
executable includes more runtime code, so its text size cannot isolate
the arithmetic library.

## Reproduction

Use the [release builds and driver](README.md#reproduction) on Windows
x64 with rustc 1.95.0 and MSVC. Freeze each control in its own target
directory. Pin one process at a time to the same logical CPU. Shuffle
the cases and executables for each pair and reverse both orders on the
second run. Use 24 rounds for seed 74461 and 16 for the other three
ordinary seeds at scale 3. Use seed 74461 with 16 rounds at scale 5 for
mixed totals and scale 2 for 8 or 64 live results. Boundary checks use
16 rounds at scale 1. Process counters and allocation instrumentation
require separate host measurements. The portable driver checks complete
results and reports loop timings.

```text
python -B ../../tools/signed_compare.py A B C NG --control previous OLD_C --control earlier EARLIER_C --control previous-b OLD_B --seed 74461 --scale 3 --rounds 24
python -B ../../tools/signed_compare.py A B C NG --control previous OLD_C --word-boundaries --seed 517331 --scale 1 --rounds 16
python -B ../../tools/signed_compare.py A B C NG --control previous OLD_C --control batch BATCH_C --control previous-batch OLD_BATCH_C --seed 74461 --live 64 --scale 2 --rounds 16
```
