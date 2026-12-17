# Native modules for Ruvex

## Scope

An embedding host can grant [task-scoped memory operations](#task-scoped-memory-operations). The host constructs the runtime and supplies services, permissions, scheduling and shutdown. Ruvex owns the realm, guest values, execution budgets and job ordering. General registration of user-defined native modules remains a design proposal.

## Ownership and build boundaries

The Ruvex embedding API will provide realm-scoped registration, checked value access, resource handles, callbacks and explicit entry points for pending jobs. A host supplies its own module implementations and drives the runtime. The interpreter and verifier remain pure Rust with `no_std` and optional `alloc`. Keep platform libraries outside the engine dependency graph. Host examples and service tests must build separately from the parser, compiler and VM. The C ABI is a separate embedding surface with its own validation and lifetime rules.

## Behavior to prototype

1. **Registration.** Declare a module name, required capabilities and explicit exports for functions, constants, nested namespaces, resource factories and receiver-checked methods. Validate duplicate names, signatures, argument bounds, supported conversions and permissions before publishing anything. Bind once per realm. Avoid ambient globals. Preserve argument count separately from an explicit undefined.
2. **Values.** Use distinguishable undefined, null, boolean, binary64, UTF-16 units, bounded bytes, lists, records and opaque resource tokens. Preserve negative zero, NaN semantics and lone surrogates. BigInt requires a signed lossless encoding or explicit rejection. Make conversions strict by default. Do not silently stringify objects, run arbitrary getters, serialize through JSON or expose VM pointers. Reject unsupported cycles, accessors and excessive depth, lengths or aggregate allocation. Borrow slices for synchronous calls only. Copy or obtain a checked owned lease before suspension.
3. **Errors.** Return typed failures with a stable domain code, bounded message and optional structured details. Map argument and range faults consistently. Preserve an existing guest exception inside its originating realm. Keep host cancellation, limits and shutdown distinct from a successful result. Never unwind across FFI. A panic boundary belongs to the host when supported.
4. **Resources.** A host registry owns the actual resource. Validate realm, module, type, slot and generation for every operation. Invalidate before invoking release, retire exhausted generations and reject stale or foreign tokens. Explicit close, cancellation, collection and realm destruction converge on one idempotent release path. Finalizers enqueue cleanup without guest re-entry. Thread-affine destruction takes place on the owner. Active leases delay physical destruction but cannot reopen a closed token.
5. **Async.** A synchronous call completes immediately. A pending operation registers a cancellable task token. A Rust Future can be polled by a host executor under host control. Only owned data and explicitly sendable work cross threads. Local futures stay on the owning executor. Ruvex roots its Promise resolvers until exactly one settlement or teardown. Worker wakeups enqueue data, never invoke JS. On the owner, validate the generation again, meter conversion and schedule a realm job. Drop late completions. A suspended JS Job keeps its existing budget and ordering.
6. **Events.** Return an explicit subscription token. Ruvex roots the callback, and the producer sees a bounded sink. Specify per-source order, maximum queue bytes and an overflow policy such as backpressure or opt-in coalescing. Unsubscribe, resource close and teardown must detach the producer and discard queued stale deliveries. Invoke callbacks on the owner only between eligible Jobs.

## Admission evidence

Exercise a checked synchronous numeric export and an asynchronous operation on a bounded in-memory resource in an isolated Ruvex test host. Verify immediate and deferred completion, duplicate wakeups, callback exceptions, rejection, realm shutdown, stale handles, invalid receivers, foreign realms, cancellation races and queue overflow. Confirm all roots, pending tasks and resources are released after shutdown. Measure conversion costs, dispatch throughput, queue latency, peak bytes and the effect on incremental builds. Neither exercise requires filesystem permission.

Registration requires resumable host calls and rooted handles. Asynchronous exports also require job ownership and cancellation. A module can only use capabilities explicitly granted by the host. Portable [RVBC](bytecode-files.md) must never carry a host pointer, an open handle or an implicit grant of authority.

## Task-scoped memory operations

The optional `host-memory` feature of `ruvex-engine` adds two synchronous operations with no system dependencies. An embedder uses [linked Scripts](scripts.md) and passes an immutable `MemoryNamespace` to `Task::with_memory`. Each task has its own permission set, names, identities and storage limits. Building the feature alone grants nothing. The regular CLI and `Task::start` have no memory namespace.

```rust
use ruvex_engine::{compile_scripts, MemoryNamespace, MemoryOperation, Progress, Task, Value};

let program = compile_scripts(&[
    "let bytes = new Uint8Array(8);",
    "mem.release(bytes.buffer); mem.collect(); bytes.length",
]).unwrap();
let memory = MemoryNamespace {
    name: "mem",
    exports: &[
        ("release", MemoryOperation::DetachArrayBuffer),
        ("collect", MemoryOperation::Collect),
    ],
};
let mut task = Task::with_memory(&program, 1 << 18, 1 << 20, &memory).unwrap();
assert_eq!(task.resume(&mut 1000), Progress::Done(Value::Number(0.0)));
```

Registration accepts an ASCII identifier-shaped namespace and at most 64 distinct nonempty export names. Each name is limited to 128 UTF-8 bytes. Choose a free identifier because the compiler can resolve reserved words and intrinsics before shared name lookup. The first unbound Script access builds a null-prototype object under the heap limit. No partially initialized namespace is published. A guest declaration can shadow the name. Overwriting the binding does not revoke an already obtained callable.

- `DetachArrayBuffer` accepts an unshared ArrayBuffer. The current buffers have an undefined detach key. An invalid receiver argument or mismatched key throws a guest TypeError. Repeated detachment is harmless. The first call releases the byte charge, keeps the object and its ordinary properties and invalidates all views.
- `Collect` traces the active instruction inputs and suspended callers, callback state and pending conversions. It completes synchronously in one paid call. Neither operation bounds elapsed time inside the instruction. Grant collection only where the host accepts repeated full traces.
- An omitted export is an absent property. `Unavailable` explicitly reserves an accessor that reports `Feature::HostBinding` on read. A guest catch cannot turn that unsupported operation into a successful run.

Run `cargo host-memory` for the feature tests. The [test host](../tools/README.md#memory-hook-conformance) also checks a single decoded program with no grant, detachment alone and both grants. The file carries no operation IDs or permissions. This API supplies no I/O, arbitrary native callbacks, scheduling or general module registry.
