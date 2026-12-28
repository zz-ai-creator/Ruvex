# JavaScript execution benchmarks

[Documentation](README.md) · [简体中文](performance.zh-CN.md) · [Test262](test262.md)

## Basic JavaScript operations

Use the [operation runner](../tools/op_baseline.py) with Python, psutil and the [release adapters](../tools/engine_adapters/prepare.py). Replace uppercase arguments with executable paths in the order shown. Use distinct executable stems and a new output directory. BEFORE is a frozen Ruvex build.

Each script runs 32 iterations. The report measures warm script time in ns including setup, loop control and checksum work. Dividing by 32 gives amortized time per iteration. Optimizations may eliminate individual operations. Compilation and process wall time have separate fields.

Eight serial batches cover 16 rotated rounds. Each adapter checks the result, warms up for 1,000 runs and reports seven batches of 1,000 runs. The runner verifies source identity, executable hashes across batches, order and completeness before writing `summary.json`. Report the adapter versions with the hashes.

33 scored cases cover all seven primitive types, ordinary objects, arrays and functions. Three controls remain separate. A stable win requires a median paired time ratio below 1 and at least 12 wins. A regression against BEFORE requires a median ratio above 1.05 and at least 12 slower rounds, including controls. Without BEFORE, regressions are unassessed. Keep these scores separate from the general and holdout suites.

```sh
python tools/op_baseline.py target/op-run RUVEX QUICKJS_NG BOA V8
python tools/op_baseline.py target/op-change RUVEX QUICKJS_NG BOA V8 BEFORE
```

## Execution baseline

QuickJS-NG 0.18.0 · V8 15.8.62.23-rusty · Boa 0.22.0

Median ns per checked script evaluation, lower is faster. The baseline predates the targeted changes in this round. Each cell shows the number of scripts with a lower Ruvex median and the median of per-script Ruvex/reference time ratios. Below 1× favors Ruvex.

| Group | QuickJS-NG | V8 | Boa |
|---|---:|---:|---:|
| Basic scripts | 5/24 · 3.19× | 2/24 · 15.92× | 15/24 · 0.86× |
| Composite scripts | 1/12 · 4.68× | 0/12 · 28.32× | 7/12 · 0.94× |
| Scaled Boa workloads | 0/3 · 3.78× | 0/3 · 13.98× | 1/3 · 1.07× |

### Targets and stable wins

Use the [core optimization policy](evaluation.md#core-optimization-policy) to assess changes. Track gaps to Boa, QuickJS-NG and V8 by workload. Per-case wins carry no minimum quota. For the baseline above, a stable win requires a median paired time ratio below 1 and at least 12 faster rounds out of 16. Pass `--candidate` followed by the Ruvex executable stem to the report checker to list outstanding cases.

| Reference | Basic | Composite | Boa-derived | Total |
|---|---:|---:|---:|---:|
| Boa | 14/24 | 6/12 | 1/3 | 21/39 |
| QuickJS-NG | 4/24 | 1/12 | 0/3 | 5/39 |
| V8 | 1/24 | 0/12 | 0/3 | 1/39 |

### Coverage

| Execution path | Cases |
|---|---|
| Entry, numbers and control flow | scalar, math, loop, branch, bitwise, float, builtin, dsp |
| Calls, scope, exceptions and suspension | call, closure, recursion, throw, generator, dispatch |
| Object layout, inheritance and interception | object, prototype, accessor, classes, proxy, properties, prototypes |
| Text, conversion, matching and serialization | string, unicode, convert, regex, tokenize, json, strings |
| Collections, iteration and binary data | array, typed, map, set, bigint, iterator, pipeline, sort, binary |
| Mixed allocation and mutation | particles updates mutable records. events combines transient records, branches, callbacks and strings. |

Similar names represent distinct scripts. The string case appends a fixed literal, while strings uses the Boa fixture. The prototype case reads one inherited field. The prototypes fixture combines depths 1, 5 and 10. The properties fixture mixes monomorphic, polymorphic and megamorphic reads. The deterministic dsp, particles and events cases use 128 samples, four updates of eight records and 32 events respectively. Scripts include setup and invocation costs, so timings such as sort and regex cannot isolate a single algorithm.

### Basic scripts

| Case | Ruvex | QuickJS-NG | V8 | Boa |
|---|---:|---:|---:|---:|
| scalar | 91 | 188 | 96 | 98 |
| math | 8,635 | 3,242 | 555 | 28,206 |
| call | 5,042 | 2,909 | 523 | 26,040 |
| object | 7,981 | 2,551 | 490 | 11,971 |
| string | 3,955 | 1,578 | 587 | 9,685 |
| loop | 1,746 | 4,482 | 268 | 6,353 |
| branch | 13,108 | 4,762 | 331 | 7,083 |
| bitwise | 2,828 | 3,028 | 378 | 3,861 |
| float | 2,059 | 2,137 | 236 | 3,498 |
| builtin | 19,362 | 5,096 | 602 | 21,449 |
| closure | 7,119 | 1,883 | 344 | 8,682 |
| recursion | 15,219 | 3,014 | 490 | 16,064 |
| prototype | 4,325 | 1,472 | 1,832 | 6,140 |
| accessor | 11,003 | 2,661 | 1,000 | 10,030 |
| array | 12,587 | 5,791 | 340 | 24,824 |
| typed | 11,004 | 3,391 | 914 | 13,751 |
| map | 21,785 | 4,150 | 706 | 17,172 |
| set | 13,294 | 2,690 | 490 | 10,067 |
| unicode | 24,072 | 4,058 | 599 | 12,808 |
| bigint | 10,441 | 2,560 | 702 | 6,328 |
| regex | 21,369 | 2,819 | 383 | 26,966 |
| throw | 2,144 | 6,989 | 4,301 | 1,725 |
| iterator | 16,145 | 1,334 | 312 | 9,315 |
| convert | 14,244 | 4,033 | 286 | 11,645 |

### Composite scripts

| Case | Ruvex | QuickJS-NG | V8 | Boa |
|---|---:|---:|---:|---:|
| dsp | 22,610 | 40,932 | 832 | 55,737 |
| particles | 20,235 | 11,938 | 423 | 52,094 |
| events | 37,171 | 19,681 | 481 | 75,578 |
| json | 139,028 | 19,131 | 2,702 | 147,763 |
| pipeline | 54,170 | 7,447 | 2,504 | 36,219 |
| sort | 30,939 | 2,474 | 350 | 16,554 |
| generator | 19,087 | 2,070 | 2,253 | 11,646 |
| binary | 12,908 | 2,576 | 976 | 9,724 |
| classes | 27,404 | 6,742 | 8,141 | 53,317 |
| tokenize | 20,331 | 4,669 | 690 | 21,515 |
| dispatch | 10,864 | 3,697 | 469 | 11,655 |
| proxy | 48,676 | 4,187 | 759 | 18,393 |

### Scaled Boa workloads

| Case | Ruvex | QuickJS-NG | V8 | Boa |
|---|---:|---:|---:|---:|
| strings | 23,928 | 7,492 | 646 | 22,400 |
| prototypes | 120,049 | 23,427 | 48,581 | 251,020 |
| properties | 430,811 | 114,084 | 30,826 | 401,705 |

## Paired optimization results

Each row compares the same Ruvex baseline executable against a new Release build in 16 additional alternating pairs. This run is separate from the four-engine baseline. The change is the median of per-round ratios minus one. Negative is faster. The final column counts rounds won by the new build. The medians of the two timing columns need not produce the paired ratio. Shared CPU load affected the measurements, particularly the object-shape workload. Small differences are inconclusive. No exclusive-machine claim is made.

The interpreter now processes an immediate and a numeric consumer together when registers and fuel allow. Reading a UTF-16 unit or code point with a numeric index can borrow the original string. Pure numeric sort comparators reuse the existing callback evaluator. Keyed collections reuse checked handles and mix numeric keys directly, preserving NaN and signed-zero equality. The changes were tested together. The table cannot isolate each change.

A change counts as repeatable here when the median paired time changes by more than 5% and at least 12 of 16 rounds agree on direction. Eleven cases improved, none regressed and 28 remained inconclusive. Iterator dispatch, proxy property reads, generator resumption and the remaining sorting cost warrant further profiling.

| Case | Before (ns) | After (ns) | Paired change | Faster / 16 |
|---|---:|---:|---:|---:|
| scalar | 89 | 58 | -33.5% | 16 |
| math | 9,831 | 3,378 | -65.7% | 16 |
| call | 5,134 | 2,675 | -50.0% | 16 |
| object | 8,820 | 7,660 | -15.7% | 15 |
| string | 4,863 | 4,731 | -2.5% | 9 |
| loop | 1,903 | 1,950 | -0.4% | 8 |
| branch | 14,314 | 11,967 | -11.0% | 12 |
| bitwise | 3,955 | 3,596 | -5.2% | 12 |
| float | 2,558 | 2,396 | -1.3% | 8 |
| builtin | 25,498 | 23,649 | -7.5% | 10 |
| closure | 8,933 | 7,592 | -4.9% | 11 |
| recursion | 17,394 | 17,366 | +5.3% | 6 |
| prototype | 3,973 | 4,830 | +0.4% | 8 |
| accessor | 11,311 | 11,234 | -1.6% | 9 |
| array | 16,154 | 12,377 | -5.5% | 12 |
| typed | 13,525 | 12,960 | -4.6% | 10 |
| map | 28,585 | 30,059 | +0.6% | 8 |
| set | 18,510 | 16,496 | -2.3% | 10 |
| unicode | 33,836 | 23,024 | -18.9% | 15 |
| bigint | 12,676 | 12,384 | -2.4% | 11 |
| regex | 28,859 | 26,981 | -3.4% | 11 |
| throw | 2,280 | 1,948 | -11.0% | 14 |
| iterator | 19,035 | 19,904 | +5.4% | 6 |
| convert | 16,559 | 15,895 | -1.9% | 9 |
| dsp | 25,983 | 27,986 | -2.5% | 9 |
| particles | 22,397 | 22,544 | -2.9% | 11 |
| events | 42,697 | 34,788 | -11.1% | 15 |
| json | 205,996 | 198,959 | +0.5% | 8 |
| pipeline | 80,995 | 79,950 | +2.9% | 7 |
| sort | 39,073 | 33,165 | -20.8% | 14 |
| generator | 30,148 | 27,232 | -0.5% | 8 |
| binary | 19,671 | 16,128 | -5.3% | 11 |
| classes | 37,246 | 37,608 | +1.7% | 8 |
| tokenize | 28,944 | 27,689 | -3.3% | 10 |
| dispatch | 15,696 | 15,445 | -3.4% | 12 |
| proxy | 73,664 | 75,950 | -3.0% | 10 |
| strings | 31,653 | 29,400 | -4.2% | 11 |
| prototypes | 170,900 | 177,916 | -1.7% | 10 |
| properties | 452,501 | 483,973 | +2.2% | 8 |

The first complete 16 pairs per case are shown. An additional 16 pairs for map, set and recursion gave −8.7%, +0.8% and −4.8% respectively. None of these three repeated wins in at least 12 of 16 rounds. Compare identical engine pairs with `--paired BEFORE AFTER` using the adapter stems. Keep repeat runs in separate reports.

### Direct array iterator calls

A separate 16-pair run compares the preceding allocation optimization with direct dispatch for built-in array keys and values. Times are median ns per evaluation. The change is the median of paired ratios minus one. The generator serves as a control. Neither workload reached parity with Boa. Do not combine these rows with the full matrix.

| Case | Before | After | Paired change | Faster pairs | Boa | QuickJS-NG | V8 |
|---|---:|---:|---:|---:|---:|---:|---:|
| iterator | 11,174 | 10,132 | −5.2% | 15/16 | 9,295 | 1,431 | 327 |
| generator | 14,768 | 14,165 | −4.1% | 12/16 | 11,054 | 1,841 | 2,187 |

### Combined iterator changes

This independent run pairs the same pre-dispatch build with direct array dispatch and one reservation for the two short result fields. The iterator still takes 1.073× Boa, 7.405× QuickJS-NG and 32.822× V8 by median paired ratio. The generator change is inconclusive. Timings are median ns per evaluation.

| Case | Before | After | Paired change | Faster pairs | Boa | QuickJS-NG | V8 |
|---|---:|---:|---:|---:|---:|---:|---:|
| iterator | 10,235 | 9,249 | −10.2% | 15/16 | 8,662 | 1,256 | 288 |
| generator | 13,461 | 13,243 | −0.2% | 9/16 | 9,768 | 1,663 | 1,918 |

### Generator resumption

Direct built-in next calls can resume suspended generators without constructing a general native invocation. Executing frames no longer clear registers that are inaccessible to readers and tracing until overwritten. Each batch compares the same two builds with 16 rotating pairs. Times are median ns per evaluation. Paired changes use individual ratios, so they can differ in sign from changes between independent medians. Across both batches the generator median ratio was 0.953 (26/32 faster). Only the first batch met the 12/16 consistency threshold. Array iteration was a control (1.008, 12/32 faster).

| Batch | Case | Before | After | Paired change | Faster pairs | Boa | QuickJS-NG | V8 |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| 1 | generator | 14,334 | 13,350 | −4.6% | 16/16 | 10,510 | 1,837 | 2,102 |
| 1 | iterator | 9,903 | 9,920 | +0.4% | 7/16 | 9,294 | 1,357 | 319 |
| 2 | generator | 16,952 | 17,625 | −5.4% | 10/16 | 14,765 | 2,178 | 2,881 |
| 2 | iterator | 13,328 | 13,771 | +4.0% | 5/16 | 15,524 | 1,614 | 516 |

## JSON and property diagnostics

This independent 12-case suite keeps the 39-case baseline unchanged. Each value is the median ns per checked script over 16 rotating rounds, before the serializer lookup change. Each engine runs in a separate process. Setup and checks are timed. V8 can optimize repeated writes and constant data. These are workload times, not isolated operation latencies.

Parse reads eight records from a JSON literal. Stringify constructs the equivalent literal objects and compares the entire output. Text only sums UTF-16 units with charCodeAt and does no JSON conversion. Fixed and dynamic cases access one record using a constant name or alternating names. Mono and poly traverse four records of uniform or varying shape. Each of these loops performs 64 accesses and reads back a checksum. Write-new adds 32 computed names, including the cost of creating the strings.

| Case | Ruvex | Boa | QuickJS-NG | V8 |
|---|---:|---:|---:|---:|
| json-parse | 41,840 | 68,479 | 6,452 | 1,702 |
| json-stringify | 91,014 | 41,786 | 11,246 | 615 |
| json-text | 116,371 | 69,333 | 22,041 | 540 |
| read-fixed | 4,109 | 8,748 | 3,548 | 268 |
| write-fixed | 4,229 | 8,159 | 3,634 | 254 |
| read-dynamic | 6,152 | 18,889 | 6,672 | 777 |
| write-dynamic | 7,285 | 29,988 | 6,758 | 784 |
| read-mono | 8,356 | 17,007 | 6,152 | 389 |
| write-mono | 9,076 | 16,885 | 5,806 | 381 |
| read-poly | 9,060 | 18,379 | 6,277 | 390 |
| write-poly | 8,900 | 17,817 | 6,078 | 383 |
| write-new | 35,115 | 25,530 | 9,087 | 3,745 |

A separate 16-pair follow-up borrows names for own data fields of ordinary records and bypasses the hook phase for primitive values without a replacer or BigInt. Stringify improved in 16/16 pairs with a median paired reduction of 13.3%. The independent medians in ns were 88,949 before and 75,642 after, against Boa 39,262, QuickJS-NG 10,476 and V8 565. Parse was unchanged in code and served as a control (−2.8% paired).

### Parsing records without a reviver

The token build saves short unescaped key offsets and numeric array indices, avoids a second decoding loop for plain strings and uses local scratch for short numbers. The final build also reuses two traced slots per nesting level. Callable revivers keep the source-record path. In 16 rotating pairs, parsing eight records improved in every round against both earlier builds. Median paired time was 0.273× Boa and 3.015× QuickJS-NG. Dynamic property creation was an independent control. Values below are median ns per checked script.

| Case | Before | Tokens | Final | Paired change | Wins vs before | Boa | QuickJS-NG | V8 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| json-parse | 31,395 | 25,322 | 15,555 | −50.9% | 16/16 | 56,746 | 5,072 | 1,507 |
| write-new | 30,692 | 29,740 | 29,260 | +0.8% | 6/16 | 22,184 | 7,639 | 2,914 |

### Serialization buffers and key snapshots

A second experiment compared three consecutive builds in the same 16 rotating rounds. The starting build includes the preceding lookup change. The next appends borrowed UTF-16 fragments as one atomic segment. The final build also collects ordinary record keys directly, one field per step, before any getter can run. Times are median ns per checked script. Stringify took 20.0% less time by paired median against the starting build (15/16 faster) and 10.7% less against fragments alone (14/16). Parse was a control (−1.8%, 9/16). The final stringify ratio was still 1.59× Boa and 6.14× QuickJS-NG.

| Case | Start | Fragments | Both | Boa | QuickJS-NG | V8 |
|---|---:|---:|---:|---:|---:|---:|
| json-stringify | 80,828 | 76,755 | 68,718 | 42,258 | 11,030 | 643 |
| json-parse | 41,037 | 41,037 | 38,871 | 71,301 | 6,206 | 1,784 |

### Reusing serializer frames

One traced buffer now holds a fixed-width frame for each active nesting level. Siblings reuse cleared slots. The key snapshot, output text and guest objects are separate costs. The starting build includes both changes above. In a separate 16-pair run, stringify improved in every round and its median paired time fell 13.0%. Its paired time remained 1.40× Boa and 5.14× QuickJS-NG. Parse served as a control (+1.7%). Values below are median ns per script, not peak memory measurements.

| Case | Before | After | Boa | QuickJS-NG | V8 |
|---|---:|---:|---:|---:|---:|
| json-stringify | 60,161 | 50,860 | 37,826 | 9,419 | 499 |
| json-parse | 33,549 | 34,578 | 61,272 | 5,358 | 1,563 |

### Streaming primitive members

[QuickJS-NG](https://github.com/quickjs-ng/quickjs/blob/v0.18.0/quickjs.c#L49091-L49164) appends to a shared buffer and reads arrays by integer index. [Boa](https://github.com/boa-dev/boa/blob/337a3668a0dc86dd401ea20906e782249a64a228/core/engine/src/builtins/json/mod.rs#L885-L1080) collects fragments before combining them. These implementation differences alone do not establish the cause of timing gaps.

Ruvex streams compact primitive fields of ordinary objects until the next observable operation requires a snapshot of the remaining keys. The array change omits index string creation for own primitive elements without a replacer. Accessors, proxies, BigInt and nested objects retain observable lookup and conversion. Three builds ran together for 16 rotating rounds. The table gives median ns per checked script and paired changes against the starting build. The record workload won only 10/16 pairs against Boa, below the stable-win threshold. The other two workloads won none against Boa.

| Case | Before | Records | Both | Change | Wins vs before | Boa | QuickJS-NG | V8 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| json-stringify | 61,094 | 39,922 | 39,257 | −37.7% | 16/16 | 42,473 | 10,619 | 678 |
| json-numbers | 41,719 | 40,789 | 28,359 | −28.3% | 16/16 | 16,430 | 5,870 | 594 |
| json-mixed | 42,555 | 37,463 | 31,658 | −20.8% | 13/16 | 21,545 | 6,044 | 571 |

### Bounded scalar batches

Dense primitive arrays can write up to 16 elements into one local UTF-16 buffer before appending. Each element consumes one native step. The run stops before a string, object, BigInt or accessor. The same decimal formatter handles both paths. In 16 new rotating pairs the numeric case won 15/16 against Boa and took 2.22× QuickJS-NG by paired median. Mixed inputs improved in only 11/16 pairs against the previous build. Object arrays showed no consistent improvement. Absolute medians in ns vary across runs.

| Case | Before | After | Change | Wins vs before | Boa | QuickJS-NG | V8 |
|---|---:|---:|---:|---:|---:|---:|---:|
| json-stringify | 60,617 | 61,965 | +1.7% | 8/16 | 62,740 | 16,850 | 938 |
| json-numbers | 39,035 | 16,337 | −58.5% | 16/16 | 25,188 | 6,974 | 756 |
| json-mixed | 44,123 | 35,220 | −17.0% | 11/16 | 30,075 | 8,280 | 986 |

### Short strings and adjacent fields

The batch build quotes short strings into bounded scratch space and processes up to eight ordinary fields per step, charging each field. The final build also writes safe integer digits directly to UTF-16. Both paths share escaping and decimal rules with the general implementation. The table shows median ns and paired changes relative to the start of this run. Only the object case improved consistently against the starting build. Against Boa the final build won 11, 15 and 3 pairs respectively. The extra integer change alone did not show a consistent win over batching.

| Case | Start | Batch | Final | Change | Wins vs start | Boa | QuickJS-NG | V8 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| json-stringify | 50,549 | 43,241 | 44,000 | −13.0% | 13/16 | 53,047 | 13,303 | 1,095 |
| json-numbers | 14,888 | 15,587 | 13,874 | 0.0% | 8/16 | 21,896 | 7,727 | 726 |
| json-mixed | 31,499 | 25,455 | 30,640 | −9.3% | 11/16 | 23,028 | 6,652 | 640 |

```sh
python tools/engine_matrix.py . target/serialization BEFORE RECORDS BOTH NG V8 BOA_ENGINE --serialization
python tools/engine_report.py . target/serialization --serialization --candidate BOTH
```

The extended serialization suite retains all three original workloads and adds string arrays, escaped text, long record values and strings exceeding a batch buffer. Each workload checks the entire serialized string. Timing includes input construction and result validation. Report these seven cases separately from the original three.

```sh
python tools/engine_matrix.py . target/serialization-extended BEFORE AFTER NG V8 BOA_ENGINE --serialization-extended
python tools/engine_report.py . target/serialization-extended --serialization-extended --candidate AFTER
```

```sh
python tools/engine_matrix.py . target/data RUVEX NG V8 BOA_ENGINE --data
python tools/engine_report.py . target/data --data
```

### Record parsing and round trips

The records runner includes an isolated parse case and four round trips. The latter parse twelve records, serialize the result and compare every UTF-16 unit against the expected output. The inputs vary field order, repeated names and nesting. A duplicate keeps its original position and takes the final value. Round-trip timing includes serialization and validation.

Split long runs into half-open trial ranges. Use a fresh directory per range and identical adapter binaries, case order and adapter order throughout. Rotation follows the absolute trial number. Run the batches serially, then report all folders together. Missing or duplicated trials, changed source and different adapter hashes invalidate the report.

```sh
for start in 0 4 8 12; do
  python tools/engine_records.py . "target/records-$start" BEFORE AFTER NG V8 BOA_ENGINE \
    --cases json-parse record-fixed record-shuffled record-duplicate record-nested \
    --trial-range "$start" "$((start + 4))"
done
python tools/engine_report.py . target/records-0 target/records-4 target/records-8 target/records-12 \
  --records --candidate AFTER --cases json-parse record-fixed record-shuffled record-duplicate record-nested
```

For the parse-only variants, replace the four `record-` case prefixes with `parse-record-` in both commands. These use identical input bytes and check the sum of every record’s `score` after parsing. Timings include field access and summation. Keep them separate from round-trip results.

### Unicode construction and matching

`unicode-fill` writes 128 supplementary code points and checks the array length and endpoints. `unicode-build` performs the same writes followed by `String.fromCodePoint.apply` and checks the UTF-16 length and both endpoint code points. The regular expression cases use prebuilt 512-unit UTF-16 inputs and check both full acceptance and rejection after appending one invalid character. The property cases cover a single interval, two scripts, gaps in a negated property and four scripts. Subtracting these independent timings does not isolate the cost of one function.

```sh
python tools/engine_records.py . target/unicode BEFORE AFTER NG V8 BOA_ENGINE --cases unicode-fill unicode-build unicode-ascii unicode-astral unicode-mixed unicode-letter unicode-latin unicode-gaps unicode-scripts
python tools/engine_report.py . target/unicode --records --candidate AFTER --cases unicode-fill unicode-build unicode-ascii unicode-astral unicode-mixed unicode-letter unicode-latin unicode-gaps unicode-scripts
```

### Named property deletion

The `delete-{head,middle,tail}-{32,96,192}` cases build an ordinary object, delete a named property, check absence, read every survivor and reinsert the missing name. Compare with `numbered-96` as a no-deletion control. Each timing includes construction and key formatting.

Large all-string records keep their lookup directory across deletions. The directory repairs linear probing clusters in place. Removing a middle field still shifts subsequent descriptors and repairs their offsets, so deletion itself can take linear time. The next lookup retains expected constant time. Small records revert to a scan below 24 fields. Numeric indices and symbol suffixes retain their own ordering rules.

### Sorting and storage

The matrix runner allows 280 seconds per batch including warmup. Use separate output directories and disjoint `--trial-range START STOP` intervals to split a long run. The stop index is exclusive. After a timeout the completed rows stay on disk for diagnosis. Rerun the affected interval in a new directory. A partial set cannot pass the report check.

After both merge runs have been initialized, numeric comparisons can reuse the same checked callback for several pairs. Every comparison consumes its ordinary instruction budget. The remaining elements of a run can be copied together, charging one step per item. A comparator that requires guest execution continues through the regular callback path. Tagged snapshots also batch consecutive numeric pairs. They stop before a nonnumeric pair so that object conversions, exceptions and the ordering of undefined values remain observable. Once one run is exhausted, the remaining slots can be copied within the same traced buffer.

The `sort-number-{n}` and `sort-mixed-{n}` cases build a descending list, sort with a subtraction comparator, and check every element and the checksum. The mixed case replaces the last element with the string `"1"`. Choose 32, 128 or 512 elements. Larger cases may require separate trial ranges.

During snapshot construction the engine can read consecutive own data elements without re-entering the property lookup loop. After comparison, it rechecks the destination and replaces only existing writable data slots. A hole, accessor or rejected write ends the batch before the ordinary operation at that index. Each element still consumes a step. The benchmark includes array construction, sorting and verification, so its elapsed time cannot isolate either phase.

The private merge snapshot of an in-place sort can store numeric values as binary64 while keeping its eight continuation slots traced. An input length of 32 through 4096 bounds the transition work. The first nonnumeric snapshot value causes a one-way conversion to tagged slots before publication. The logical heap budget and tracing work still count all initialized slots. The source array keeps its original representation, including holes and descriptors. This optimization does not apply to the returned array of `toSorted`.

### Numeric argument lists

The `fill-tail-{n}` scripts create an array of length 80, 640 or 5120, fill its first four fifths with 1 and its remaining fifth with 2, then check the length and values on both sides of each range. Report backing capacity separately from logical heap charges and process RSS.

Use `codepoints-{kind}-{n}` for one conversion and `reuse-{kind}-{n}` for 16 conversions on the same array. Choose `bmp`, `pairs` or `mixed` and 8, 128, 256 or 257 elements. Each call checks UTF-16 length and the last code point. The two larger sizes straddle the bounded temporary buffer. Both tests include array preparation.

The `reduce-{op}-{n}` records use `max`, `min` or `hypot` and 8, 128 or 512 elements. Each script calls the function 16 times via `apply` and checks the accumulated result and both endpoints. Interior zeros keep the expected norm exact. These records measure the full call path for sparse numeric signals stored in dense arrays. They do not measure arbitrary floating-point distributions.

```sh
python tools/engine_records.py . target/reductions BEFORE AFTER NG --cases reduce-max-128 reduce-min-128 reduce-hypot-128
python tools/engine_report.py . target/reductions --records --candidate AFTER --cases reduce-max-128 reduce-min-128 reduce-hypot-128
```

## Preparation and memory

Medians across 39 per-script medians. Preparation includes each adapter’s parse and compile calls and Ruvex task setup. Lazy work can move to warmup. RSS is the entire process after measurement, including VM libraries, JIT and retained pages. Neither metric isolates parser speed or live JS heap.

| Engine | Preparation (µs) | RSS (MiB) |
|---|---:|---:|
| Ruvex | 201.3 | 5.85 |
| QuickJS-NG | 110.8 | 4.50 |
| V8 | 317.9 | 20.29 |
| Boa | 658.1 | 7.17 |

## Reproduction

Use Windows x86-64 and ordinary Release builds. The baseline uses Rust 1.95 for Ruvex and Boa. Separate processes run the same UTF-8 script, reuse one compiled script and context, warm up 1,000 times and collect seven batches of 1,000 verified numeric results. Ruvex uses Task restart with 1,000,000 fuel per invocation and 65,536 bytes for registers. Take the median batch mean, then the median of 16 rotating rounds. Scripts run serially in groups. No timing samples are dropped. Process startup is excluded. V8 uses its default JIT. This synchronous matrix does not cover job queues, module loading, Intl, GC pauses or frame latency.

The [matrix](../tools/engine_matrix.py) defines inputs and expected values. The last three tasks use [Boa scripts at v0.22](https://github.com/boa-dev/boa/tree/337a3668a0dc86dd401ea20906e782249a64a228/benches/scripts). The runner verifies the original files and wraps each script in a fresh function calling main. String concatenation runs 40 iterations, prototype traversal 32 per depth and property access 20 per shape group. Setup runs inside the timed invocation. These are scaled derivatives, not official Boa scores.

Use Python 3.12 with psutil. Run the [adapter generator](../tools/engine_adapters/prepare.py) with Python. It creates separate Cargo projects in `target/engine-adapters` for ruvex, quickjs_ng, v8 and boa. Generate a lockfile in each, fetch locked dependencies and build each with Cargo in locked offline release mode. The bindings are rquickjs-sys 0.15.0 and v8 158.1.0. Use a checkout of the pinned Boa revision for the fixtures. Replace the four adapter arguments below with executable paths. For short runs use `--cases` and a different output directory per group. Pass all directories to the [report checker](../tools/engine_report.py).

```text
python tools/engine_matrix.py BOA/benches/scripts target/results RUVEX NG V8 BOA_ENGINE
python tools/engine_report.py BOA/benches/scripts target/results
```

## Historical six-script snapshot

The following older timings used Boa 0.20.0 and a different Ruvex build. Keep them separate from the matrix above.

### Warm execution

Median nanoseconds per execution, including entry into the engine and numeric result verification. Lower is faster. Each process compiles one script once and reuses its execution context. All 480 processes returned the expected values across the four engines and a separate Ruvex lifecycle control.

| Script | Ruvex | V8 | QuickJS-NG | Boa |
| --- | ---: | ---: | ---: | ---: |
| 6 × 7 | 50 | 85 | 172 | 169 |
| Arithmetic × 64 | 3,428 | 500 | 2,895 | 42,242 |
| Function calls × 32 | 1,968 | 475 | 2,682 | 78,874 |
| Property updates × 32 | 4,454 | 453 | 2,298 | 22,708 |
| String appends × 16 | 3,031 | 484 | 1,424 | 12,817 |
| Sum loop × 100 | 1,502 | 239 | 4,053 | 14,971 |

Ruvex beat QuickJS-NG in 16, 1, 15, 0, 0 and 16 of 16 paired rounds respectively. V8 had the lowest median on all but the scalar script. The scalar measures call overhead as much as arithmetic. The string script includes the final equality check. None of these timings measures startup, compilation, peak memory or latency tails.

### Task lifecycle

| Ruvex (ns) | Scalar | Arithmetic | Calls | Properties | Strings | Loop |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Same task, `restart` | 50 | 3,428 | 1,968 | 4,454 | 3,031 | 1,502 |
| Fresh task, `execute` | 22 | 3,482 | 2,049 | 4,519 | 2,987 | 1,654 |

The one-shot API can take a shorter path for simple results. The difference between rows includes API overhead and retained state. It does not isolate allocation cost. [Restart semantics](scripts.md#repeating-an-entry-in-one-task) matter when a script modifies its realm.

### Measurement protocol

- Windows x86-64, serial execution. Ruvex used Rust 1.88.0 Release, the portable interpreter and no PGO. The measured development snapshot includes changes after [`b11beae`](https://github.com/zz-ai-creator/Ruvex/commit/b11beae17801daaed52537417af17e20b0e44ad6). The source fingerprint below identifies the measured tree, not a release.
- V8 used the Rust `v8` binding 158.1.0 with default JIT settings and `Script::run`. QuickJS-NG 0.18.0 used `rquickjs-sys` 0.15.0 with compile-only evaluation followed by `JS_EvalFunction`. Boa 0.20.0 used `Script::parse`, `codeblock` and `evaluate`. Each adapter ran in its own process. The engines have different compilation and optimization strategies.
- Ruvex used `compile_script`, a 65,536-byte register budget and 1,000,000 fuel units per invocation. The primary path used `Task::resume` with `restart` between runs. The control used `execute` on the same program.
- Rotate script and engine order over 16 rounds. Start a fresh process per round, script and configuration. Exclude file reads, startup and initial compilation. Warm up with 1,000 executions, then time seven batches of 1,000 executions. Check every numeric result. Divide each batch duration by 1,000, take the median of seven means, then the median of 16 process values. Round only the displayed results.
- Source SHA-256: `77cdf1f1c6b3d2d92976ba615479770237197a09499a35510e30f2664a117ee0`. Hash the sorted paths under `crates/` for Cargo.toml files and Rust files under src. For each entry concatenate the repository-relative UTF-8 path with forward slashes, a zero byte, file bytes with LF line endings and a zero byte.

### Inputs

Generate the six source strings outside the timed region. Run each as a Script. Only the final case uses a JavaScript loop. The generator and expected results are shared by all adapters.

```js
const scripts = {
  scalar: "6 * 7;",
  math: "var x=1;" + "x=(x*3+7)%1009;".repeat(64) + "x;",
  call: "function step(a,b){return (a*3+b)%1009;}var x=1;" +
        "x=step(x,7);".repeat(32) + "x;",
  object: "var p={x:1,y:7};" + "p.x=(p.x*3+p.y)%1009;".repeat(32) + "p.x;",
  string: "var s='';" + "s=s+'ab';".repeat(16) +
          "s==='" + "ab".repeat(16) + "'?42:0;",
  loop: "(function(){let s=0;for(let i=0;i<100;i++)s+=i;return s})()"
};
const expected = [42, 66, 393, 393, 42, 4950];
```

See the [evaluation protocol](evaluation.md) for broader workloads. These results establish no application-level performance ranking.
