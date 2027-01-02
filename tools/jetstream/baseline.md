# Five-engine diagnostic baseline

Ruvex bd473a9c12ff96fae031458e11998e2765497a35. Linux x86-64, AMD EPYC
9V74, logical CPU 2, four-core quota and 16 GiB cgroup. Rust 1.95.0 release.
See [the runbook](README.md) for engine pins and commands. These are cloud
observations, not acceptance thresholds. The primary unit is one invocation
of a wrapped script. Each group is independent. No cross-group score.

## Original work

The full SunSpider group from each release was attempted once in a fresh process
per case and engine. Both Ruvex configurations completed regex-dna in both
releases. Each had 14 Paused, 4 Unsupported(HostBinding) and 4 Failed(Limit).
The four references completed 24/24. The two regex-dna inputs have identical
SHA-256 hashes. The six-round repeat below measures the same workload twice.

The separate repeated-execution probe had 0/24 completed Ruvex processes.
Both regex-dna runs reported Failed(Work) after initial execution. Completed
reference processes were 23 NG, 4 quickjs-rs, 2 Boa and 24 V8. Other reference
processes hit the four-second wall-clock timeout including warmup and batches.
Do not infer language support or throughput from these counts.

## M1 investigation

The ordinary numeric assignment path in vm/src/objects.rs and heap/src/object/binary/indexed.rs
checks the receiver and prototype policy. The private path via store_array_slot
in heap/src/object.rs is used by sorting, scratch records and JSON. Its assignment
below length can call both writable_index and insert_other_index on a hole.
The latter computes the lower bound again. Reviewed VM calls, heap operations and object storage fallbacks.
The experiments used diagnostic-general, including disabled index probes,
index append and spelling shortcuts. No shortcut or budget was added.

Two local variants reused one position for a private update or insertion.
The first shared admission and charge handling. The second inlined assignment
and separated insertion. Both were discarded. In 16 paired runs, variant one
regressed the 2.2 matrix derivative by 10.34% with 12 slower pairs.
Variant two regressed hole-32 by 5.64% (12 slower) and grow-256 by 7.00%
(14 slower). Measured private slot charge totals matched at each tested size.
The narrower lookup change did not show a consistent benefit. Further work
should isolate ordinary guest key conversion, prototype lookup and call
dispatch costs. No engine improvement is claimed.

## Original regex-dna first execution

Times in microseconds. Ratios are dimensionless.

| case | general | quickjs_ng | rs | boa | v8 | ruvex |
| --- | --- | --- | --- | --- | --- | --- |
| 2.2-regex-dna | 465719.660 | 201386.997 | 300861.368 | 327854.340 | 7143.767 | 430506.356 |
| 3.0-regex-dna | 469047.250 | 219539.456 | 305895.803 | 354356.369 | 9191.546 | 452964.927 |

## Bounded derivatives after isolated adapter rebuild

Times in microseconds. Ratios are dimensionless.

| case | general | quickjs_ng | rs | boa | v8 | ruvex |
| --- | --- | --- | --- | --- | --- | --- |
| 2.2-3d-cube-matrix | 336.044 | 16.538 | 85.300 | 108.370 | 3.010 | 71.101 |
| 2.2-base64-codec | 829.493 | 77.280 | 259.754 | 306.964 | 13.068 | 552.755 |
| 2.2-n-body-gravity | 995.206 | 88.978 | 297.760 | 1102.441 | 49.651 | 432.817 |
| 3.0-3d-cube-matrix | 302.547 | 16.638 | 68.347 | 98.373 | 2.997 | 67.423 |
| 3.0-base64-codec | 746.534 | 87.757 | 205.149 | 295.394 | 16.380 | 509.631 |
| 3.0-n-body-gravity | 937.582 | 78.960 | 351.499 | 1058.476 | 51.396 | 405.292 |

## Bounded derivatives before M1

Times in microseconds. Ratios are dimensionless.

| case | general | quickjs_ng | rs | boa | v8 | ruvex |
| --- | --- | --- | --- | --- | --- | --- |
| 2.2-3d-cube-matrix | 276.333 | 16.390 | 67.833 | 88.310 | 2.876 | 63.580 |
| 2.2-base64-codec | 649.816 | 68.221 | 215.550 | 278.657 | 13.137 | 427.289 |
| 2.2-n-body-gravity | 763.132 | 73.520 | 255.047 | 842.590 | 40.677 | 340.978 |
| 3.0-3d-cube-matrix | 262.329 | 16.202 | 75.220 | 93.793 | 2.873 | 66.338 |
| 3.0-base64-codec | 590.729 | 66.260 | 205.017 | 253.099 | 12.225 | 405.032 |
| 3.0-n-body-gravity | 824.369 | 73.122 | 261.028 | 938.633 | 38.239 | 347.545 |

## Synthetic array controls

Times in microseconds. Ratios are dimensionless.

| case | general | quickjs_ng |
| --- | --- | --- |
| grow-32 | 29.876 | 2.796 |
| hole-32 | 27.928 | 2.712 |
| push-32 | 57.517 | 3.298 |
| reverse-32 | 28.848 | 4.703 |
| grow-96 | 90.500 | 7.202 |
| hole-96 | 82.040 | 7.625 |
| push-96 | 179.268 | 9.282 |
| reverse-96 | 87.390 | 13.594 |
| grow-256 | 240.227 | 19.800 |
| hole-256 | 223.217 | 19.135 |
| push-256 | 472.466 | 24.853 |
| reverse-256 | 239.193 | 40.652 |

## Variant one array controls

Times in microseconds. Ratios are dimensionless.

| case | parent | candidate | paired_ratio | slower_pairs | review |
| --- | --- | --- | --- | --- | --- |
| grow-32 | 29.511 | 30.764 | 1.0691 | 11 | - |
| hole-32 | 26.516 | 27.362 | 1.0234 | 10 | - |
| push-32 | 64.150 | 63.099 | 1.0096 | 9 | - |
| reverse-32 | 28.300 | 28.829 | 1.0356 | 11 | - |
| grow-96 | 93.873 | 97.663 | 0.9816 | 7 | - |
| hole-96 | 87.540 | 90.459 | 0.9364 | 5 | - |
| push-96 | 182.894 | 190.338 | 1.0100 | 10 | - |
| reverse-96 | 97.470 | 99.052 | 1.0987 | 10 | - |
| grow-256 | 242.345 | 235.639 | 0.9848 | 6 | - |
| hole-256 | 228.703 | 218.108 | 0.9226 | 4 | - |
| push-256 | 500.176 | 507.280 | 0.9807 | 6 | - |
| reverse-256 | 262.782 | 282.573 | 1.0111 | 8 | - |

## Variant one derivatives

Times in microseconds. Ratios are dimensionless.

| case | parent | candidate | paired_ratio | slower_pairs | review |
| --- | --- | --- | --- | --- | --- |
| 2.2-3d-cube-matrix | 301.506 | 321.114 | 1.1034 | 12 | regression |
| 2.2-base64-codec | 711.714 | 722.252 | 1.0274 | 9 | - |
| 2.2-n-body-gravity | 879.761 | 864.735 | 0.9631 | 7 | - |
| 3.0-3d-cube-matrix | 283.514 | 295.837 | 0.9858 | 6 | - |
| 3.0-base64-codec | 725.881 | 691.907 | 0.9770 | 6 | - |
| 3.0-n-body-gravity | 845.014 | 917.482 | 1.0394 | 10 | - |

## Variant two array controls

Times in microseconds. Ratios are dimensionless.

| case | parent | candidate | paired_ratio | slower_pairs | review |
| --- | --- | --- | --- | --- | --- |
| grow-32 | 27.713 | 30.058 | 1.0229 | 11 | - |
| hole-32 | 25.029 | 26.361 | 1.0564 | 12 | regression |
| push-32 | 58.081 | 55.535 | 0.9838 | 6 | - |
| reverse-32 | 26.872 | 25.218 | 0.9552 | 4 | - |
| grow-96 | 80.134 | 81.431 | 1.0705 | 10 | - |
| hole-96 | 76.027 | 77.520 | 1.0130 | 9 | - |
| push-96 | 179.692 | 174.601 | 0.9938 | 7 | - |
| reverse-96 | 83.454 | 80.961 | 0.9990 | 8 | - |
| grow-256 | 205.961 | 227.619 | 1.0700 | 14 | regression |
| hole-256 | 204.758 | 206.717 | 0.9964 | 7 | - |
| push-256 | 444.978 | 444.860 | 0.9744 | 7 | - |
| reverse-256 | 230.152 | 243.002 | 0.9803 | 7 | - |

## Variant two derivatives

Times in microseconds. Ratios are dimensionless.

| case | parent | candidate | paired_ratio | slower_pairs | review |
| --- | --- | --- | --- | --- | --- |
| 2.2-3d-cube-matrix | 269.815 | 261.026 | 0.9952 | 7 | - |
| 2.2-base64-codec | 603.949 | 615.768 | 0.9911 | 8 | - |
| 2.2-n-body-gravity | 784.787 | 793.460 | 0.9788 | 7 | - |
| 3.0-3d-cube-matrix | 257.592 | 270.269 | 0.9948 | 7 | - |
| 3.0-base64-codec | 634.184 | 625.823 | 0.9756 | 7 | - |
| 3.0-n-body-gravity | 778.480 | 787.214 | 1.0182 | 9 | - |

## Full SunSpider group first execution

Times in microseconds. Ratios are dimensionless.

| case | general | quickjs_ng | rs | boa | v8 | ruvex |
| --- | --- | --- | --- | --- | --- | --- |
| 2.2-3d-cube | Paused (1/1) | 207228.337 | 609088.102 | 803698.989 | 53010.356 | Paused (1/1) |
| 2.2-3d-raytrace | Unsupported(HostBinding) (1/1) | 183018.206 | 1096381.418 | 961884.759 | 51566.608 | Unsupported(HostBinding) (1/1) |
| 2.2-base64 | Paused (1/1) | 185039.129 | 463651.847 | 758558.439 | 112260.767 | Paused (1/1) |
| 2.2-crypto-aes | Unsupported(HostBinding) (1/1) | 219857.530 | 1158854.787 | 1371334.354 | 55177.639 | Unsupported(HostBinding) (1/1) |
| 2.2-crypto-md5 | Paused (1/1) | 236193.088 | 1184140.748 | 1507471.760 | 32210.449 | Paused (1/1) |
| 2.2-crypto-sha1 | Paused (1/1) | 226026.686 | 1275731.569 | 1392998.326 | 66171.783 | Paused (1/1) |
| 2.2-date-format-tofte | Paused (1/1) | 338092.813 | 1187493.168 | 1917547.232 | 31057.610 | Paused (1/1) |
| 2.2-date-format-xparb | Paused (1/1) | 169258.335 | 674213.607 | 1229072.818 | 38918.961 | Paused (1/1) |
| 2.2-n-body | Paused (1/1) | 225116.873 | 678056.217 | 896080.626 | 51364.966 | Paused (1/1) |
| 2.2-regex-dna | 418887.595 | 221290.895 | 319828.626 | 332649.359 | 9562.245 | 389124.044 |
| 2.2-string-unpack-code | Failed(Limit) (1/1) | 57165.426 | 156483.638 | 888407.579 | 22223.769 | Failed(Limit) (1/1) |
| 2.2-tagcloud | Failed(Limit) (1/1) | 163616.502 | 798084.142 | 1356398.391 | 337544.292 | Failed(Limit) (1/1) |
| 3.0-3d-cube | Paused (1/1) | 253642.651 | 690648.229 | 1147342.853 | 129605.774 | Paused (1/1) |
| 3.0-3d-raytrace | Unsupported(HostBinding) (1/1) | 254990.999 | 1411574.398 | 1123997.873 | 62377.652 | Unsupported(HostBinding) (1/1) |
| 3.0-base64 | Paused (1/1) | 191085.609 | 499306.408 | 641548.283 | 32260.558 | Paused (1/1) |
| 3.0-crypto-aes | Unsupported(HostBinding) (1/1) | 183115.748 | 965622.498 | 1321990.711 | 34841.484 | Unsupported(HostBinding) (1/1) |
| 3.0-crypto-md5 | Paused (1/1) | 285855.842 | 1568546.057 | 1040672.975 | 31749.398 | Paused (1/1) |
| 3.0-crypto-sha1 | Paused (1/1) | 232650.432 | 1393090.734 | 1085984.899 | 38190.877 | Paused (1/1) |
| 3.0-date-format-tofte | Paused (1/1) | 131389.883 | 275729.909 | 265544.331 | 17802.265 | Paused (1/1) |
| 3.0-date-format-xparb | Paused (1/1) | 128416.260 | 515839.797 | 703201.718 | 24461.092 | Paused (1/1) |
| 3.0-n-body | Paused (1/1) | 209444.887 | 662967.956 | 774740.034 | 11902.959 | Paused (1/1) |
| 3.0-regex-dna | 496480.040 | 213365.796 | 313054.162 | 310997.186 | 7308.419 | 520445.015 |
| 3.0-string-unpack-code | Failed(Limit) (1/1) | 55665.318 | 143108.846 | 831058.937 | 16836.573 | Failed(Limit) (1/1) |
| 3.0-tagcloud | Failed(Limit) (1/1) | 178787.148 | 820401.179 | 1291333.782 | 37650.794 | Failed(Limit) (1/1) |

## Full SunSpider group repeated probe

Times in microseconds. Ratios are dimensionless.

| case | general | quickjs_ng | rs | boa | v8 | ruvex |
| --- | --- | --- | --- | --- | --- | --- |
| 2.2-3d-cube | Paused (1/1) | 227800.959 | timeout (1/1) | timeout (1/1) | 9520.623 | Paused (1/1) |
| 2.2-3d-raytrace | Unsupported(HostBinding) (1/1) | 207990.126 | timeout (1/1) | timeout (1/1) | 22639.734 | Unsupported(HostBinding) (1/1) |
| 2.2-base64 | Paused (1/1) | 168590.160 | timeout (1/1) | timeout (1/1) | 7961.072 | Paused (1/1) |
| 2.2-crypto-aes | Unsupported(HostBinding) (1/1) | 180812.373 | timeout (1/1) | timeout (1/1) | 10030.288 | Unsupported(HostBinding) (1/1) |
| 2.2-crypto-md5 | Paused (1/1) | 254279.172 | timeout (1/1) | timeout (1/1) | 16247.294 | Paused (1/1) |
| 2.2-crypto-sha1 | Paused (1/1) | timeout (1/1) | timeout (1/1) | timeout (1/1) | 7972.520 | Paused (1/1) |
| 2.2-date-format-tofte | Paused (1/1) | 328958.706 | timeout (1/1) | timeout (1/1) | 15395.199 | Paused (1/1) |
| 2.2-date-format-xparb | Paused (1/1) | 171591.666 | timeout (1/1) | timeout (1/1) | 9721.992 | Paused (1/1) |
| 2.2-n-body | Paused (1/1) | 224753.138 | timeout (1/1) | timeout (1/1) | 37181.583 | Paused (1/1) |
| 2.2-regex-dna | Failed(Work) (1/1) | 203080.147 | timeout (1/1) | timeout (1/1) | 6164.885 | Failed(Work) (1/1) |
| 2.2-string-unpack-code | Failed(Limit) (1/1) | 62378.419 | 147173.126 | timeout (1/1) | 6533.610 | Failed(Limit) (1/1) |
| 2.2-tagcloud | Failed(Limit) (1/1) | 161655.545 | timeout (1/1) | timeout (1/1) | 15292.589 | Failed(Limit) (1/1) |
| 3.0-3d-cube | Paused (1/1) | 230254.863 | timeout (1/1) | timeout (1/1) | 11533.064 | Paused (1/1) |
| 3.0-3d-raytrace | Unsupported(HostBinding) (1/1) | 207585.015 | timeout (1/1) | timeout (1/1) | 35883.577 | Unsupported(HostBinding) (1/1) |
| 3.0-base64 | Paused (1/1) | 165300.484 | timeout (1/1) | timeout (1/1) | 9844.759 | Paused (1/1) |
| 3.0-crypto-aes | Unsupported(HostBinding) (1/1) | 236808.549 | timeout (1/1) | timeout (1/1) | 15996.702 | Unsupported(HostBinding) (1/1) |
| 3.0-crypto-md5 | Paused (1/1) | 234396.046 | timeout (1/1) | timeout (1/1) | 11460.182 | Paused (1/1) |
| 3.0-crypto-sha1 | Paused (1/1) | 252935.971 | timeout (1/1) | timeout (1/1) | 5806.254 | Paused (1/1) |
| 3.0-date-format-tofte | Paused (1/1) | 132916.304 | 255569.165 | 245509.457 | 11090.136 | Paused (1/1) |
| 3.0-date-format-xparb | Paused (1/1) | 121980.202 | timeout (1/1) | timeout (1/1) | 12525.626 | Paused (1/1) |
| 3.0-n-body | Paused (1/1) | 219700.702 | timeout (1/1) | timeout (1/1) | 40146.926 | Paused (1/1) |
| 3.0-regex-dna | Failed(Work) (1/1) | 194614.852 | 310128.555 | 330635.835 | 4270.484 | Failed(Work) (1/1) |
| 3.0-string-unpack-code | Failed(Limit) (1/1) | 65336.356 | 154959.227 | timeout (1/1) | 7398.360 | Failed(Limit) (1/1) |
| 3.0-tagcloud | Failed(Limit) (1/1) | 175683.421 | timeout (1/1) | timeout (1/1) | 19633.250 | Failed(Limit) (1/1) |

## M1 follow-up · dispatch and resource counters

A separate diagnostic-general + dispatch-profile build evaluated 42 scripts
with and without the host clock. The 14 Paused results each consumed 1,000,000
units. Binding the wall clock changed all four HostBinding failures (3d-raytrace
and crypto-aes in both versions) to Paused at that same limit. The two releases
share peak heap figures for string-unpack-code (8,388,596 bytes) and tagcloud
(8,388,600 bytes), within 12 bytes of the 8 MiB limit.

The first regex-dna evaluation consumed 32,404 fuel and 55,942,434 of the
64,000,000 work units in each version. Task::restart preserved the balance of
8,057,566. The next run reached zero and failed with Work. Use fresh-process
once results for first execution. Keep restart failure visible separately.

For 32, 96 and 256 elements, grow had 3 heap allocations, hole had 75, and
push had 109, 173 and 333. These are VM heap counts, excluding temporary Rust
vectors. The compiler emits Set for numeric writes. The generic push path
enters library::mutate, then Invocation::write and write_target. With prefix
and equal-length shortcuts disabled, the length write materializes a key.
A third variant copied the shared UTF-16 LENGTH spelling in Invocation::index
instead of encoding it each time. It retained heap admission, key publication,
receiver checks, proxy handling and fallback. Independent confirmation failed
to reproduce the initial improvement. The change was discarded. No specialized
path was added or extended.

| Push size | Initial paired ratio | Confirmation ratio | Slower pairs on confirmation |
|---|---:|---:|---:|
| 32 | 1.0271 | 1.0092 | 9/16 |
| 96 | 0.9399 | 1.0184 | 10/16 |
| 256 | 0.9536 | 1.0852 | 11/16 |
