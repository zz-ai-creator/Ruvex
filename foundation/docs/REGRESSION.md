# Runtime freeze regression

[Snapshot and ownership rules](FROZEN.md) · [Sequence API](SEQUENCES.md)

## Decision

The three-layout mixed gate passed. Equal weighting across layout and seed
gave 0.9984× baseline elapsed time and 0.9992× CPU cycles. These differences
are too small to claim a speedup. Retained storage medians matched in all
3,782 rows with byte counters. The freeze fixes a publication defect and
removes duplicate storage code. Two repeatable local costs remain under review.

[Builder](../runtime/sequence/src/builder.rs) now copies only the live prefix
when publishing a partial local result from a reused stage. The regression
test first exposed four old values through an empty result. It covers both
Direct and Compact and every live length from zero through four. Clearing a
paged vector also has an explicit zero-length branch. The previous page
truncation already prevented entry into the subtraction for an empty list.

## Method

- Both Rust arms use standalone locked offline release builds with
  `diagnostic-general`. The baseline contains the complete pre-change
  source, including changes preceding this freeze. Both arms use the same
  drivers. The two standalone Runtime drivers use optimized rustc builds.
  The external native reference uses QuickJS-NG 0.18.0 with MSVC /O2.
- Windows x86-64, one logical processor, serialized measurements with
  concurrent functional builds. Eight rounds, seeds 271828183 and 391889,
  alternating direction within each pair. Each mixed run uses 2,048 items
  and all 21 rows, including NaN pressure, copying, roots and workflows.
  The retained high points were 1,719,818 B for Wide, 1,257,010 B for Mixed
  and 1,232,426 B for Packed.
- 4,221 comparable before/after rows, 3,440 also matched to the C reference.
  Of those, 2,139 had a lower paired time ratio than the reference.
  This count includes repeated widths, storage variants and correlated rows.
  It cannot predict script execution or establish a universal ranking.
  Correctness coverage extends beyond the timed selection.
- Summed timed regions per driver invocation are separate from whole-process
  cycles, user plus kernel CPU time, peak working set and peak commit.
  CPU time is quantized in 15.625 ms increments. Cycles are more useful on
  short runs. Process measurements include setup, checks and teardown.
  Memory includes executable and runtime overhead. Retained byte counters
  exclude allocator overhead and differ by driver.
- Figures below are medians. Ratios use paired observations before taking
  the median. Each triplet is baseline / frozen / QuickJS-NG. A dash indicates
  no equivalent external run. The mixed workload has no C equivalent.
  Process counts differ for the primitive probe, which uses three Rust
  executables and one C executable. Its process totals include that overhead.

## Results

| Workload | Timed ms | CPU Mcycles | CPU ms | Peak working set KiB | Peak commit KiB | Time vs baseline | Time vs NG |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Array group | 69.766 / 69.611 / 91.315 | 231.21 / 230.24 / 229.99 | 101.56 / 109.38 / 93.75 | 19480 / 19480 / 24404 | 17650 / 17652 / 21722 | 1.008 | 0.768 |
| Buffer storage | 4.548 / 4.534 / 4.780 | 22.24 / 22.63 / 25.49 | 15.62 / 15.62 / 15.62 | 4108 / 4108 / 5328 | 1772 / 1774 / 2170 | 0.999 | 0.949 |
| Collections | 42.755 / 43.594 / – | 207.73 / 211.81 / – | 93.75 / 93.75 / – | 3958 / 3948 / – | 1002 / 1002 / – | 1.014 | – |
| Complement live 1 | 82.602 / 82.782 / 162.843 | 206.72 / 207.40 / 395.09 | 93.75 / 78.12 / 171.88 | 3720 / 3716 / 4472 | 782 / 778 / 1572 | 1.006 | 0.507 |
| Complement live 64 | 206.205 / 211.092 / 151.920 | 517.41 / 529.52 / 401.32 | 226.56 / 218.75 / 171.88 | 3854 / 3840 / 4592 | 934 / 920 / 1732 | 1.016 | 1.396 |
| Consumers | 138.362 / 138.563 / – | 330.32 / 331.44 / – | 140.62 / 140.62 / – | 4368 / 4376 / – | 1800 / 1802 / – | 1.007 | – |
| Dictionary | 102.666 / 100.968 / 126.470 | 301.71 / 296.04 / 345.92 | 132.81 / 125.00 / 156.25 | 10228 / 10224 / 12592 | 8630 / 8612 / 10396 | 0.993 | 0.807 |
| Field mutation | 163.638 / 162.724 / 125.956 | 463.32 / 461.14 / 346.36 | 203.12 / 195.31 / 156.25 | 33036 / 33200 / 12592 | 31360 / 31594 / 10396 | 1.002 | 1.301 |
| Flexible | 131.578 / 131.175 / 126.376 | 369.53 / 367.80 / 347.04 | 156.25 / 171.88 / 156.25 | 9202 / 9240 / 12592 | 6742 / 6772 / 10390 | 0.996 | 1.035 |
| Integer number | 15.285 / 15.203 / 8.332 | 86.05 / 85.98 / 56.60 | 31.25 / 31.25 / 15.62 | 3764 / 3744 / 4332 | 872 / 866 / 988 | 0.999 | 1.813 |
| Magnitude live 1 | 92.192 / 92.834 / 164.354 | 228.66 / 229.69 / 398.04 | 109.38 / 101.56 / 171.88 | 3846 / 3838 / 4468 | 780 / 780 / 1572 | 1.010 | 0.569 |
| Magnitude live 64 | 242.888 / 225.108 / 152.975 | 606.62 / 565.76 / 404.39 | 265.62 / 250.00 / 171.88 | 3920 / 3922 / 4590 | 910 / 918 / 1728 | 0.926 | 1.476 |
| Map mixed open | 61.250 / 55.978 / 47.675 | 158.69 / 146.96 / 127.40 | 62.50 / 62.50 / 62.50 | 6736 / 6736 / 9012 | 4296 / 4292 / 5884 | 0.918 | 1.178 |
| Map mixed tight | 59.541 / 54.080 / 47.575 | 154.96 / 142.22 / 127.75 | 62.50 / 62.50 / 46.88 | 6736 / 6736 / 9012 | 4300 / 4300 / 5888 | 0.914 | 1.146 |
| Map numeric open | 61.420 / 55.407 / 47.772 | 159.32 / 145.73 / 128.48 | 62.50 / 62.50 / 46.88 | 6736 / 6736 / 9012 | 4292 / 4292 / 5886 | 0.904 | 1.180 |
| Map numeric tight | 61.065 / 55.269 / 48.283 | 159.54 / 145.54 / 130.10 | 62.50 / 62.50 / 62.50 | 6736 / 6736 / 9012 | 4296 / 4298 / 5886 | 0.888 | 1.140 |
| Mixed order | 120.829 / 120.737 / – | 314.58 / 313.42 / – | 132.81 / 140.62 / – | 3916 / 3920 / – | 1386 / 1388 / – | 1.000 | – |
| Number predicates | 3.952 / 3.977 / – | 19.38 / 19.42 / – | 7.81 / 15.62 / – | 3584 / 3580 / – | 742 / 718 / – | 0.994 | – |
| Operand delivery | 63.357 / 63.296 / – | 163.05 / 163.34 / – | 62.50 / 62.50 / – | 3660 / 3660 / – | 732 / 732 / – | 1.002 | – |
| Powers | 20.922 / 20.760 / 51.625 | 58.74 / 58.20 / 133.65 | 31.25 / 23.44 / 62.50 | 3736 / 3736 / 4546 | 742 / 732 / 1064 | 0.992 | 0.402 |
| Probe | 16.472 / 16.601 / 19.745 | 70.52 / 71.86 / 58.52 | 46.88 / 31.25 / 31.25 | 3700 / 3700 / 4608 | 954 / 952 / 1240 | 1.007 | 0.848 |
| Sequences | 146.590 / 147.928 / – | 420.73 / 424.12 / – | 187.50 / 187.50 / – | 3752 / 3750 / – | 770 / 772 / – | 1.006 | – |
| Set mixed open | 47.765 / 43.093 / 48.254 | 124.66 / 114.41 / 128.33 | 62.50 / 46.88 / 62.50 | 6740 / 6740 / 9016 | 4296 / 4296 / 5888 | 0.900 | 0.892 |
| Set mixed tight | 46.617 / 41.648 / 48.435 | 121.63 / 110.65 / 128.97 | 46.88 / 46.88 / 46.88 | 6480 / 6480 / 9016 | 4058 / 4056 / 5888 | 0.897 | 0.854 |
| Set numeric open | 47.918 / 43.097 / 47.822 | 124.79 / 114.21 / 127.66 | 62.50 / 46.88 / 62.50 | 6740 / 6740 / 9016 | 4294 / 4296 / 5884 | 0.893 | 0.887 |
| Set numeric tight | 46.913 / 41.762 / 48.300 | 122.95 / 110.31 / 128.92 | 54.69 / 46.88 / 46.88 | 6480 / 6480 / 9016 | 4056 / 4058 / 5890 | 0.889 | 0.873 |
| Signed integer | 81.172 / 80.793 / 241.505 | 233.13 / 234.62 / 617.73 | 101.56 / 93.75 / 265.62 | 3788 / 3780 / 4408 | 806 / 804 / 1064 | 0.993 | 0.338 |
| Symbols | 9.760 / 9.772 / 2.719 | 47.54 / 47.78 / 32.48 | 15.62 / 15.62 / 15.62 | 4160 / 4156 / 4660 | 1614 / 1608 / 1362 | 1.005 | 3.636 |
| System mixed | 67.977 / 67.828 / – | 322.80 / 320.96 / – | 140.62 / 140.62 / – | 5774 / 5776 / – | 3596 / 3590 / – | 0.998 | – |
| System packed | 66.916 / 67.001 / – | 311.88 / 313.62 / – | 140.62 / 140.62 / – | 5734 / 5732 / – | 3582 / 3580 / – | 1.004 | – |
| System wide | 59.868 / 59.615 / – | 308.36 / 307.30 / – | 140.62 / 140.62 / – | 6704 / 6712 / – | 4464 / 4458 / – | 0.994 | – |
| Text batches flat | 11.066 / 10.955 / 4.818 | 51.82 / 51.58 / 46.81 | 23.44 / 31.25 / 23.44 | 3648 / 3648 / 4388 | 724 / 720 / 1004 | 0.998 | 2.291 |
| Text batches pooled | 2.394 / 2.578 / 4.668 | 31.69 / 32.49 / 45.65 | 15.62 / 15.62 / 15.62 | 3660 / 3656 / 4388 | 724 / 720 / 998 | 1.076 | 0.546 |
| Transfers mixed | 3.242 / 3.232 / – | 29.69 / 29.54 / – | 15.62 / 15.62 / – | 3666 / 3664 / – | 902 / 900 / – | 0.994 | – |
| Transfers packed | 3.706 / 3.729 / – | 31.53 / 31.03 / – | 15.62 / 15.62 / – | 3634 / 3632 / – | 852 / 848 / – | 1.000 | – |
| Transfers wide | 2.780 / 2.776 / – | 26.51 / 26.14 / – | 15.62 / 15.62 / – | 3682 / 3728 / – | 934 / 922 / – | 1.000 | – |
| Traversal | 33.161 / 33.311 / – | 330.66 / 330.58 / – | 140.62 / 140.62 / – | 5640 / 5644 / – | 3294 / 3284 / – | 1.001 | – |
| Uint32 ops | 5.950 / 5.962 / – | 24.63 / 24.66 / – | 15.62 / 15.62 / – | 3592 / 3592 / – | 738 / 738 / – | 1.000 | – |

The integer suites use independent results, signed equal and mixed widths,
and live windows of 1 and 64. Both Rust arms use host blocks. The reference
owns each result. Signed integer diagnostics additionally test magnitude
operations with a 1,024-word spare budget. The array group uses boundary
widths. Buffer storage uses native lanes and sum checks. Text uses 64 units
and three encodings. Width preservation, reference counting and symbol
collection differ. Field scans resolve Rust names and consume stored C
tokens. The field workload uses split deletion, 17 widths and two strides.
Each Map and Set mode covers 13 widths. A shared native operation does not
imply identical allocator or lifecycle mechanics.

### Critical integer controls

Geometric means of paired case ratios with equal weight per width and
pattern. Each cell is frozen / baseline followed by frozen / QuickJS-NG.

| Result lifetime | Multiply | Divide | Remainder |
| --- | ---: | ---: | ---: |
| Complement live 1 | 1.005 / 0.610 | 1.003 / 0.341 | 1.007 / 0.285 |
| Complement live 64 | 0.998 / 1.083 | 1.002 / 0.554 | 0.999 / 0.392 |
| Magnitude live 1 | 1.026 / 0.670 | 1.008 / 0.354 | 1.007 / 0.323 |
| Magnitude live 64 | 0.919 / 1.151 | 0.981 / 0.553 | 0.969 / 0.429 |

Multiply, divide and remainder stayed within the 10% budget. Both multiplication
paths remain slower than QuickJS-NG with 64 live results. Division and
remainder retained their advantage. The large live window remains an
adverse case for aggregate integer throughput.

### Review of outliers

36 paired rows exceeded 1.15× baseline. The review covered 23 field edits,
11 Map or Set operations and two text-related rows. All were revisited
using six additional seeds in reverse pairs. The two rows below exceeded
the threshold on every extra seed. The other 34 remain variable. For
example, flexible four-field construction at stride one reached 2.82× in
the original matrix and 1.03× across the extra seeds. This does not rule
out costs on a particular input. No input-specific branch was added.

- Eight text roots, 1.20× initially and 1.19× on new inputs. The convenience
  API constructs a bounded temporary on each call. In a separate 12-round
  comparison using the same frozen libraries, passing a ReusableVec to
  `collect_text_with` reduced that row to 0.414× of the frozen convenience
  path. The entire driver with caller scratch for parsing and roots reached
  0.892× time and 0.897× cycles. Peak working set rose from 3,948 to 3,952 KiB
  and peak commit from 1,008 to 1,048 KiB. Reuse requires a caller with the
  appropriate lifetime. This experiment does not explain all of the original
  difference between builds.
- Pooled Latin-1 creation, 1.33× initially and 1.34× on new inputs.
  A 16-round isolation build restoring only the previous join body measured
  0.973× on creation against 1.297× for the shared path. Forcing the common
  helper inline measured 1.069× against 1.312× in a separate comparison.
  The result is sensitive to how the common write path compiles. Other
  encodings did not improve consistently. Both experiments stay outside
  the snapshot. The shared path retains the measured cost.

### Container selection

The shuffled permutation has a known length and becomes immutable. Compare
an exact StdVec and a zero-copy FrozenSlice handoff with the original Vec.
The one-time fill and shuffle are outside the timing region. A 12-round
controlled comparison linked all three variants against the same libraries.
Each retained dataset and output digest matched. These ratios cover only
the use of each container in the resident workload.

| Layout | StdVec time | StdVec cycles | FrozenSlice time | FrozenSlice cycles |
| --- | ---: | ---: | ---: | ---: |
| Wide | 1.0042 | 1.0010 | 1.0029 | 1.0006 |
| Packed | 1.0061 | 1.0036 | 1.0035 | 1.0059 |
| Mixed | 1.0064 | 1.0025 | 1.0015 | 1.0034 |

Use ownership requirements to decide between these choices. A distinct
pool offers no reuse opportunity for a single permanent permutation.

### Source and validation

Production files under each Rust source directory, excluding integration
tests and drivers. Counts include in-file tests. The complexity proxy counts
occurrences of if, match, loop, while, for and switch after stripping comments.
It is a lexical measure. The four C translation units include a complete
engine and have a wider scope than the Rust components.

| Layer | Files | Nonblank lines excluding comments | Control keywords |
| --- | ---: | ---: | ---: |
| Runtime before | 35 | 6077 | 551 |
| Types before | 30 | 11586 | 1159 |
| Ops before | 5 | 1247 | 134 |
| Runtime after | 35 | 6063 | 551 |
| Types after | 30 | 11562 | 1157 |
| Ops after | 5 | 1247 | 134 |
| QuickJS-NG | 4 | 63707 | 9934 |

The all-feature debug suite passed 520 tests. Default debug and general
release each passed 517. Formatting, Clippy with warnings denied, module
checks, 30 tool tests and the Wasm library compile check passed. The
large native differential suite validated 8,041 records. Layout checks
validated 372 rows and rejected 17 invalid inputs. Ordered checks validated
1,248 records and 4,992 digests and rejected seven invalid inputs.

Power validation covered 32 integer and 26 floating cases. Three floating
results differed from the reference in both Rust builds. The performance
table uses a separate 16-round run of the 55 matching cases. Values below
are binary64 bits in hexadecimal.

| Input | Both Rust builds | QuickJS-NG |
| --- | --- | --- |
| 0.9999999999999999^-1e+18 | 49f2047972b728a1 | 49f2047972b72881 |
| 2^-1075 | 0000000000000000 | 0000000000000001 |
| 0.9999999999999999^1e+18 | 35ec6ab6c6b3f2f9 | 35ec6ab6c6b3f32a |

All measurements are standalone component observations. Wasm was compiled
only. No VM, Test262, cross-platform execution or application throughput
claim follows from these checks.
