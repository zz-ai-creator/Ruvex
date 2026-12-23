# Experimental Cranelift numeric loops

See [general JIT rules](../../docs/jit-general.md) before editing this compiler.

This standalone embedding host targets Linux x86-64. It keeps the main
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
  The body is straight-line copies, constants, unary numeric operations,
  addition, subtraction, multiplication, division, read-only lexical loads
  and guarded numeric indexed reads.
  No guest calls, writes to cells, allocation, internal branches, or guest
  memory access from native code. An inner loop may qualify independently.
  Dynamic input types and captured cells are checked again on each entry.
  Numeric live-ins must be numbers. Indexed reads take the receiver and
  index from loop-entry slots before either is overwritten. The VM resolves
  each read from an in-bounds numeric TypedArray or dense own array element.
  It passes only copied numbers to compiled code. Computed addresses with
  in-region definitions and unsupported values stay in ordinary dispatch. The comparison destination
  cannot be a numeric loop-carried input.
* Heat counts observed backedges and whole iterations consumed by the existing
  numeric batch runner. The default threshold is 1,000. A final fallthrough
  in a warmup batch can also count toward heat. Rejected sites are memoized.
  Unsupported sites keep the existing interpreter optimizations.
* A native call executes up to min(floor(fuel / width), 2^24) iterations.
  Regions with indexed reads run one iteration per entry to refresh all
  snapshots. The loop tests the branch and the remaining count on every iteration.
  Return bits encode the count and the final branch outcome. The VM commits
  outputs, the Boolean, PC and fuel together. The interpreter handles any
  partial iteration. Type failure exits before entry with no guest effects.
  No mid-iteration speculation or GC roots are needed. Interrupt polling
  still follows the host's fuel slices. Compilation consumes host time.
* Default retained code budget 4 MiB, maximum 256 compiled sites, 1,024
  observed sites, 64 KiB per region. Stop admitting code on saturation.
  Mapping size is page-rounded and checked on admission. Temporary compiler
  allocations, candidate mappings and metadata are outside this bound.
  Dropping or replacing the task's JIT releases all mappings. No persistent
  executable cache, background compilation or eviction of active code.

## Native boundary

The only generated ABI is SysV x86-64 with two nonaliasing pointers to
naturally aligned local f64 arrays and a positive bounded u64 iteration limit.
All register offsets derive from u8 indices, and cell offsets from a bounded
region. No indirect calls, guest-derived memory addresses, external relocations
or traps are admitted. The CLIF verifier is enabled. Cranelift generates a
self-contained leaf, so the host uses codegen and frontend directly, without
a symbol resolver. The private mapping is written RW, sealed RX, borrowed
synchronously and unmapped by its sole owner. Native compilation rejection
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
  file records compiled regions, native entries, iterations, compile ns,
  rejected sites, native fuel, guard misses and indexed reads per task
  with compilation or rejection, potentially including retried tasks.
* On an idle host with CPUs 1 and 2 available run
  `bash tools/jit/bench/full.sh`, then run
  `python3 -B ../../tools/jit/bench/probe.py` from target/j.
  The same JIT-capable binary measures both runtime modes. Each process
  preloads the program, runs five warmups, then measures 15 calls. Ruvex freezes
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

## Interleaved short comparison

Use a fresh output directory. Pass scripts defining main. An optional
--before driver must implement the same BENCH_STEP protocol and fuel counters.

```sh
python3 -B tools/jit/bench/compare.py target/j/build/release/examples/bench target/j/paired target/boa/benches/scripts/basic/call-loop.js
```

Each process warms independently. The parent alternates the order, checks
frozen compilation, equal markers and equal total fuel, then writes samples
and counter snapshots. Native fuel counts complete charged iterations,
including reads prepared by the VM. It does not measure time in machine code.
Use the indexed_reads counter to distinguish actual guarded reads from
compilation alone.
