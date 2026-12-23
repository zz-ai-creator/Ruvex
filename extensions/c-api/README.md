# Experimental C embedding

Build the optional library with a stable Rust toolchain from the repository root.

```sh
cargo build --locked --offline --manifest-path extensions/c-api/Cargo.toml
```

Include [ruvex.h](ruvex.h) and link the dynamic or static library. The C ABI is
experimental. Build the library and header from the same revision. The
[standalone C test](check.c) accepts the path to an RVBC image of `6 * 7`.

Each `ruvex_eval` call runs a fresh task with the core services and a 65,536-byte frame
budget. No clock, file access or external provider is supplied. Pass a UTF-8
script or a complete RVBC image and its byte length. The engine checks
source or image size before decoding. Keep the input readable and immutable
until the function returns. Callers must provide valid pointers and enough
native stack for compilation and execution.

The optional receive callback runs synchronously once on success. Copy any
needed data before returning. The string view includes embedded zero units
and may contain unpaired surrogates. The BigInt view exposes native 32-bit
limbs with a separate sign. In single-call mode objects and symbols return `RUVEX_UNSUPPORTED`.
Guest exceptions return `RUVEX_EXCEPTION` without exposing guest references.

A nonzero poll result cancels execution. Polls occur
before each nonempty slice of up to 1,024 fuel units. Fuel does not bound
compilation time, image verification, native operations or callback latency.
Neither callback may unwind
or jump across the foreign boundary. Rust panics caught in unwind builds
return `RUVEX_PANIC`. Process aborts, stack overflow and invalid host memory
are outside this guarantee.

## Resumable tasks

Use `ruvex_task_create` to compile a script or verify and load an image once.
On success the task owns the program and the caller can release the input.
Keep its nonzero ID on the creating thread. IDs are local to the loaded
library instance. They are identifiers, not security credentials.

Supply fuel to `ruvex_task_resume`. Only `RUVEX_EXHAUSTED` requests another
slice of fuel. `RUVEX_WAITING` requires a host completion before resuming.
Zero fuel leaves a runnable task unchanged. Pass the context and
callbacks on each call. A successful result is delivered once. Completion,
exceptions and cancellation are terminal. A subsequent resume returns
`RUVEX_FINISHED`. Reentering or dropping an active task returns `RUVEX_BUSY`.
Unknown, released and foreign-thread IDs return `RUVEX_INVALID`.

Call `ruvex_task_drop` on the owning thread to release each paused or terminal
task. Release all tasks before library unload. Handles cannot be persisted
or transferred across threads. To start a separate task elsewhere, pass the
same RVBC bytes to that thread.

## Reading completed results

A successful task keeps its return value alive until release. For an object
the callback receives `RUVEX_OBJECT` without a heap pointer. Use
`ruvex_task_read` after the resume call returns. An empty path selects the
root. Each segment is a UTF-16 key with an explicit length. For example,
the path `["items", "0", "price"]` reads an array element and its price.
The path is limited to 64 segments and 65,536 UTF-16 units in total.

Traversal reads own data properties of ordinary records and arrays. A
missing property yields `RUVEX_MISSING`. An explicit undefined value yields
`RUVEX_OK` with kind `RUVEX_UNDEFINED`. Traversal never follows prototypes,
invokes getters or runs proxy traps. Accessors, exotic receivers, symbols
and traversal through primitives yield `RUVEX_UNSUPPORTED`. A paused,
cancelled, failed or released task cannot be inspected. Borrowed output
data expires when the callback returns, even while the task remains live.

## Retaining nested objects

`ruvex_object_retain(parent, path, depth, &child)` creates an independent
read-only ID for an object selected from a successful task or another
retained ID. A zero-length path retains the selected object itself.
The returned ID starts at that object, so subsequent calls to
`ruvex_task_read` need only the remaining path. Keys and payloads are not
copied into the ID. Releasing the parent does not invalidate the child.
Object IDs cannot resume execution.

Call `ruvex_task_drop` once for each ID on its creating thread. Each live
object ID retains the whole immutable task heap and program. Copy small
values during the receive callback and release unused IDs promptly.
In Rust, `Task::into_snapshot` consumes a successfully completed task and
`ResultSnapshot::select` returns another view sharing the same allocation.

## Host modules

Call `ruvex_task_register(task, modules, count)` once before the first
resume. The host grants up to 256 exact module specifiers with at most
64 functions per module. Descriptors and UTF-8 names (up to 256 bytes)
are copied. Duplicate names in one module or duplicate specifiers reject
the entire registration. Each task needs its own grants, including tasks
created from the same stripped RVBC bytes.

Zero-initialize each `ruvex_function` and set exactly one of `callback`
or `dispatch`. Recompile C clients with the matching header.

A synchronous callback receives its 64-bit host token, argument count, borrowed values
and a writable reply. Keep the callback code available throughout execution.
The token is opaque to the guest. Never retain argument or reply pointers.
Text uses UTF-16. Objects, BigInts and symbols arrive as `RUVEX_OPAQUE`.
The first eight argument descriptors fit inline. Calls exceeding 256
arguments raise RangeError before invoking the callback.

Return `RUVEX_RETURN` after setting the reply kind to undefined, null,
boolean, number or `RUVEX_ARGUMENT`. For a boolean set the number field
to zero or one. For an argument set the zero-based argument field to
preserve its identity. An out-of-range index produces undefined. Return
`RUVEX_TYPE_ERROR` or `RUVEX_RANGE_ERROR` to throw a guest exception.
The callback runs synchronously on the owning thread. Its own work is
outside the guest fuel budget.

See [the C host test](check.c) for registration, error handling and
execution using one fuel unit per resume.

### Asynchronous exports

Set `dispatch` to receive the host token, request ID, count and borrowed
arguments. Copy any inputs needed later and return promptly. The JavaScript
caller receives a Promise. At most 256 requests can be pending per task.

Return results to the creating thread and call
`ruvex_task_complete(task, request, rejected, value)` outside the callback.
Use zero for fulfillment or one for rejection. Zero-initialize the value,
then set the kind and payload. Supported kinds are undefined, null, boolean,
number and string. Strings use at most 4,194,304 UTF-16 units, subject to the
remaining heap budget, and are copied during completion.

Requests can finish out of order. Duplicate or foreign IDs on a live task
return `RUVEX_MISSING`. Invalid payloads and storage failures allow a retry.
Completion never calls guest code. Resume to process queued reactions.
Dropping a task invalidates all requests. The host must cancel external work.
