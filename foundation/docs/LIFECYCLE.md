# Dynamic container measurements

[Capacity profiles](PROFILES.md) · [Object layouts](ADAPTIVE.md) · [Probe](../benchmarks/types/lifecycle.rs) · [Trace checker](../tools/lifecycle.py)

## What counts

1. **P0.** Time creation, all appends, private-key exchanges and release of
   each receiver. Sum the phases for one complete population. Exclude input
   generation, shared store creation, atom preparation, verification and final
   teardown of the shared store. Process counters include those costs.
2. **P1.** Keep a synchronized stress case and an interleaved population.
   Each has 4,096 owners. Synchronized owners start together and append 96
   elements each. Staggered owners start in frames 0–31 with lengths 1–96.
   At each frame create, append, exchange, check departing owners and release,
   in that order. Exchange up to four oldest object keys for distinct new
   keys. Arrays only append. Never pre-size the values to the final width.
3. **P2.** Join uninstrumented append times with a separate capacity audit by
   frame. A growth sample is a whole append batch with at least one increase
   in physical value capacity. Keep the number of such samples, nearest-rank
   P99 and maximum. Separately report P99 and maximum over all frame totals.
   Neither distribution gives the latency of a single allocation.
4. **P3.** Report process cycles, CPU time, peak working set and commit
   separately from container storage. Count relocations when live data moves
   to another address during an append. Sum the prior initialized payload
   bytes for these events, including inline spills. Exclude directory and
   index changes, owner arena growth, exchanges and hidden allocator traffic.
   This estimate does not measure memory bus traffic. Keep the audit out
   of all time and process samples.
5. **P4.** Retain single steps, adjacent widths and the 16-width array sweep
   as diagnostics. Inspect discrepancies above 15% in both the main and
   held-out orders. Compare whole sweeps and absolute peaks before changing
   policy. The two implementations grow at different steps.

## Reproduction

In the Foundations workspace use a locked Release build and one processor.
Save each binary before changing features. Repeat for each profile, adding
`bench-compact` or `bench-throughput` to both feature sets as needed.
Only the storage-audit feature exposes buffer observations.
The probe emits aggregate counters without addresses.

```sh
cargo build --locked --offline --release -j1 -p foundation-probe --bin lifecycle --features diagnostic-general
cargo build --locked --offline --release -j1 -p foundation-probe --bin lifecycle --features diagnostic-general,storage-audit
```

Run each saved binary with `SEED array|object sync|stagger wide|packed|mixed`.
Use the same plan for every arm. From a 32-bit unsigned seed update
`s = s * 1664525 + 1013904223` with wrapping arithmetic. Take the upper 16
bits after each update. In staggered mode draw twice per owner in ID order
for start modulo 32 and length modulo 96 plus one. Key j has value j + 0.5.
Clients consume live entries in insertion order and fold the upper 40 bits
of each binary64 value plus its key index into a wrapping base-31 checksum.
Fold each departing owner's checksum into a cumulative base-31 checksum.

The raw columns are frame, create/append/exchange/release counts, the four
phase times in ns, capacity increases, nonempty moves, relocated bytes and
checksum. Pass a timed file and an audited file per arm in a fixed order.
Repeat the group for each run. The checker rejects mismatched schedules or
checksums and pools individual frames before computing percentiles.

```sh
python -B foundation/tools/lifecycle.py --arms 3 old.time old.audit current.time current.audit control.time control.audit
```

The comparison uses the three-profile source snapshot taken before these
changes. Only the probe, its feature declarations and observation hooks were
backported for the lifecycle control. The remaining controls use the frozen
binaries. Main seeds were 318347, 987641, 19183 and 691117. Holdouts were
73693 and 45389. Each permutation was repeated in reverse. Runs were serial
on a single logical processor under shared system load. Each layout received
equal repetitions. Reported medians pool 36 Rust samples per profile and
12 samples of one native control. The primary profiles are Compact for
arrays and Balanced for objects. Other profiles are measured separately.

The external x64 QuickJS-NG 0.18.0 control uses MSVC /O2, numeric JSValues,
`add_fast_array_element`, private null-prototype shapes prepared at creation,
`find_own_property`, `add_shape_property` and `delete_property`. The Rust
object has four inline cells and four admitted successors. Rust retains
shared prefix edges, while the C shape is private. Neither driver caches a
property offset at the access site. They measure native storage costs.
No VM, bytecode, parser, JS execution or Test262 result is implied.

## Changes and trade-offs

Compact arrays reserve one cell for a singleton. From the second append
they use the regular minimum of four cells or 48 bytes, clipped to the
dense limit. The logical extent and sparse admission rule stay unchanged.
For three packed elements this can retain six slots instead of four.
A 64-byte trial improved some timings further but could exceed the
Balanced reservation for small owners. The first four-cell trial left
large, variable delays in the narrow-cell sweep.

Flexible and adaptive objects use a dense directory of private changes.
A receiver holds an index. The first private name reserves room before
publishing the change and reuses a vacant cell where possible. Removal
moves the last record to the hole and repairs the moved owner's index.
The last private removal releases the directory. A partial drain can
retain unused directory capacity. Historical shapes and the independent
dictionary remain separate. No branch or width threshold changed.

## Measurements

Times below are milliseconds. Cycles are millions per process. Memory is
peak working set in MiB including the plan and process overhead. The last
two columns give growth-batch P99 and maximum over all frames respectively.

| Population | Arm | Cycle time | CPU cycles | MiB | Growth P99 | Max frame |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Staggered arrays | Frozen | 4.057 | 26.91 | 9.85 | 0.117 | 0.241 |
| | Compact | 3.774 | 26.34 | 9.97 | 0.110 | 0.256 |
| | QuickJS-NG | 6.454 | 33.64 | 11.39 | 0.128 | 0.298 |
| Staggered objects | Frozen | 6.662 | 34.75 | 11.08 | 0.115 | 0.189 |
| | Balanced | 6.467 | 33.86 | 11.27 | 0.112 | 0.210 |
| | QuickJS-NG | 15.551 | 54.89 | 14.88 | 0.241 | 0.580 |
| Synchronized arrays | Frozen | 5.469 | 33.80 | 14.26 | 1.279 | 1.320 |
| | Compact | 5.076 | 32.78 | 14.22 | 1.650 | 1.926 |
| | QuickJS-NG | 10.961 | 47.31 | 21.35 | 1.732 | 1.949 |
| Synchronized objects | Frozen | 8.979 | 44.56 | 15.89 | 1.805 | 2.466 |
| | Balanced | 9.134 | 44.54 | 16.18 | 2.018 | 2.074 |
| | QuickJS-NG | 28.083 | 86.95 | 33.04 | 4.821 | 5.423 |

Synchronized arrays had 32,768, 28,672 and 53,248 growth events respectively,
with 3.97, 3.90 and 17.75 MiB of relocated initialized payload. For synchronized
objects the corresponding counts were 20,480, 20,480 and 45,056, with 3.88,
3.88 and 17.68 MiB. Directory traffic is outside the object byte estimate.

### Tail repeat

An additional 24 synchronized passes varied the arm order in reversed
pairs. Each Rust profile ran all three layouts. The control ran once per
pass. Growth P99 was 1.576, 1.700 and 1.872 ms for frozen arrays, Compact
and QuickJS-NG respectively. The increase against frozen persisted at 7.9%.
Objects measured 2.272, 2.246 and 6.007 ms, so the earlier increase did
not repeat. The largest Rust append batch in both populations and both
samples occurred on write 65 in Wide. QuickJS-NG peaked on write 95.
The current all-frame P99 was 0.913 ms for arrays and 1.304 ms for
objects, compared with 0.921 and 1.336 ms frozen. These results describe
shared-load runs. They do not establish an isolated latency bound.

### Diagnostics

| Family | Frozen ms | Current ms | QuickJS-NG ms |
| --- | ---: | ---: | ---: |
| Compact array boundary sweep | 74.804 | 66.928 | 88.220 |
| Balanced sharing, all phases | 13.295 | 12.862 | 12.742 |
| One exchange, summed over 16 batches | 0.430 | 0.271 | 0.168 |
| Sixteen exchanges, summed over 16 batches | 4.398 | 4.356 | 2.506 |
| Split deletion, all phases | 118.849 | 121.072 | 114.233 |
| Mixed build and setup | 5.223 | 5.446 | 13.941 |
| Mixed holdout build and setup | 5.181 | 5.322 | 14.201 |

These families use the [profile protocol](PROFILES.md#reproduction).
Each exchange batch has 256 receivers. Zero-exchange timers are excluded.
The array sweep improved in 46 of 48 width/layout pairs against frozen and
39 of 48 against QuickJS-NG. Its process medians were 196.94, 179.05 and
222.81 million cycles, with 11.02, 11.03 and 23.84 MiB peak working sets.
The largest retained array population was 7 MiB for both Compact arms.

The split-deletion scan took 52.28, 54.31 and 24.63 ms. Repeated exchanges
and scanning still need work. Across all three profiles, 38 sharing rows
and four individual append steps exceeded the 15% review threshold against
frozen in both partitions. A fast aggregate does not eliminate these costs.

### Checks

The manifest of 282 frozen files has SHA-256
`a81251cfde261a7dd61a19bf86499db3c1f8be2b12469e7c1adae247c4b8c766`.
The initial comparison matched 912 timing/audit pairs. The independent
tail repeat matched 336 pairs. Each arm was checked against the native
schedule and checksums. The 21-component control at 2,048 items measured
0.999 and 1.008 times frozen elapsed, with cycles at 0.998 and 1.007
in the main and holdout samples. Independent multiplication, division
and remainder measured 1.002, 1.003 and 0.998 times frozen.

The two edited libraries contain 1,178 nonblank, noncomment lines before
test modules, including the observation hooks, up from 1,114. Control
keywords grew from 112 to 120. The 64-file Runtime snapshot is unchanged.
Debug and Release passed 149 targeted tests each. The model verified 1,248
collection rows and seven rejection cases. Object and array differential
checks covered 4,434 rows. All 35 tooling tests passed. The Wasm check
was compilation only.
