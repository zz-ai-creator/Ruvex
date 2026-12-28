# Minimal own-property reads

[Probe](../benchmarks/types/simple_read.rs) · [Runner](../tools/simple_read.py) · [Access sites](ACCESS_SITES.md)

The object borrows a unique, ordered key slice and owns an equally long boxed
slice of values. Each access site holds one ordinal (8 B on x64). Check the
current key at that ordinal, then fetch the current value. On a miss, search
the keys linearly. Neither receiver nor value is cached. An absent key returns
None. There are no hidden slots, attributes, deletions, private suffixes,
prototype lookups or object writes in the traces. A hit is O(1), a miss O(n).
An ordinal can survive a change to both key and layout if the new key is
actually at the predicted position.

## Measured costs

Median ns/read on x64, diagnostic-general release, 128 receivers, 524,288
reads per case, four paired seeds in reversed order on one logical processor.
Each pass starts cold. Time includes row selection and the rolling numeric
digest. The counting pass, construction and final state verification are
outside the timer. All observations use finite fractional numbers. The
compiler can simplify a decoded value consumed immediately as a number.
This measures no escaping tagged result or arbitrary mixed-value operation.

| Path | 16 fields, first key | Key changes every 1,024 reads | Alternating layouts | 127 fields, irregular changes |
| --- | ---: | ---: | ---: | ---: |
| Known slot, borrowed f64 | 1.56 | – | – | – |
| Linear search, borrowed f64 | 1.99 | 3.77 | 3.82 | 23.32 |
| Position, borrowed f64 | 2.20 | 2.22 | 4.08 | 4.36 |
| Position, borrowed Scalar | 2.42 | 2.43 | 4.29 | 4.63 |
| Position, borrowed Boxed decoded to Scalar | 2.71 | 2.62 | 4.55 | 4.74 |
| Position, checked Heap handle and Boxed decoded to Scalar | 2.96 | 2.90 | 4.94 | 5.29 |
| Direct with position | 11.11 | 11.06 | 11.31 | 11.95 |
| Shape with one-way site | 11.89 | 11.96 | 13.74 | 12.16 |
| QuickJS-NG 0.18.0 native | 3.63 | 3.61 | 3.66 | 3.94 |
| QuickJS-NG with external one-way adapter | 2.29 | 2.35 | 6.74 | 3.49 |

Borrowed receivers are resolved once before the pass. The checked variants
resolve a generation-checked handle in every iteration. All position variants
use the actual key, including its identity bits. The first-key case reaches
99.9998% hits. Linear search already stops at its first comparison. Rotating
the requested key every 1,024 operations reaches 99.90% hits across the slot
range. Two layouts alternating every operation miss on every read. Changing
the layout every 19 operations and key every 53 yields 93.04% position hits
and 92.95% shape/key hits. Validate both rules separately.

Forcing only Direct read_at and Shape read_site inline gave 11.03 and 12.00
ns for the fixed key. In a separate paired control, removing the dormant
mutation block in the driver gave 11.18 and 11.98 ns against 10.96 and
11.87 ns. Neither change explains the gap. The simple path shows that
generation checks and decoding can coexist with low latency on this workload.
It does not isolate the cost of each omitted storage invariant.

## Reproduction

Use the access_sites binaries from [the build procedure](ACCESS_SITES.md#complexity-and-reproduction).
Run `python -B foundation/tools/simple_read.py OUTPUT`. The optional `--inline-control`
uses a separate build named inline with only the two read entry annotations
changed to inline(always). Keep distinct Cargo targets. For the separate
read-only control use the ordinary source with the step.edit block removed
and reject nonzero edit schedules. Repeat both case sets at 262,144 reads.
Use only the benchmark driver. No VM or library implementation is changed.
