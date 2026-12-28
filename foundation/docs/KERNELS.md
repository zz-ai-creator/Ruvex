# Foundation consumer evaluation

[Runtime boundary](FROZEN.md) · [Previous measurements](REGRESSION.md)

The standalone reference is `e7fb97f`. Keep the Runtime inventory unchanged.
Use general release builds, paired reverse orders and identical driver inputs.
Use the equal weight geometric mean of each seed and layout on the 2,048-item
system driver. Track elapsed time and process cycles independently (5%).
Check independent complement multiply, divide and remainder (10%) and review
rows over 15%. Report the 64-live and magnitude controls separately. Keep
the existing three floating power differences outside the matching run.
Use 271828183 and 391889 for primary pairs and separate seeds for review.

| Owner | Storage choice | Control |
| --- | --- | --- |
| Decimal parser | InlineVec for short input, StdVec for long input, caller ReusableVec for repeated parsing | Same strings and input budget |
| Strong roots | Explicit caller ReusableVec across collections, bounded list for one-shot calls | Same validation and reachability |
| Immutable payload | Flat for independent ownership, Direct block pool for scoped spills | Same unit sequence, report retained storage |
| Symbol registry | Ordered StdVec with borrowed registration | Keep the owning entry point and UTF-16 ordering |
| Big integers | Independent result blocks with bounded reuse | One and 64 live results |
| Property and collection indexes | Runtime tables, existing sequence owners | Same insert, edit, scan and release order |

Caller reuse changes the lifetime of temporary capacity and is measured separately.

## Execution controls

Use the same executable path, working directory and arguments for each
matched native comparison, except for driver-specific mode switches.
Stage one binary at a time in a private temporary directory. Verify its
SHA-256 against the original before starting each child. File copying
and hashing are outside all timed regions. For drivers that also expose
group selection, repeat outliers with a fresh process per group.

The original path-length control used identical inputs and unmodified
binaries. In the combined consumer driver, the candidate/reference time
ratio for constructing a 16-entry Map was 2.935 with one length assignment
and 0.343 when the lengths were exchanged. Both binaries ran from the same
directory. Giving both the identical executable path produced 1.019.
In fresh Map-only processes the corresponding ratios were 1.016, 1.007 and
0.975. This demonstrates sensitivity to launch conditions, without isolating
the allocator or another platform mechanism as the cause. The tables below
use the fixed-path runs only.

## Results

The 2,048-item mixed workload passed both 5% limits. It used 0.953× the reference time and
0.970× the process cycles. The reverse-order review with seeds
77393 and 113777 measured 0.993× and 0.974×.
All ratios are candidate divided by reference. Smaller is better.
These are component measurements on Windows x86-64, with serial timing
on one logical processor and concurrent functional builds. They do not
measure a VM, script throughput or conformance.

Both Rust builds used locked offline release dependencies and
`diagnostic-general`. Standalone consumer probes used optimized rustc.
QuickJS-NG 0.18.0 used optimized native C drivers. Primary measurements
use eight rounds and holdouts use four. Each pair reverses execution order.
The columns show medians in reference / candidate / QuickJS-NG order.
Ratios use paired samples before aggregation. A dash means no matched
reference. Timed regions exclude setup. CPU and peak process counters
include setup, validation and teardown. Within each driver family, times
and cycles sum across processes and memory uses the largest peak.
Short CPU times are sensitive to clock granularity. The primitive
probe launches three Rust processes versus one C process.

| Driver | Time ms | CPU Mcycles | CPU ms | Peak working set KiB | Peak commit KiB | vs reference | vs NG |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| array_group | 67.34 / 68.77 / 91.12 | 222.23 / 227.57 / 229.63 | 93.75 / 93.75 / 93.75 | 19476.00 / 19476.00 / 24404.00 | 17646.00 / 17644.00 / 21724.00 | 1.028 | 0.758 |
| buffer_storage | 4.49 / 4.49 / 4.69 | 21.80 / 21.74 / 24.90 | 15.62 / 0.00 / 15.62 | 4452.00 / 4452.00 / 5328.00 | 1924.00 / 1924.00 / 2172.00 | 1.000 | 0.948 |
| collections | 44.00 / 41.51 / – | 214.11 / 204.08 / – | 93.75 / 93.75 / – | 3948.00 / 3944.00 / – | 964.00 / 960.00 / – | 0.945 | – |
| complement:1 | 83.30 / 85.02 / 164.60 | 209.02 / 213.57 / 399.44 | 93.75 / 93.75 / 171.88 | 3720.00 / 3726.00 / 4450.00 | 786.00 / 788.00 / 1576.00 | 1.016 | 0.518 |
| complement:64 | 210.55 / 207.08 / 150.22 | 529.01 / 518.73 / 397.87 | 234.38 / 218.75 / 171.88 | 3862.00 / 3862.00 / 4598.00 | 958.00 / 956.00 / 1734.00 | 1.006 | 1.389 |
| consumers | 135.83 / 136.25 / – | 325.72 / 326.36 / – | 140.62 / 140.62 / – | 4338.00 / 4330.00 / – | 1752.00 / 1750.00 / – | 1.005 | – |
| dictionary | 100.74 / 103.37 / 124.76 | 302.10 / 302.94 / 344.10 | 140.62 / 132.81 / 156.25 | 10164.00 / 10164.00 / 12612.00 | 8714.00 / 8706.00 / 10346.00 | 1.023 | 0.808 |
| field_mutation | 157.14 / 154.52 / 119.64 | 447.79 / 443.12 / 330.50 | 203.12 / 187.50 / 140.62 | 33008.00 / 33006.00 / 12612.00 | 31364.00 / 31362.00 / 10348.00 | 1.016 | 1.278 |
| flexible | 124.45 / 123.89 / 118.41 | 353.69 / 355.29 / 326.09 | 156.25 / 156.25 / 140.62 | 9212.00 / 9212.00 / 12612.00 | 6740.00 / 6740.00 / 10350.00 | 1.007 | 1.049 |
| integer_number | 15.19 / 14.92 / 8.32 | 84.54 / 82.66 / 56.30 | 39.06 / 31.25 / 31.25 | 3744.00 / 3742.00 / 4332.00 | 860.00 / 858.00 / 984.00 | 0.968 | 1.766 |
| integers:1 | 97.70 / 98.11 / 172.88 | 243.48 / 244.35 / 419.17 | 109.38 / 109.38 / 187.50 | 3868.00 / 3868.00 / 4450.00 | 804.00 / 806.00 / 1578.00 | 0.998 | 0.566 |
| integers:64 | 254.44 / 253.02 / 168.47 | 636.84 / 633.76 / 444.13 | 273.44 / 273.44 / 187.50 | 3942.00 / 3940.00 / 4598.00 | 904.00 / 898.00 / 1736.00 | 0.997 | 1.483 |
| mixed_order | 123.25 / 115.87 / – | 321.03 / 303.32 / – | 140.62 / 125.00 / – | 3920.00 / 3920.00 / – | 1360.00 / 1368.00 / – | 0.940 | – |
| number_predicates | 4.13 / 4.04 / – | 20.54 / 20.72 / – | 15.62 / 15.62 / – | 3580.00 / 3580.00 / – | 710.00 / 710.00 / – | 0.999 | – |
| operand_delivery | 65.82 / 66.74 / – | 169.60 / 171.89 / – | 78.12 / 78.12 / – | 3656.00 / 3656.00 / – | 732.00 / 728.00 / – | 1.005 | – |
| ordered_storage:0 | 37.23 / 38.20 / 48.74 | 104.69 / 106.84 / 131.98 | 46.88 / 46.88 / 62.50 | 6734.00 / 6734.00 / 9014.00 | 4286.00 / 4286.00 / 5892.00 | 1.008 | 0.768 |
| ordered_storage:1 | 30.29 / 30.37 / 48.32 | 85.69 / 85.30 / 130.26 | 31.25 / 31.25 / 62.50 | 6736.00 / 6738.00 / 9018.00 | 4286.00 / 4286.00 / 5892.00 | 0.991 | 0.623 |
| ordered_storage:2 | 37.15 / 38.21 / 48.55 | 103.98 / 107.47 / 131.13 | 46.88 / 46.88 / 62.50 | 6734.00 / 6734.00 / 9012.00 | 4286.00 / 4284.00 / 5888.00 | 0.999 | 0.763 |
| ordered_storage:3 | 30.80 / 31.56 / 49.63 | 86.51 / 88.18 / 133.58 | 31.25 / 46.88 / 62.50 | 6736.00 / 6738.00 / 9018.00 | 4284.00 / 4284.00 / 5892.00 | 0.998 | 0.616 |
| ordered_storage:4 | 35.63 / 36.08 / 49.19 | 100.98 / 101.69 / 132.66 | 46.88 / 46.88 / 62.50 | 6734.00 / 6734.00 / 9014.00 | 4284.00 / 4284.00 / 5892.00 | 1.010 | 0.738 |
| ordered_storage:5 | 28.85 / 28.43 / 47.84 | 80.99 / 80.96 / 128.22 | 31.25 / 31.25 / 46.88 | 6480.00 / 6480.00 / 9018.00 | 4058.00 / 4058.00 / 5890.00 | 0.976 | 0.591 |
| ordered_storage:6 | 34.81 / 34.79 / 48.09 | 98.15 / 98.01 / 129.68 | 46.88 / 46.88 / 62.50 | 6734.00 / 6732.00 / 9012.00 | 4284.00 / 4282.00 / 5890.00 | 1.004 | 0.721 |
| ordered_storage:7 | 29.44 / 29.08 / 49.50 | 83.48 / 82.41 / 132.43 | 31.25 / 39.06 / 62.50 | 6480.00 / 6480.00 / 9018.00 | 4056.00 / 4056.00 / 5890.00 | 1.001 | 0.590 |
| powers | 21.87 / 21.75 / 54.27 | 61.18 / 61.29 / 139.96 | 31.25 / 31.25 / 62.50 | 3748.00 / 3746.00 / 4548.00 | 752.00 / 752.00 / 1090.00 | 0.996 | 0.401 |
| probe | 16.86 / 16.75 / 20.61 | 70.68 / 70.95 / 60.74 | 39.06 / 15.62 / 31.25 | 3698.00 / 3700.00 / 4608.00 | 948.00 / 954.00 / 1240.00 | 0.992 | 0.818 |
| sequences | 152.27 / 153.47 / – | 435.83 / 439.97 / – | 187.50 / 179.69 / – | 3744.00 / 3744.00 / – | 782.00 / 782.00 / – | 0.993 | – |
| signed_integer | 81.96 / 81.58 / 259.79 | 235.74 / 236.17 / 659.10 | 101.56 / 101.56 / 281.25 | 3786.00 / 3784.00 / 4418.00 | 798.00 / 798.00 / 1064.00 | 0.992 | 0.307 |
| symbols | 9.76 / 9.79 / 2.68 | 47.48 / 48.40 / 33.43 | 23.44 / 15.62 / 7.81 | 4090.00 / 4098.00 / 4622.00 | 1608.00 / 1608.00 / 1362.00 | 0.995 | 3.668 |
| system:mixed | 63.69 / 61.47 / – | 298.78 / 294.11 / – | 132.81 / 125.00 / – | 5556.00 / 5552.00 / – | 3360.00 / 3364.00 / – | 0.956 | – |
| system:packed | 63.22 / 61.26 / – | 294.65 / 285.97 / – | 132.81 / 125.00 / – | 5654.00 / 5658.00 / – | 3408.00 / 3412.00 / – | 0.959 | – |
| system:wide | 55.69 / 53.11 / – | 286.53 / 285.90 / – | 125.00 / 125.00 / – | 6752.00 / 6658.00 / – | 4794.00 / 4526.00 / – | 0.939 | – |
| text_batches:flat | 11.01 / 10.88 / 4.74 | 50.85 / 48.89 / 46.32 | 31.25 / 15.62 / 23.44 | 3648.00 / 3648.00 / 4388.00 | 724.00 / 724.00 / 1004.00 | 0.987 | 2.286 |
| text_batches:pooled | 2.53 / 2.46 / 4.67 | 29.03 / 29.33 / 44.62 | 15.62 / 15.62 / 7.81 | 3660.00 / 3656.00 / 4386.00 | 724.00 / 724.00 / 1004.00 | 0.964 | 0.522 |
| transfers:mixed | 3.16 / 3.14 / – | 28.15 / 28.43 / – | 15.62 / 15.62 / – | 3688.00 / 3688.00 / – | 890.00 / 890.00 / – | 1.008 | – |
| transfers:packed | 3.50 / 3.52 / – | 28.64 / 29.33 / – | 15.62 / 15.62 / – | 3644.00 / 3644.00 / – | 860.00 / 862.00 / – | 1.003 | – |
| transfers:wide | 2.66 / 2.66 / – | 24.69 / 24.68 / – | 7.81 / 15.62 / – | 3728.00 / 3728.00 / – | 920.00 / 924.00 / – | 0.987 | – |
| traversal | 34.54 / 34.70 / – | 340.81 / 341.57 / – | 156.25 / 140.62 / – | 6016.00 / 6014.00 / – | 3638.00 / 3636.00 / – | 1.005 | – |
| uint32_ops | 6.04 / 6.05 / – | 25.62 / 25.68 / – | 15.62 / 7.81 / – | 3592.00 / 3592.00 / – | 738.00 / 740.00 / – | 1.002 | – |

## Ownership controls

The control columns compare the original default, the indicated policy and the C reference where available. Control runs use eight rounds across four seeds. Complement controls use
half the primary iteration count, with identical work within each comparison.
The borrowed Symbol control uses one full read pass. The primary Symbol
driver repeats reads. The roots driver also includes numeric parsing and
sequence access, so its total is distinct from the individual root rows.

| Driver | Time ms | CPU Mcycles | CPU ms | Peak working set KiB | Peak commit KiB | vs reference | vs NG |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| one live adaptive-cache | 37.68 / 42.55 / 74.22 | 99.95 / 111.58 / 188.91 | 46.88 / 46.88 / 78.12 | 3740.00 / 3742.00 / 4450.00 | 802.00 / 808.00 / 1580.00 | 1.129 | 0.571 |
| one live default | 37.68 / 37.75 / 74.22 | 99.95 / 99.96 / 188.91 | 46.88 / 46.88 / 78.12 | 3740.00 / 3740.00 / 4450.00 | 802.00 / 804.00 / 1580.00 | 1.009 | 0.511 |
| one live batch-cache | 37.68 / 38.80 / 74.22 | 99.95 / 104.06 / 188.91 | 46.88 / 46.88 / 78.12 | 3740.00 / 3744.00 / 4450.00 | 802.00 / 814.00 / 1580.00 | 1.021 | 0.522 |
| 64 live adaptive-cache | 95.82 / 49.50 / 69.78 | 259.13 / 146.30 / 206.93 | 109.38 / 62.50 / 93.75 | 3900.00 / 3842.00 / 4578.00 | 962.00 / 966.00 / 1730.00 | 0.513 | 0.700 |
| 64 live default | 95.82 / 95.59 / 69.78 | 259.13 / 258.36 / 206.93 | 109.38 / 109.38 / 93.75 | 3900.00 / 3902.00 / 4578.00 | 962.00 / 962.00 / 1730.00 | 1.001 | 1.364 |
| 64 live batch-cache | 95.82 / 43.18 / 69.78 | 259.13 / 130.96 / 206.93 | 109.38 / 62.50 / 93.75 | 3900.00 / 3884.00 / 4578.00 | 962.00 / 974.00 / 1730.00 | 0.455 | 0.623 |
| numeric views default | 84.23 / 29.16 / – | 207.09 / 80.15 / – | 93.75 / 31.25 / – | 3796.00 / 3788.00 / – | 952.00 / 968.00 / – | 0.345 | – |
| collections default | 39.09 / 38.03 / – | 189.65 / 183.87 / – | 78.12 / 78.12 / – | 3950.00 / 3950.00 / – | 960.00 / 958.00 / – | 0.968 | – |
| collections scratch | 39.09 / 34.97 / – | 189.65 / 170.89 / – | 78.12 / 78.12 / – | 3950.00 / 3956.00 / – | 960.00 / 998.00 / – | 0.881 | – |
| symbols default | 21.28 / 21.07 / 7.60 | 163.11 / 160.33 / 151.95 | 70.31 / 70.31 / 62.50 | 4544.00 / 4560.00 / 4896.00 | 2392.00 / 2390.00 / 1744.00 | 0.992 | 2.792 |
| symbols borrow | 21.28 / 18.66 / 7.60 | 163.11 / 155.17 / 151.95 | 70.31 / 62.50 / 62.50 | 4544.00 / 4646.00 / 4896.00 | 2392.00 / 2418.00 / 1744.00 | 0.880 | 2.441 |

Use the compact block policy for short lifetimes. For a known 64-result
window, the existing `batch-cache` feature selects `Window<64>`. Its four
bins can retain 30,720 payload bytes instead of 3,328, plus block headers
and the owner's slot array. The `adaptive-cache` control uses a 32 KiB
cap. Run each feature separately. The controls change only the caller's
storage policy. They do not alter the arithmetic implementation. Across
384 cases at 64 live results, median idle bytes rose from 768 to 2,048
and the largest observed idle footprint rose from 1,024 to 16,384 bytes.
Idle capacity excludes live results and is distinct from peak process memory.

| One live result | Time vs reference | Time vs NG |
| --- | ---: | ---: |
| mul | 1.020 | 0.622 |
| div | 1.017 | 0.349 |
| rem | 1.016 | 0.290 |

The operation ratios use equal-weight geometric means over widths and
sign distributions. The separate magnitude implementation remains
in the main comparison under `integers`.

### Text, roots and numeric input

| Text roots | One-shot vs reference | Reused scratch vs reference |
| ---: | ---: | ---: |
| 1 | 1.025 | 0.613 |
| 8 | 0.741 | 0.412 |
| 64 | 0.722 | 0.628 |
| 256 | 0.846 | 0.782 |

The [collections driver](../benchmarks/runtime/collections.rs) selects
caller-owned scratch with `--cfg scratch`. The ordinary path counts external
text roots before reserving capacity. Reusable storage retains capacity
across calls and remains a caller decision.

The [numeric input driver](../benchmarks/runtime/numeric_views.rs) accepts
a decimal seed. Link the release rlibs for ruvex-ops and ruvex-text with
`rustc --edition=2024 -O`, adding `--cfg contiguous` for the candidate.
The baseline streams code units. The candidate borrows the Latin-1 input.
The four lengths are 7, 27, 81 and 267 digits. Compare bit digests before
timing. Ratios include both the change in input delivery and radix parsing.

| Grammar | Geometric mean vs reference |
| --- | ---: |
| decimal | 0.333 |
| hex | 0.338 |
| binary | 0.427 |
| octal | 0.273 |

Use `symbols SEED --borrow --full INDEX` to compare a borrowed key with
`--direct`. Index 10 creates distinct registered keys and index 11 repeats
16 keys over 4,096 inputs. Creation alone took 0.923×
and 0.483× the original owning path, respectively.
A miss still allocates a stored description. Failed publication releases
the provisional text identity and restores its payload budget.

## Correctness and review

The final builds passed 8,041 differential records. The independent
layout check verified 372 rows and rejected 17 invalid inputs.
The ordered collection check verified 1,248 cases with 4,992 digests and
rejected seven invalid inputs. These counts come from different suites.

Of 4,221 comparable rows, 3,440
also have matching C inputs and outputs. 2,143
had lower paired times than the C reference. Counts include correlated
operations, widths and layouts. Of 3,782
rows reporting retained bytes, all retained the same median.
Three existing floating-point differences are excluded from the matched
power run, including the two powers of the predecessor of 1 with
exponents ±10¹⁸ and the underflow at 2⁻¹⁰⁷⁵.

23 rows exceeded the 15% review threshold in the primary run.
3 also crossed it in both holdout seeds. These observations
remain visible regardless of aggregate performance. Timing alone cannot
attribute a difference to an individual code change. All three rows compare
prebuilt Latin-1 and UTF-16 views. Allocation and owner construction occur
outside that loop. The comparator source is unchanged. The aggregate
mixed-order driver took 0.940× reference time. Keep the short-input
differences visible without introducing length-specific code.

| Driver | Case | Primary ratio | Review ratio |
| --- | --- | ---: | ---: |
| mixed_order | 7/middle/view | 1.164 | 1.171 |
| mixed_order | 7/last/view | 1.293 | 1.301 |
| mixed_order | 8/middle/view | 1.307 | 1.165 |

The contiguous numeric path checks the full input budget before trimming.
UTF-16 views and rope chunks retain the iterator path. Radix conversion
keeps 53 significant bits, one guard bit and a sticky bit, including when
a single digit crosses that boundary. The independent integer conversion
stores small magnitudes in the existing two-word representation.
Flat text comparisons use contiguous views when possible. Pool-backed
copies keep their owner and width rules.

The final comparison retains the original Map and Set key projection
and property enumeration. Returning a canonical key and its hash as a
pair slowed collection lookups. Deferring the symbol pass improved
atom-only enumeration but made mixed and symbol-heavy rows slower.

### Source size

Counts exclude blank lines and comments. The keyword count includes
if, for, match, loop, while and switch. It approximates source complexity.
The four C sources cover a broader engine and have a different scope.

| Build | Layer | Files | Lines | Control keywords |
| --- | --- | ---: | ---: | ---: |
| before | Runtime | 35 | 6063 | 551 |
| before | Types | 30 | 11562 | 1157 |
| before | Ops | 5 | 1247 | 134 |
| after | Runtime | 35 | 6063 | 551 |
| after | Types | 30 | 11598 | 1162 |
| after | Ops | 5 | 1309 | 144 |
| ng | QuickJS-NG | 4 | 63707 | 9934 |
