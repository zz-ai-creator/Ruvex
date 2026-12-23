# Native modules for Ruvex

## Scope

An embedding host can grant [task-scoped memory operations](#task-scoped-memory-operations). The host constructs the runtime and supplies services, permissions, scheduling and shutdown. Ruvex owns the realm, guest values, execution budgets and job ordering. General registration of user-defined native modules remains a design proposal.

## Linked source modules

Pass an explicit table of `ModuleSource { specifier, source }` entries and an
entry specifier to `ruvex_engine::compile_modules`. Specifiers match exactly.
The host supplies all sources and resolves paths before compilation. The engine
performs no file or network access. `compile_module_scripts` also accepts a
sequence of ordinary scripts to execute before the graph.

`CompileLimits` and `ModuleLimits` name the same configuration. The standard
profile allows 16 MiB per source unit, 4 MiB per retained function or class
and 64 MiB in aggregate. `CompileLimits::embedded()` selects 64 KiB, 64 KiB
and 1 MiB respectively. `CompileLimits::custom(source, function, total)`
takes byte counts capped at the standard maxima. Each nested limit is
clamped to its parent. Use `script`, `script_utf16` or `scripts` for script
input. Runtime dynamic compilation and execution budgets remain separate.
Call `compile` for a static graph, `bundle` for a module entry with dynamic
imports, or `script_bundle` for script entries with dynamic imports. The same
limits apply when dependencies are parsed again. JSON input and its generated
module must each fit the source budget. The 256-unit and aggregate
source limits still apply, including setup scripts.

The linker walks reachable dependencies, binds named imports to live cells,
resolves named and star re-exports, and instantiates functions before evaluating
module bodies. Quoted export names may be empty or contain punctuation.
For example, `export { count as "item-count" }` can be consumed with
`import { "item-count" as n } from "counter"`. Escapes are decoded before
comparison. Unpaired surrogates in export names are rejected. A quoted
name cannot stand in for a local binding identifier.

A decoded [RVBC](bytecode-files.md) program can run without the
original source table. Each task creates its own null-prototype `import.meta`
object per module. No path or URL is attached.

Evaluation currently runs dependencies serially. Top-level await processes
queued promise jobs in order. A pending await with no runnable jobs reports
`Feature::PendingModule`. Independent async branches and cyclic async graphs
still need a full module scheduler. The parser preserves import attributes per request and checks for duplicate
keys after decoding escapes. The source linker accepts empty attribute lists
and rejects nonempty ones with `ModuleError::UnsupportedAttributes` before
evaluating any dependencies. Some declaration forms remain unsupported. Only sources reachable through static requests are linked.

## Dynamic lookup of linked modules

When a linked program contains `import()`, the compiler records each reachable
module's exact specifier in RVBC. Use logical names suitable for distribution.
A task registers the namespaces before module evaluation. Each call returns
a fresh promise. Imports of an evaluating unit wait for its completion, and
imports of a completed unit reuse its namespace and live bindings. The lookup
does not run module bodies twice. Awaiting the current module from its own
top level can leave the graph pending.

Linked names take precedence over host data. Requests outside the linked
graph use the optional task-local data table. No filesystem loader is implied.
Independent scheduling of async dependency branches is still outstanding.

## Bundled dynamic sources

Use `compile_module_bundle(prelude, sources, entry)` to include additional
source modules outside the static dependency graph. This is an opt-in
distribution format. The supplied source table is the complete set of
candidate names. No source is fetched at runtime.

When the static graph contains an import expression, bundle compilation
checks additional sources up front. A supported unit is compiled into a
private async initializer. Its body runs only on first request, through the
task's job queue. Concurrent requests share the result, including a thrown
value or a rejected await. Later requests get fresh promises and reuse the
same namespace. A definite syntax failure in an independent source is
reported at import time. An unsupported unit does not grant access to a
same-named host resource.

Use `compile_script_bundle(scripts, sources)` for script entries. Scripts retain script semantics and share a task-local table of deferred modules. A named self-re-export aliases its local binding without waiting on its own evaluation.

Deferred modules can import other bundled sources by exact specifier.
Side-effect, default, named and namespace imports start their requests in
declaration order before waiting. A private join preserves request order
for the results and forwards the first rejection even if an earlier request
is still pending. The importing body runs only after successful completion. Named imports share read-only aliases of the
exporter's cells, including across closures and explicit re-exports.
A rejected dependency prevents its importer's body from executing.

The static resolver determines which star exports name a single binding.
Two paths to the same cell preserve the name. Conflicting bindings are
omitted, local exports take precedence, and default is never implicit.

The deferred path uses the import promise protocol. A closed cycle where
each member has one side-effect dependency and no exports runs in depth-first
postorder from the first requested member. Concurrent imports share the
cycle outcome and retain distinct module namespaces. A failure rejects
every member with the same reason, including previously evaluated members.
Cycles with binding exchanges or multiple dependencies and callable `then`
exports still need dedicated evaluation semantics. The
eager root graph continues to evaluate serially. Nonempty attributes remain
unsupported.
Budget, storage and verification
failures can still prevent bundle construction. Preflight adds compilation
work and compiled units occupy space in the image even when unused.

## Static namespace objects

`import * as ns from "lib"` and `export * as ns from "lib"` refer to the same
object for a linked module in a task. Namespace creation precedes evaluation.
Each exported name points to a binding cell. An uninitialized binding raises
a reference error on read, while membership checks and own-key enumeration
can observe the name. A star re-export omits ambiguous bindings and does not
forward the default export. Explicit exports take precedence.

Namespace objects have a null prototype and a non-writable
`Symbol.toStringTag` of `"Module"`. String keys follow UTF-16 order, including
numeric names. Export descriptors report writable data properties because
the exporter can change their values. Assignment through a namespace is
rejected. These semantics apply to linked source modules. The task-local
data import API below supplies fixed values.

## Task-local data modules

`Task::configure_imports` accepts an exact, case-sensitive list of host
data modules before execution. The default empty list rejects unknown
specifiers with a TypeError through the returned promise. A host with no
resolver can select `None` to report `Feature::HostBinding` when resolution
would be needed. No mode searches the filesystem or network.

```rust
use ruvex_engine::{compile_scripts, DataModule, ExportValue, Task};

let program = compile_scripts(&["import('settings').then(m => m.scale)"]).unwrap();
let modules = [DataModule {
    specifier: "settings",
    exports: &[("scale", ExportValue::Number(1.5))],
}];
let mut task = Task::start(&program, 1 << 18).unwrap();
task.configure_imports(Some(&modules)).unwrap();
let progress = task.resume(&mut 4096);
```

The borrowed map supports null, boolean, number, UTF-8 string and synchronous or asynchronous function exports.
A task accepts up to 256 modules and 64 exports per module. Names are
limited to 256 bytes and text values to 4,096 bytes. Duplicate specifiers
or duplicate names within a module fail registration. The VM copies exports
into managed storage one at a time on first use. The null-prototype object
has fixed enumerable properties and a Module tag. It is not extensible.
Each import creates a new promise and reuses the namespace within the task.
An RVBC image carries no host data map or host exports.

### Synchronous host functions

Register a borrowed, thread-safe callback in a task's import map. The same
program can run with a different grant in another task. A callback receives
the actual argument count and reads primitive values without coercion.

```rust
use ruvex_engine::{compile_script, DataModule, Exception, ExportValue, HostArgument,
                   HostArguments, HostReturn, Task};

let twice = |args: HostArguments<'_, '_>| match args.get(0)? {
    HostArgument::Number(n) => Ok(HostReturn::Number(n * 2.0)),
    _ => Err(Exception::TypeError),
};
let modules = [DataModule {
    specifier: "math",
    exports: &[("twice", ExportValue::Function { arity: 1, call: &twice })],
}];
let program = compile_script("import('math').then(m => m.twice(21))").unwrap();
let mut task = Task::start(&program, 65536).unwrap();
task.configure_imports(Some(&modules)).unwrap();
let progress = task.resume(&mut 10000);
```

Text arguments borrow UTF-16 units for the callback duration. Objects,
symbols and BigInts appear as opaque values. A function can return a number,
boolean, null, undefined or an unchanged argument by index. The last option
preserves identity without exporting a heap handle. Missing arguments are
undefined. Returning an exception raises a catchable guest error. The function
is callable but cannot be used as a constructor.

The callback runs synchronously within a VM step. Keep its work bounded and
avoid panics. VM fuel does not interrupt host code. The table and captured
state must outlive the task and any retained result snapshots.

### Asynchronous Rust exports

`ExportValue::AsyncFunction { arity, call }` returns a guest Promise. The
callback receives an opaque `HostRequest` and borrowed `HostArguments`. Copy
only the inputs needed after dispatch. Submit work to the host scheduler
and return `Ok(())` promptly. If dispatch fails, return an exception before
publishing the ticket. The guest call throws synchronously and the task does
not wait for a completion. The engine supplies no thread pool or I/O.

Send the ticket and any owned result data back to the task owner. Call
`task.complete_host_call(ticket, Ok(HostValue::Number(42.0)))` to fulfill,
or pass `Err(HostValue::Null)` to reject. Both outcomes support undefined,
null, booleans, numbers and `HostValue::Text(&units)`. The completion call
copies UTF-16 into the task heap, preserving embedded zeroes and unpaired
surrogates. The host can reuse the buffer immediately. An allocation failure
leaves the ticket pending, so the caller can collect and retry or return a
smaller result. The method returns `Ok(false)` for a duplicate
or foreign ticket. It queues reactions without entering guest code.

Drain the task with `resume`. When `waiting_for_host()` is true, wait for
completion instead of replenishing fuel. Also observe `waiting_ms()` when
timer waits are enabled. A completion can wake a timed wait. Outstanding
requests keep promises alive across collections, even when the guest drops
its last reference. The limit is 256 concurrent requests per task, subject
to heap limits. Dropping the task discards tickets. Cancel external work
separately in the host.

### Import evaluation

Argument evaluation can throw synchronously. Specifier conversion and
attribute inspection happen inside the rejection boundary. Data modules
accept no nonempty attribute list. Source-text linking, live export bindings,
module namespace exotic descriptors, cycles and top-level await require a
separate module graph implementation.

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

The optional `host-memory` feature of `ruvex-engine` adds synchronous operations with no system dependencies. An embedder uses [linked Scripts](scripts.md) and passes an immutable `MemoryNamespace` to `Task::with_memory`. Each task has its own permission set, names, identities and storage limits. Building the feature alone grants nothing. The regular CLI and `Task::start` have no memory namespace.

An explicit `MemoryOperation::HtmlDda` export supplies a callable object for testing legacy web semantics. It is falsy, compares loosely equal to null and undefined, and reports `"undefined"` under `typeof`. Optional chaining and nullish coalescing still treat it as an object. Calling it with no arguments or an empty string returns null. Other calls return undefined. The export provides no DOM access.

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

- `GlobalObject` exports a reference to the global object. `CreateRealm` creates another set of intrinsics in the same agent heap and returns a namespace with the configured export names. Grant both to inspect the new global object. Well-known symbols and the symbol registry are shared. Each realm retains its own intrinsic roots, scalar prototypes, regular expression state and random stream. Realm records consume the task heap budget and are retained until task disposal.
- Cross-realm support is experimental. Guest calls switch global and lexical environments and restore the caller on return or throw. Child scripts and indirect eval use their own globals. Cross-realm asynchronous jobs, exotic descriptors and host interactions still need broader verification. Do not use realms for security isolation. Use separate tasks for unrelated scripts.
- `RunScript` accepts a source string. It compiles a separate Script under the task's compilation and execution limits. Global declarations survive the call. Caller locals are not captured. The outer Script ordinal is preserved. Grant this only to guests permitted to introduce new source.
- `DetachArrayBuffer` accepts an unshared ArrayBuffer. The current buffers have an undefined detach key. An invalid receiver argument or mismatched key throws a guest TypeError. Repeated detachment is harmless. The first call releases the byte charge, keeps the object and its ordinary properties and invalidates all views.
- `Collect` traces the active instruction inputs and suspended callers, callback state and pending conversions. It completes synchronously in one paid call. Neither operation bounds elapsed time inside the instruction. Grant collection only where the host accepts repeated full traces.
- An omitted export is an absent property. `Unavailable` explicitly reserves an accessor that reports `Feature::HostBinding` on read. A guest catch cannot turn that unsupported operation into a successful run.

Run `cargo host-memory` for the feature tests. The [test host](../tools/README.md#memory-hook-conformance) also checks a single decoded program with no grant, detachment alone and both grants. The file carries no operation IDs or permissions. This API supplies no I/O, arbitrary native callbacks, scheduling or general module registry.

### Agent host

On targets with pointer and 64-bit atomics, the optional host-memory feature provides `AgentHost` and `Task::set_agent_host`. The embedder owns the scheduler, worker lifetimes and communication limits. Installing the scheduler does not grant script access to worker creation, messages or clocks. Declare each allowed operation in the task's memory namespace. Worker programs need their own grants.

- `StartAgent` accepts UTF-16 source. `Broadcast` sends a shared buffer and a signed 32-bit identifier. `Receive` creates a wrapper in the receiving realm and returns an object with `buffer` and `id`.
- `Report` and `ReadReport` exchange copied UTF-16 strings. A missing report yields null. `Leave` signals the worker's departure.
- `MonotonicNow` and `Sleep` use milliseconds. The host must bound sleep, blocking receives and synchronous waits, including cancellation during shutdown. A synchronous wait polls its ticket between host sleep calls. Host work is outside interpreter fuel accounting.
- [Asynchronous waits](arrays.md#binary-storage) settle in the originating heap. Poll that task's deadlines and pending notifications even while other agents are running.

The engine creates no threads on its own. Serialized programs carry no grants, shared handles or operating system resources.
