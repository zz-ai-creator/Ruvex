# Experimental Cranelift numeric regions

This standalone embedding host has been run on Linux x86-64. The
Linux ARM64, macOS x86-64/ARM64 and Windows x64 paths require separate
platform validation. Systems that prohibit executable mappings fall back
to ordinary dispatch. It keeps the main
workspace's dependency audit, no_std libraries and unsafe-code prohibition.
The optional `ruvex-vm/jit` feature exposes a compiler interface. The
standalone host supplies a Cranelift 0.130.2 implementation. Existing CLI
and engine users do not enable or link it automatically.

From the repository root with Rust 1.95.0 and the locked dependencies cached:

```sh
cargo test --locked --offline --release --manifest-path tools/jit/Cargo.toml --features jit
cargo run --locked --offline --release --manifest-path tools/jit/Cargo.toml --features jit -- --jit --jit-stats example.js
```

An example script is `function sum(n){let s=0; for(let i=0;i<n;i++)s+=i; return s} sum(1000000)`.
The script host prints the final completion. It accepts `--no-jit` (default),
`--jit`, `--jit-force`, `--jit-threshold N`, `--jit-cache-size BYTES`,
`--jit-stats` and `--jit-dump-ir`. Force sets the threshold to one.
A disabled feature, unsupported target or absent native ISA leaves execution
in the interpreter. Hosts call `ruvex_jit::install(&mut task, config)` and
can freeze compilation, query counters or drop the cache with `disable_jit`.
Use a single task per execution thread.

## Execution contract

* A task owns a bounded table keyed by the end PC. Verified code units are
  immutable and have disjoint PC ranges. A fused comparison and taken
  backward branch identify an eligible header. The triggering pair is
  already paid for. The cache survives task restart and holds no guest values.
* Up to 96 words including the final comparison and conditional backedge.
  The body supports copies, constants, unary numeric operations,
  addition, subtraction, multiplication, division and read-only lexical loads.
  Bitwise operations and shifts use ECMAScript 32-bit conversion.
  Forward branches are split into SSA blocks. A join with an ambiguous
  output type rejects the region. The kernel counts skipped instructions
  in reserved slot 255 to refund the exact unused fuel.
* Numeric leaf functions up to 64 words use the scalar call guards. One
  lexical call at the loop header can inline a leaf with up to four register arguments after
  rechecking its target and stack budget. Inlined locals use slots 240–255.
  A method with register arguments on an invariant object can use the same path when a
  fresh descriptor lookup confirms a data property and the body ignores
  this. Larger pure numeric bodies can run as separately mapped callees
  with a private register window. Forward branches may return early.
  The VM checks captured numbers on every entry. A leaf can commit a
  terminal store of its result after all guards pass. Integer feedback can
  select checked add/subtract/multiply with an overflow or negative-zero
  exit. Independent adjacent arithmetic operations can use two SIMD lanes.
  Signed bitwise and shift expressions can stay in I32. Independent
  accumulator pairs with a common induction variable can stay packed
  across backedges. Count-only loops over an invariant captured bound
  can skip exact unit steps within the current fuel and poll budget.
  Numeric leaves may read several data properties from unmodified
  arguments after checking each descriptor at entry.
* A header property load from an invariant receiver can use four field
  position hints per site. Each entry checks the descriptor and any
  intervening prototype links. Shape transitions describe up to eight
  ordinary data fields with names up to sixteen UTF-16 code units long.
  Eligible indexed sums consume up to 1,024 elements per entry in groups of 64.
  Full Float64 windows use a synchronous read-only byte borrow. Other
  numeric formats and dense arrays copy into a private buffer.
  Dynamic input types and captured cells are checked again on each entry.
  Slots read before definition must be numbers. The comparison destination
  cannot be a numeric loop-carried input.
* Heat counts observed backedges and whole iterations consumed by the existing
  numeric batch runner. The default threshold is 1,000. A final fallthrough
  in a warmup batch can also count toward heat. Rejected sites are memoized.
  Unsupported sites keep the existing interpreter optimizations.
* A native call executes up to min(floor(fuel / width), poll_iterations) iterations.
  The default poll interval is 65,536 iterations, capped at 2^24.
  The loop tests the branch and the remaining count on every iteration.
  Return bits encode the count and the final branch outcome. The VM commits
  outputs, the Boolean, PC and fuel together. The interpreter handles any
  partial iteration. Type failure exits before entry with no guest effects.
  No mid-iteration speculation or GC roots are needed. Interrupt polling
  still follows the host's fuel slices. Compilation consumes host time.
* Default retained code budget 4 MiB, maximum 256 compiled sites, 1,024
  loop sites and 512 leaf sites, 64 KiB per region. Stop admitting code on saturation.
  Mapping size is page-rounded and checked on admission. Temporary compiler
  allocations, candidate mappings and metadata are outside this bound.
  Dropping or replacing the task's JIT releases all mappings. No persistent
  executable cache or eviction of active code. With a full byte budget,
  an eligible new site can reclaim the oldest idle kernel after 16 entries.
  The lifetime compilation cap still applies.
* A compact baseline emitter handles straight-line unboxed double leaves
  with copies, arithmetic and validated cell loads. The `baseline` feature
  alone builds this backend without Cranelift. The `jit` feature also
  supports promotion and uses Cranelift for other regions. Normally after
  5,000 iterations or 50,000 estimated bytecode words, one worker per task
  can compile a speed-optimized copy. Only code bytes cross the boundary.
  The owner accepts replacements of the same mapped size. Freezing drains
  pending work before measurement and prevents further promotions.

## Specialization limits

The multi-backedge function path verifies slot kinds to a fixed point,
rejecting unresolved types after eight passes. Slot 255 carries the signed
difference between static and executed words. Excessive work or insufficient
budget discards the private result and replays at the call boundary.
Simple single-loop functions retain loop OSR. Repeated integer exits can request
an F64 replacement before freezing. There is no general mid-frame deopt.

A closure can be elided at a loop header when its only use is the immediate
call and the verified body reads no environment or identity. Data and method
lookups retain polymorphic positions. The VM validates descriptors and copies
numbers before entry. String length uses UTF-16 units. Direct, guarded unary
calls can lower abs, sqrt, floor, ceil, trunc, fround and sign. No guest prototype is assumed stable.
The optimizing tier can mark an infrequent fallthrough cold for a single
biased forward branch and promotes cyclic functions at a lower threshold.

## Native boundary

Entry kernels use the host C ABI with two nonaliasing pointers. Eligible linked children use the same host calling convention with scalar F64 parameters and result.
Cranelift and mixed kernels also take a positive bounded u64 iteration limit. Only the dedicated indexed-load
kernel accepts a borrowed, possibly unaligned Float64 window of 512 to 8,192 bytes in whole 512-byte groups.
All register offsets derive from u8 indices, and cell offsets from a bounded
region or a masked index within the validated numerical window. Calls can only target a fixed RX child owned by the parent mapping. No guest-selected targets, unbounded addressing, external relocations
or traps are admitted. The CLIF verifier is enabled. Cranelift generates a
self-contained leaf, so the host uses codegen and frontend directly, without
a symbol resolver. The private mapping is written RW, sealed RX, borrowed
synchronously and unmapped when its last local owner drops it. Native compilation rejection
falls back to the interpreter. This experiment requires independent security
review before running untrusted programs. Fuel cannot constrain compiler
RSS, operating-system failures or native faults.

## Reproduce comparisons

Use empty ignored output directories. Put Cargo and temporary files under
target as described in the build guide. The independent manifests have their
own lockfiles. Populate the caches before offline builds. The Boa driver uses
Rust 1.100.0 and BOA_HOME can select a separate dependency cache.

* Put boa-dev/boa revision ddee16f3b89804868534d71e4fe734c065d2456f
  at target/boa and quickjs-ng/quickjs v0.18.0 at target/j/quickjs-0.18.0
  (codeload .tar.gz SHA-256 28bcd89aa3683fd2a946537e5ce3f11cc46b5cbf3383c7561aaef3df5ff9f1dd).
* Run `bash tools/jit/bench/build.sh`. This creates separate check and timing
  hosts and records raw, stripped and gzip-compressed ELF sizes.
* Prepare target/work/test262/tests.tar.gz and index/cases.jsonl using
  tools/conformance. For each mode off, auto, force in order run
  `bash tools/jit/bench/t.sh MODE`, then `bash tools/jit/bench/finish.sh MODE`.
  The latter retries pending cases and compares complete ledgers. Inspect
  summaries and regressions even if comparison returns nonzero. The hits
  file records compiled regions, native entries, iterations, compile ns, leaf calls,
  native fuel, guard misses and deoptimizations
  per task with code, potentially including retried tasks.
* On an idle host with CPUs 1 and 2 available run
  `bash tools/jit/bench/full.sh`, then run
  `python3 -B ../../tools/jit/bench/probe.py` from target/j.
  The same JIT-capable binary measures both runtime modes. Each process
  preloads the program, runs five times, then measures fifteen calls. Ruvex freezes
  compilation and restarts outside timing. Its small script wrapper and VM
  entry remain in scope. Each engine retains the realm. Runtime allocation
  and collection are included. Boa directly invokes main with optional AST
  optimizer disabled. V8 suites run each component once per call with setup
  and teardown outside the timer. The results are not official V8 scores.
* raw.jsonl fields are name, engine, exit status, sampled RSS high in KiB,
  output lines and diagnostics. The base row reports warm RSS and private
  dirty KiB. Other rows contain wall ns, process CPU ns, RSS KiB, private
  dirty KiB and output marker. RSS includes code and runtime. Polling about
  every 5 ms can miss peaks. The summary matches numbers, undefined or UTF-16
  lengths and V8 component counts. This is a sanity check only. Failed or
  differing cases are excluded from equal-weight geometric means.

For a size-only Thin LTO comparison, build the script host twice using
`cargo build --profile tuned --offline --locked --manifest-path tools/jit/Cargo.toml`
without and with `--features jit`, copying each output before the next build.
Run `strip --strip-all` on copies. Keep performance numbers from release
separate from tuned sizes. This host is a small embedding example; it is
not a replacement for the image and module commands in apps/cli.

For a five-way comparison, build the previous revision with the same bench
example and copy its enabled driver to target/j/previous before full.sh.
The runner rotates process order per script. coverage.csv reports timed
native entries, leaf calls, and the fraction of charged VM fuel executed
by native kernels. This fraction measures guest work, not CPU time.
Old drivers without fuel counters leave those columns empty. Guard misses
precede native entry. Deoptimizations require an exit from generated code.

### JIT ablation on Linux

With the `jit` feature, pass `--jit-disable hybrid,simd` to enable JIT
without those paths. Embedders can call `task.set_jit_disabled("hybrid,simd".parse().unwrap())`
after installation and before execution. Unknown names fail parsing.
The switches are per task and cannot be changed after site creation or freeze.

| Disabled name | Effect |
|---|---|
| reload | Reject terminal store, same-cell reload and return fusion |
| compact | Restore normal promotion of tiny captured baseline leaves |
| pair_loop | Disable exact series reduction of paired SIMD sums |
| fold_loop | Disable exact reduction of a positive integral constant sum |
| offset | Disable single register-plus-constant argument inlining |
| stride | Disable folding a nested empty count with a shared bound |
| hybrid | Skip baseline emission and start with Cranelift |
| promotion | Keep the first tier, useful with and without hybrid |
| unroll | Skip the full 64-value Float64 reduction kernel |
| simd | Use scalar loads and disable paired arithmetic |
| abi | Reject multi-argument loop call specialization |
| inline | Disable loop call resolution, including linked calls |
| linked | Inline eligible numeric children instead of linking |
| small_inline | Restore the eight-word threshold for multi-argument children |
| closure | Disable captured leaves, captured child inlining and virtual closures |
| parent | Require a cached activation for captured leaves |
| integer | Skip integer leaf specialization |
| constants | Skip local numeric constant propagation |
| ranges | Keep overflow and sign checks for integer arithmetic |
| property | Skip literal property kernels and method resolution |
| pic | Use ordinary lookup hints instead of polymorphic caches |

To reproduce from the repository root, use Boa checkout
`ddee16f3b89804868534d71e4fe734c065d2456f` under `target/boa` or pass
`--scripts PATH/benches/scripts`. Choose an allowed CPU with `--cpu`.

```sh
cargo build --release --locked --offline --manifest-path tools/jit/Cargo.toml --example bench --features jit
python3 -B tools/jit/bench/ablate.py "$CARGO_TARGET_DIR/release/examples/bench" target/comparison --before target/ab/base
```

The optional old driver must support the same BENCH_STEP line protocol.
Build it with only that protocol added to the old bench example. Omit
`--before` for same-binary ablation only. The runner starts each arm once,
warms five times, freezes JIT and rotates/reverses order for 15 rounds.
Only resume is timed. Samples hold elapsed and process CPU nanoseconds,
post-run RSS and private dirty KiB, and a result marker (strings use length).
Hit percentage measures native fuel divided by total charged fuel.
Probes are separate synthetic cases. Disabling a prerequisite can remove
dependent paths. Identical hit rates do not establish that a path ran.

For a focused regression run use `--regressions` with the old driver
built from 294bb76. The nested count is also a negative control for
the paired, constant and offset paths. Use the synthetic probes for
those paths. The runner requires identical charged fuel and result markers.
Only full inner counts with a positive integral bound can fold. Poll and
fuel limits cap the number of complete rows. The reduction paths require
exact numeric inputs and a bound on every intermediate sum. The generic
loop still handles large or fractional accumulators.

### Phase 20–36 matrix

The CLI accepts `--jit-profile`, `--jit-profile-json` (JSON Lines on
stderr), `--jit-dump-regions` (source bytecode) and `--jit-exit-stats`.
The profile records up to 2,048 keys by leaf start or loop end PC.
Attempts include warmup. A handled loop entry can include warming a site,
so use native fuel to measure coverage. Total time includes guards and
dispatch. Compilation time includes worker time and can overlap execution.
Unsupported bytecode and failed compilation can share a rejection category.
Use profiles separately from execution timing.

Each phase can be excluded with `--jit-disable p21,p24`, for example.
Phases 31 and 32 are experimental and default off. Request them with
`--jit-disable +p31,+p32`. An explicit exclusion takes precedence.
The task freezes its policy before decoding the first site.

| Phase | Scope and fallback |
|---|---|
| 20 | Optional site profile and exit counters. |
| 21 | Up to four arguments built from copies and register/constant binary operations. The original JS operand order is preserved. |
| 22 | Elide a single-use captured closure with two fresh cells and a verified numeric exit. No escaping reference or identity read is permitted. |
| 23 | Carry a guarded writable numeric capture across iterations. A separate path supports two disjoint update methods plus a read. Targets and bindings are rechecked every entry. Equal initial bit patterns conservatively reject the chain. |
| 24 | Inline numeric property leaves for a stable cell-loaded receiver. Revalidate data descriptors at every entry. |
| 25 | Direct host-register calls for closed, pure floating-point children. Other supported children use the memory ABI. |
| 26 | Reuse repeated identical data or capture reads within a pure leaf. No object survives between invocations. |
| 32 | Experiment with promotion of write-heavy captured leaves after sustained activity. |
| 28 | An unconditional jump leaving a compiled loop can restore the last complete header, refund skipped fuel and replay the exiting iteration. |
| 27 | Numeric conditions include NaN and signed zero semantics. Eligible bounded functions with several branches can run through a whole-function CFG. |
| 30 | Carry signed bitwise accumulators and unit induction values in integer registers with checked entry and an ordinary loop fallback. |
| 31 | Retain an integer kernel after widening when both fit. Retry an overflowing narrow operation on the wide version. |
| 29 | Float64 borrows, checked conversion scratch for Float32, Int32 and Uint32. The conversion buffer is allocated lazily. |
| 33 | Carry up to eight independent F64x2 pairs across backedges. No reassociation within a lane. |
| 34 | Guard the identity of unary numeric builtins before using trunc, fround and sign instructions. |
| 35 | A task may reuse identical relocation-free compact pages. A bounded weak map never pins code. Admission still charges a full mapping per site. |
| 36 | Straight-line arithmetic CSE keyed by opcode and ordered SSA operands. No motion across calls or CFG joins. |

Build the old driver at revision `0dc3c53` and the current driver using
the release command above. From the repository root, run

```sh
python3 -B tools/jit/bench/phases.py NEW_DRIVER target/jit-phases --before OLD_DRIVER
```

Use `--round 1` through `--round 4` to restrict the run. A single phase is
available through `ablate.py NEW_DRIVER OUT --before OLD_DRIVER --phase 28 --only basic/nested-loop probes/exit`.
The matrix uses one old process and two processes from the same new
binary. Later phases are excluded in both new arms. The arm named pN
also excludes phase N. Phase 32 keeps p23 off so call fusion cannot hide
the tiering decision. Phase 20 measures profiling overhead separately.
The runner verifies identical output markers and total fuel, and checks
that compile counts, compile time and promotion counts are unchanged
during timing. Use the old process for the cumulative comparison and
the pN process to isolate each change. A Boa control with no eligible
site does not establish a speedup. Synthetic probes are separate files.

### Phases 37–56

Run rounds 5 through 8 with the same drivers as above. For example,

```sh
python3 -B tools/jit/bench/phases.py NEW_DRIVER OUT --before OLD_DRIVER --round 7
python3 -B tools/jit/bench/ablate.py NEW_DRIVER FINAL --before OLD_DRIVER --production --only basic/call-loop properties/access
python3 -B tools/jit/bench/inspect_regions.py CLI tools/jit/bench/probes/nested.js DUMP
```

Use fresh output directories. The first four round numbers retain the
20–36 experiments. In per-phase mode the arm called default explicitly
opts into the measured phase. Both arms disable later phases. For 42
both enable 36, for 53 both enable 31, and for 54 both enable 32 and
exclude 23 to expose short methods. For 37 both profile. In production
mode default uses unmodified policy, prior excludes 57–80,
before runs the old binary, and interpreter omits JIT installation.
Use --no-interpreter to repeat without the slow control. A policy switch
cannot reverse changes in host layout or in the size of Rust structures.
Use the old binary to measure the net effect.

The experimental set is 31, 32, 36, 38, 39, 42, 44, 47, 53, 54, 56,
58–64, 66–68 and 75–79.
Use +pN to opt in and pN to exclude. Phase 36 now requires opt-in.
The phase mask uses 64 bits. CLI diagnostics require the jit feature.
inspect_regions.py uses GNU objdump on Linux x86-64 and expects a script
defining main. It collects normal counters separately because IR dump
mode bypasses compact emission. The region prefix denotes IR dump mode. Installed and frozen
prefixes identify actual executable images at those stages. Absolute child addresses can vary.

| Round | Phase | Implementation and boundary |
|---|---|---|
| 5 | 37 | Add instruction, branch, call, missed-entry and region metadata to the opt-in profiler. Dump machine bytes with IR. A miss can include cold dispatch. |
| 5 | 38 | Isolate the unary native target check from guest resolution. Revalidate on every entry. |
| 5 | 39 | Merge outgoing jumps into a cold header reconstruction block. Retain every output required for replay. |
| 5 | 40 | Bound signed bitwise induction once per slice. Keep the checked scalar fallback. |
| 5 | 41 | Prefer direct compact mappings over sharing. Exclude 41 to test the weak page cache from 35. |
| 5 | 42 | Limit local expression reuse to nearby multiplies and divisions under 36. |
| 6 | 43 | Frozen loop sites use one lookup and skip admission. A missing site stays interpreted. |
| 6 | 44 | Hoist pure arithmetic over stable numeric live-ins and entry snapshots in straight loops. |
| 6 | 45 | Fold rectangular empty counter loops with distinct immutable cell bounds. Charge whole rows and restore both counters. |
| 6 | 46 | Support up to six checked arguments and increase the inlining budget for simple two- or three-argument leaves. |
| 6 | 47 | Choose two scalar pairs or four vector pairs per group in 64-element windows. Preserve addition order. |
| 7 | 48 | For dense arrays indexed by a nonnegative unit counter modulo 1–32, validate every element and two numeric field reads at entry. Only a pure leaf returning their sum qualifies. Use bounded private tables and restore the last receiver and remainder. |
| 7 | 49 | Fuse a writable numeric field update with a counted loop and commit once per successful slice. Failed writes resume at the original header. |
| 7 | 50 | Expand arithmetic for single-use closures over two fresh captures. No escaping reference is allowed. |
| 7 | 51 | Add private conversion windows for signed and unsigned 8- and 16-bit views including clamped bytes. No raw write access. |
| 7 | 52 | Guard string length at loop entry. General string operations and JSON stay in the runtime. |
| 8 | 53 | Require prior integer successes and space for a second version. Back off after misses. |
| 8 | 54 | Distinguish tiny leaves, captured writes and cyclic functions in the promotion policy. |
| 8 | 55 | On Unix pack a linked parent and child of at most 2 KiB each into one RX allocation. Fall back to separate mappings. Never republish a linked parent independently. |
| 8 | 56 | Try the native ISA speed pipeline at initial compilation for control flow and periodic gathers. |

Timing and diagnostic runs are independent. Profile fields describe the
decoded plan, not a count of retired hardware instructions. Native fuel
includes charges for fused operations, including guarded data prepared
by the host. Check results, fuel, guards and actual elapsed time together.

### Phases 57–80

Run phases.py with --round 9, 10, 11 or 12 using the same driver and
--before from 10df924. Pass a fresh output root shared by the four rounds.
Compare default to pN in each phase directory. Both arms profile for 57,
enable 31 and 53 for 75, and enable 32 while excluding 23 for 76. These
settings do not apply to the historical executable. A Boa control may
have zero eligible sites. Keep probe results separate.

| Round | Phase | Scope |
|---|---|---|
| 9 | 57 | Profile preparation, kernel and return times on successful entries. Preparation can include compilation. Use --jit-dump-regions separately for installed and frozen bytes. |
| 9 | 58 | Cache closure chain descriptors. Revalidate live targets and captures. |
| 9 | 59 | Reuse the guarded bound in chain SSA. |
| 9 | 60 | Try local quotient reuse with phase 36 disabled. |
| 9 | 61 | Narrow the register window for chain inputs and results. |
| 9 | 62 | Cache target ISA settings and choose Cranelift pipelines by region shape. |
| 10 | 63 | Avoid poll division for a fully funded slice. |
| 10 | 64 | Share periodic gather address calculations. |
| 10 | 65 | Guard a dynamic captured bound in integer bit loops. |
| 10 | 66 | Hoist invariant negation and combine repeated captured reads. |
| 10 | 67 | Try wider groups of paired floating point loads. |
| 10 | 68 | Mark outgoing jump blocks cold. |
| 11 | 69 | Snapshot a checked numeric property of a captured receiver, including prototype lookups. |
| 11 | 70 | Coalesce two distinct writable own numeric fields and commit after a slice. |
| 11 | 71 | Inline eligible calls with literal arguments. |
| 11 | 72 | Eliminate a single-use closure with one fresh capture and one parameter. |
| 11 | 73 | Read seven typed view kinds directly in checked multiples of 64 through 1024 elements. Writes retain runtime checks. |
| 11 | 74 | Specialize length of a captured string. Concat, replace and JSON remain runtime calls. |
| 12 | 75 | Back off repeated integer version attempts exponentially. |
| 12 | 76 | Weight promotion thresholds for small leaves. |
| 12 | 77 | Repack small independent kernels into shared RX pages at freeze. Keep conservative code budget accounting. |
| 12 | 78 | Link a single successor through host dispatch, optionally crossing an empty instruction. Preserve VM slot state. |
| 12 | 79 | Resume at the exact exit of a recognized four-instruction break guard. |
| 12 | 80 | Specialize a highly biased forward branch in a short acyclic region. Retain the cold path. |

Phase 77 requires a freeze call. Mapped bytes saved and total process RSS
measure different things. Phase 80 uses at least 128 samples and a 90%
bias threshold. It does not generate arbitrary multi-region traces.

### Default selection for 57–80

Use the release bench driver from 10df924 as OLD_DRIVER. Build NEW_DRIVER
with the jit feature. Repeat with three fresh output directories.

```sh
python3 -B tools/jit/bench/ablate.py NEW_DRIVER OUT --before OLD_DRIVER --policies --only basic/call-loop basic/nested-loop closures/create closures/invoke properties/access prototypes/chain strings/concat strings/replace json/stringify_deep probes/dynamic-bits probes/rare probes/views probes/adjacent
```

A runs the old binary. B reproduces the initial candidate with 57–59,
61–64, 66, 69–74 and 77. C adds only 69–74 to the earlier phases.
D adds 65 and 80 to C. The selected default is D. Phase 57 diagnostics
remain available when explicitly profiling. All four timing arms run
without profiling.

Linux x86-64, CPU 2, five warmups, frozen compilation, 15 interleaved
executions per process. Each number below is the median of three
within-run percent changes relative to A. Negative means faster.
RSS reflects samples after execution. Native coverage uses fuel.

| Case | B wall % | C wall % | D wall % | D CPU % |
|---|---:|---:|---:|---:|
| basic/call-loop | -3.5 | -2.9 | -2.6 | -2.4 |
| basic/nested-loop | -5.2 | -4.9 | -11.0 | -10.3 |
| closures/create | -1.4 | +1.5 | +6.2 | +6.2 |
| closures/invoke | +13.4 | +0.2 | -2.1 | -2.1 |
| properties/access | -18.9 | -20.4 | -20.2 | -20.2 |
| prototypes/chain | -99.6 | -99.7 | -99.6 | -99.6 |
| strings/concat | -3.5 | -2.9 | -1.1 | -0.7 |
| strings/replace | +10.9 | +13.2 | +6.2 | +4.5 |
| json/stringify_deep | -12.6 | -9.3 | -8.6 | -0.6 |
| probes/dynamic-bits | -10.5 | -8.7 | -93.1 | -93.0 |
| probes/rare | +18.4 | -8.3 | -41.8 | -41.8 |
| probes/views | -36.1 | -36.9 | -36.2 | -36.2 |
| probes/adjacent | -4.9 | -4.8 | -7.3 | -7.9 |

D preserves prototype coverage (0 to 99.996% native fuel, sampled RSS
4.68 to 6.18 MiB) and accelerates the two targeted probes. Closure
creation and replacement regressed in this sample. String and JSON cases
had zero native fuel. Short runs on a shared host cannot establish small
differences or attribute those changes to generated code.
