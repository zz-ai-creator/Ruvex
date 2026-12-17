# Optional native execution candidate

## Decision

Retain Cranelift as a candidate for hot register code. Defer adoption until the interpreter has representative workloads and measured costs. Keep the portable Rust interpreter permanent, keep the core libraries `no_std` with `alloc` where necessary, and keep RVBC portable. The current tree contains no native compiler, native caching or Cranelift dependency. The interpreter remains the reference for semantics and budget behavior.

A native tier could remove repeated instruction dispatch and keep proven scalar values in machine registers. It cannot remove observable conversion, property lookup, host suspension or garbage collection. Short scripts may finish before compilation pays for itself. Additional compiler crates, compile latency, executable memory, code size and maintenance of a second execution path all need measurement.

## Component boundaries

1. The same verifier produces the same immutable Program from RVBC or source compilation. Guest input supplies no addresses, host function pointers, machine instructions, compiler flags or cache paths.
2. Collect per-function and loop work counts in a host-selected profile. Examine sites without specialized loop lowering separately. Identify whether dispatch, value handling, allocation, host transfers or parsing dominates before choosing a region.
3. A separate optional host workspace can consume verified instructions, live maps and a small versioned service interface. Keep all Cranelift dependencies, target detection, platform memory management and persistence out of the normal Cargo graph. No runtime dependency on other JavaScript engines. No native tier in the bare core. If an executable code bridge requires unsafe Rust, submit a separate boundary design and review before implementation. The current core prohibition remains in force.
4. Start with side-effect-free numeric regions. A guard miss returns live registers and the first unpaid logical instruction to the Rust interpreter. Deoptimization must preserve negative zero, NaN behavior, exact BigInt semantics, live roots, exceptions, partial transfers and one charge per logical instruction. Do not duplicate calls, conversions or mutations. Require bounded polling at backedges and all relevant safepoints. Do not retain movable guest pointers in compiled code.
5. Test in-memory compilation before persistence. The [Cranelift JIT module](https://docs.rs/cranelift-jit/latest/cranelift_jit/) emits code into memory. The [object module](https://docs.rs/cranelift-object/latest/cranelift_object/) emits relocatable objects. They require different host work. Neither constitutes a portable RVBC image or a complete trusted cache implementation.

## Platform decisions

The [Cranelift platform overview](https://docs.wasmtime.dev/stability-platform-support.html) lists x86-64 and AArch64 among its targets. A supported instruction set alone does not establish that the host allows dynamically executable memory. Investigate Windows x86-64 and Linux x86-64 separately, then macOS x86-64 and ARM64 with [Apple's JIT guidance](https://developer.apple.com/documentation/apple-silicon/porting-just-in-time-compilers-to-apple-silicon). Validate native execution on real hosts. For restricted hosts, unsupported processors and WebAssembly guests, retain the interpreter without requiring executable memory, native toolchains or file access. No benefits have been measured on any platform yet.

## Local cache candidate

A cache is a host optimization, never a distributed scene or program payload. Do not accept native code from guest input. Consider persistence only after verifying the trust model, invalidation rules and actual startup benefit.

- Bind an entry to the verified RVBC digest, function identity, required features, engine build, code generator build and settings, target triple, ABI, pointer width, endianness, CPU features, host service versions, value layout, GC maps, execution limits and instrumentation semantics. A changed dependency invalidates the entry.
- Retain only relocatable sections, declared imports, bounded metadata and precise maps. Never persist active addresses or live state. Do not rely on a public checksum as proof that machine code was produced locally. Without trustworthy provenance, disable persistent execution and use the interpreter or compile from verified RVBC.
- Validate sizes, provenance, allowed imports and relocation ranges before use. Separate writable construction from executable use. Use host-controlled private storage, atomic publication, quota accounting, bounded eviction and safe retirement after all executions leave the entry. A failed, unavailable or stale cache must leave the source program executable through the interpreter.

## Evidence required to promote

Use ordinary Release and identical RVBC digests and host inputs. Report interpreter-only, native cold compilation, warm native execution and warm cache load separately. Collect wall time to first result, compilation time and memory, executable bytes, hit rates, failed guards, collection pauses, frame P50/P95/P99, timeouts, throughput per case, package size and clean and incremental build costs. For positive savings the approximate break-even call count is the one-time compilation cost divided by the interpreter time saved per call. Include validation, loading, misses and deoptimization in the measured costs. There is no break-even point if native execution does not save time per call.

Before promotion, compare every interruption boundary, exception outcome, final state and host trace with the interpreter. Run the published, mixed and held-out suites separately with at least 16 rotated paired trials and independent replication. Repeat the real workload gate. Reject a candidate that relies on benchmark recognition, compromises guest isolation, breaks portability or cannot show sustained end-to-end benefit. A successful JIT experiment alone does not authorize a persistent cache.
