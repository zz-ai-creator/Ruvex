# Bounded storage reuse for the register VM

The heap and task expose opt-in storage reuse. Default allocation and collection schedules are unchanged. The optional VM retention cap and typed descriptor pages are implemented. Fixed object slabs and moving collection are outside this implementation. See [memory semantics](memory.md).

## Current API

Call `Task::set_reuse(ReusePolicy { budget: 65536, text: true, dense: true, object_slots: 64, profile: true })` with types from `ruvex_engine`. The heap accepts at most one thirty-second of its limit. Object slots retain their separate count limit. A policy replaces prior spare storage only after successful configuration. Use the policy to set object slots while active. The legacy setter rejects concurrent configuration. The diagnostic object switch still takes precedence. A zero budget with zero object slots or `trim_reuse()` drops the policy and returns to legacy behavior, including the independent call snapshot spare.

`reuse_stats()` reports metadata, idle payload capacity and their combined peak in bytes. Profiling adds requests, hits, reused bytes, accepted and rejected returns and request-size histograms for participating paths. Object and array requests use header sizes because eventual property counts are unknown. These are cache events, not system allocation counts. Compile-time storage, VM windows, active buffers, allocator rounding and transient overlap during reconfiguration are outside the retention budget.

Text concatenation uses exact-capacity flat buffers only when the result will not start a shared prefix. Typed pages hold 16 vector descriptors each. Each type uses 64 hashed chains and an index-based free list. Only an exact capacity match at the head is eligible. Collisions may miss. Descriptor pages grow fallibly on demand at checkout, never during sweep. Their capacity counts against the same budget as idle payloads. Cleared ordinary indexed arrays have a separate stack. A displaced call snapshot may return to the tagged store after its last reader retires. No new heuristic frees potentially reachable guest objects.

Use `set_vm_reuse(bytes)` to configure a separate allowance for retired register windows (half), idle argument capacity and temporary root storage (one quarter each). This replaces the default two-spare policy when enabled. Live arguments and registers remain governed by the original frame rules. A completed root scan clears temporary handles. Excess idle capacity is discarded at collection or restart boundaries. The VM allowance is separate from the heap statistics. To allocate a combined 64 KiB allowance, use 48 KiB for heap reuse and 16 KiB for VM reuse.

`release_idle()` drops spare payloads and descriptor pages and keeps the policy, directories and counters. `trim_reuse()` disables both policies. Neither operation resets live generations. Page return does not imply immediate OS decommit.

`adaptive_growth(true)` opts into a growth threshold bounded above by the configured collection interval in bytes. At each successful collection a restart counter adjusts the target growth allowance. At least 64 successful restarts since the preceding collection double the target. Fewer than 32 halve it. Intermediate counts leave it unchanged. The target starts at the larger of 64 KiB and the reuse budget and cannot decay below that floor. The next growth allowance takes the maximum of this target, twice live bytes and four times positive survivor growth, subject to the configured upper bound. The controller only observes task boundaries and the live graph. A rejected restart does not advance it. Explicit growth settings disable adaptation. More frequent collection can affect weak references, collection statistics and resource exhaustion. Use the fixed schedule for lockstep comparisons.

## Ownership and scope

Keep one reuse budget per Heap. A Task owns its heap across resumes and successful restarts. Different tasks never exchange storage. Use safe Rust with core and alloc. No global allocator replacement, thread-local ownership, raw casts, OS pages or new dependencies. A logical page means a batch of typed slots allocated through alloc. Returning it to the allocator does not guarantee an RSS reduction.

| Lifetime | Owner | Reuse boundary |
| --- | --- | --- |
| Literals and verified instructions | Program | Never returned by a task |
| Registers, call routes and saved state | VM | Existing frame retirement after removal from all resumable paths |
| Object identity and roots | Heap entry table | Existing owner, index and generation check |
| Object backing records | Heap | Existing cleared record path after proven death |
| Immutable text and dense buffers | Heap | Final ownership release, subject to the exclusions below |
| Synchronous private scratch | Operation | End of exclusive borrow, before any suspension or reentry |
| Shared, pinned or host-owned resources | Original owner | Excluded |

Keep the entry table contiguous. In [arena.rs](../crates/heap/src/arena.rs), reclaim already retires exhausted generations and links reusable slots. Never reset generation history when trimming. Preserve existing 64-bit size tests. A returned payload may be transferred to a caller. Recycle only where the last owner would otherwise drop it. Never intercept every reclaim.

## A budget with typed stores

1. Start with a ledger over the existing [object](../crates/heap/src/object.rs) and [call snapshot](../crates/heap/src/dense.rs) stores. Keep their original slot limits, reset logic, weak token checks and diagnostic switches. Never keep a second copy of a buffer. Separate the unchanged control build from a completely empty reuse policy.
2. Prototype a bounded store of cleared Vec<u16> for owned flat text. Keep [text.rs](../crates/heap/src/text.rs) read-only preflight APIs intact. Use an internal mutable acquisition path after preflight. Index bins by checked capacity in bytes. A hit moves a vector header, without copying payload bytes. Accept only an exact capacity match to the baseline allocation contract. If that contract cannot be established, use the original path. Exclude atoms, inline values, shared prefixes, expandable TextBuffer, views, converted buffers and any path that can become capacity-charged until equivalence is demonstrated.
3. Evaluate Vec<PropertyValue> and Vec<f64> independently. Preserve initialized length, density, holes, barriers and snapshot ownership. Never reinterpret one element type as another. Clear live values before retention. Account for nested allocations or exclude them.
4. Only if profiles show record allocation remains expensive, compare a typed slab of fixed records against the existing object store. Keep indices in private storage. Use a directory of non-full pages, a next-unused cursor and recycled indices. Allocate pages lazily. On empty, unlink before releasing backing data and reuse only the private directory slot. No record relocation with outstanding borrows. Compare 4 and 16 KiB target payloads, including page headers and stranded space. Variable-length contiguous buffers stay independently owned. Do not split a Vec into independently freed subranges.
5. Scratch is a separate trial. Reuse an operation-owned cleared vector or rewind a scoped cursor only for data that cannot escape. No live GC edges in untraced scratch. Preserve root enumeration and suspension state in [calls.rs](../crates/vm/src/calls.rs). No reset at a fuel boundary, host wait, interrupt, yield, callback or Task::restart. Captured cells and queued jobs may survive the call.

## Accounting and failure

Keep two independent ledgers. Existing logical charges, checks, collection thresholds, fuel and failure order stay authoritative. The second ledger bounds retained spare storage, including reserved bin metadata, unused slots, nested capacity and idle pages. Record active capacity and in-use page slack separately. Measure allocator overhead externally. A retention limit cannot enforce a whole-process memory ceiling.

Try spare budgets of zero, 16, 64 and 256 KiB, capped at one thirty-second of the heap limit for new stores. Start with 512 B, 4 KiB and 32 KiB maximum eligible buffers in separate builds. These are test parameters. No fixed multi-megabyte reservation. Use checked arithmetic. Reserve metadata fallibly outside collection. A missing bin, full bin, over-budget return or disabled store drops the candidate. Never grow a bin during sweep. Pop at most one candidate per request. No search through unrelated sizes. Only bin selection and stack push/pop target constant time. Clearing, tracing, copying, page release and system allocation have separate costs.

On checkout debit spare bytes and transfer ownership once. On publication failure unwind ownership and logical charge exactly once. A cache miss uses the original fallible allocation. Preserve existing retry limits. Drop spare buffers before a permitted physical allocation retry at a safe point. Never recover a logical limit failure by changing the charge. Explicit trim releases idle buffers and optional metadata without collecting live entries. Under pressure drop new returns until the next safe point. Drop the entire store with its heap.

## VM coordination

The caller partitions a task retention cap into heap and VM allowances at configuration time. Their sum cannot exceed the cap. Bound [register spares](../crates/vm/src/window.rs) and idle tail argument capacity in the VM partition. No borrowing across partitions in the first experiment. Do not introduce shared mutable state between crates. Leave the original policy available for comparison. Reject invalid configuration before task creation. A zero allowance skips optional storage only, never required live state.

Preserve the allocation-free [collector](../crates/heap/src/collect.rs). A rejected mark must leave both stores unchanged. After mark commit use only pre-reserved, infallible returns at final drop sites. No additional collection from a pool miss. Trace parents, pending arguments, redirects, suspended generators, interrupted operations, jobs, symbols, unit views and dynamic integer keys as before. Terminal collection can retain a result or exception. A restart retains realm state and creates fresh entry cells when required. Do not use either event as an arena lifetime boundary.

## Rollout and decision gates

- Measure first. Count requests and capacity histograms by owner, hit, miss, evicted bytes, bypass reason, growth peak and spare metadata. Separate compile, task creation, execution, collection, restart, trim and destruction. Instrumented counts and uninstrumented timings are separate runs.
- Compare existing general execution, zero optional retention, text only, dense only and combined. Cross with existing object reuse disabled and enabled where permitted. Keep all unrelated switches fixed. Audit the pending shared-prefix path before changing it. Evaluate register bins only after measuring misses in deep calls. Evaluate slabs last.
- Require identical observable values, exceptions, logical limits, fuel, root validity and collection work outcomes. Test one-instruction slices, collection at every legal suspension, closure escape across restart, deep and tail calls, host reentry, pending jobs, weak edges, stale generations, shared prefixes, invalid marks, terminal results and injected failures. Compare logical fault injection at identical requests and physical faults at actual allocations separately.
- Use paired alternating isolated processes for 16 rounds. Compare basic operations, held-out workloads, short and wide strings, array churn, deep calls and mixed scripts. Report per-case medians, tail latency from individual samples, CPU cycles, system allocations, idle and peak private memory and working set. Include repeated bursts followed by idle and 1, 8 and 32 independent tasks. Keep the external QuickJS-NG baseline on its normal allocator.
- Require zero correctness deviations, zero over-budget retained bytes and no spare ownership after destruction. Confirm trim releases all optional capacity. Require repeatable improvement on held-out workloads before enabling a store. Investigate any repeated tail or memory regression separately. Keep the original policy if a candidate fails. A process-wide allocator experiment cannot predict the benefit of heap-only reuse.
