# Regular expression performance snapshot

Ruvex 0.1.0 development builds based on `dcb474fb6dc19a402be31dd805c277adc5c8e210`. The base commit alone does not reproduce these builds. The executable digests identify the measured revisions.

Release, rustc 1.95.0 (59807616e), x86_64-pc-windows-msvc. The independent comparison workspace uses regress 0.10.5 with UTF-16 and regex 1.12.2 with pre-encoded UTF-8. Ruvex uses UTF-16. Transcoding is excluded.

| Build | Visited state | Executable SHA-256 |
|---|---|---|
| before | Position and guard | `e87450601264f7c05a6f24f357d6ab3106a202bfab2b2789037162d0c3fcf97c` |
| after | Generation and guard | `0c9f9f76eba4ec6cd3df6c37bfd83faef78de5d7e912dca736a709b1faccdbb3` |

Warm nanoseconds per search, lower is better. Each of 16 alternating process pairs includes 18 measured rounds of 32 searches per engine after warmup. Take the median per launch, then the median across launches. Reference times come from the after executable. Wins count strictly faster Ruvex pairs. A dash indicates an unsupported comparison. See the [protocol](README.md) for scope and capture handling. These measurements do not establish JavaScript engine throughput.

## Development

| Case | Before | After | regress | regex | Wins |
|---|---:|---:|---:|---:|---:|
| absent | 967.19 | 937.50 | 45282.81 | 697.66 | 12/16 |
| astral | 496.88 | 476.56 | 22448.44 | 513.28 | 10/16 |
| backref | 852.34 | 804.69 | 44432.03 | — | 10/16 |
| branches | 2686.72 | 2502.34 | 26873.44 | 250.00 | 13/16 |
| captures | 893.75 | 852.34 | 45749.22 | 111.72 | 11/16 |
| digits | 510.94 | 482.81 | 24148.44 | 246.88 | 11/16 |
| groups-class | 85.16 | 80.47 | 4230.47 | 1183.59 | 9/16 |
| groups-late | 944.53 | 892.19 | 46021.88 | 258.59 | 12/16 |
| groups-optional | 159.38 | 150.00 | 437.50 | 160.94 | 12/16 |
| groups-repeat | 90.62 | 85.94 | 6306.25 | 2143.75 | 11/16 |
| groups-repeat-miss | 534.38 | 514.06 | 16895.31 | 904.69 | 12/16 |
| groups-short | 134.38 | 125.00 | 427.34 | 187.50 | 13/16 |
| han | 5006.25 | 4780.47 | 24396.09 | 21537.50 | 12/16 |
| identifier | 2553.12 | 2409.38 | 4870.31 | 7060.94 | 9/16 |
| literal | 519.53 | 496.88 | 22196.88 | 413.28 | 12/16 |
| lookahead | 722.66 | 664.84 | 274801.56 | — | 12/16 |
| lookbehind | 912.50 | 903.91 | 278707.03 | — | 11/16 |
| lookbehind-astral | 696.09 | 672.66 | 275175.78 | — | 11/16 |
| lookbehind-retry | 7473.44 | 7106.25 | 146263.28 | — | 11/16 |
| near-misses | 2901.56 | 2799.22 | 32358.59 | 1151.56 | 10/16 |
| shared-prefix | 1210.94 | 1175.00 | 62315.62 | 456.25 | 13/16 |
| short-alternatives | 37.50 | 34.38 | 170.31 | 31.25 | 11/16 |
| short-late | 59.38 | 56.25 | 282.81 | 38.28 | 12/16 |
| short-miss | 40.62 | 34.38 | 393.75 | 34.38 | 11/16 |

Median after/before ratio across cases was 0.9478. Ruvex was faster than regress on 24/24 cases and regex on 8/19 comparable cases.

## Holdout

| Case | Before | After | regress | regex | Wins |
|---|---:|---:|---:|---:|---:|
| absent-tag | 3335.94 | 3315.62 | 4091.41 | 40.62 | 8/16 |
| capture-fields | 11056.25 | 10691.41 | 6860.94 | 68.75 | 13/16 |
| decimal | 446.88 | 447.66 | 375.00 | 104.69 | 6/16 |
| incomplete-number | 14740.62 | 14651.56 | 7455.47 | 503.91 | 11/16 |
| invalid-color | 435.16 | 425.00 | 1477.34 | 25.00 | 10/16 |
| json-field | 456.25 | 457.03 | 273.44 | 84.38 | 8/16 |
| line-ending | 220.31 | 214.84 | 4113.28 | 31.25 | 10/16 |
| log-level | 5932.81 | 5985.94 | 5451.56 | 687.50 | 3/16 |
| mixed-script | 2517.19 | 2496.88 | 4978.12 | 1185.94 | 7/16 |
| non-ascii-literal | 621.09 | 614.06 | 4138.28 | 49.22 | 8/16 |
| overlap | 65.62 | 65.62 | 210.16 | 34.38 | 6/16 |
| path-extension | 396.88 | 400.00 | 278.12 | 43.75 | 3/16 |
| prefix-collision | 2364.84 | 2250.78 | 6902.34 | 45.31 | 13/16 |
| quoted | 464.06 | 464.06 | 1689.06 | 78.12 | 5/16 |
| timestamp | 835.94 | 817.19 | 157.81 | 71.88 | 11/16 |
| url-scheme | 577.34 | 584.38 | 2330.47 | 135.94 | 4/16 |

Median after/before ratio across cases was 0.9939. Ruvex was faster than regress on 9/16 cases and regex on 0/16 comparable cases.
