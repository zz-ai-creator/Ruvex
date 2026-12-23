# Ordered Scripts in a fresh task

The Rust entry `ruvex_engine::compile_scripts(&[&str])` links one to 256 Script sources into one verified program. Total UTF-8 input is bounded to one MiB. Per-Script parser limits and the normal program, register, constant and verifier limits still apply. This is useful for a preselected set of library scripts followed by an application entry.

```rust
use ruvex_engine::{compile_scripts, Progress, Task, Value};

let program = compile_scripts(&[
    "function run(){return later()+offset}",
    "const offset=2;function later(){return 40}",
    "run()",
]).unwrap();
let mut task = Task::start(&program, 1 << 18).unwrap();
let mut fuel = 20_000;
assert_eq!(task.resume(&mut fuel), Progress::Done(Value::Number(42.0)));
assert_eq!(task.script_index(), 2);
```

## Script boundaries

Each source has its own directive prologue. A strict Script does not change the mode of the next Script. A function called from another Script retains the mode of its definition. The [BeginScript instruction](instructions.md) carries the mode and ordinal through RVBC serialization and execution pauses.

For example, a proxy in the global prototype chain can report a binding during resolution and remove it before the read. In that case a strict read throws a ReferenceError and a non-strict read produces undefined.

## Repeating an entry in one task

After a normal return, call `Task::restart()` before terminal collection to
schedule the same verified entry at instruction zero. Call `resume` with fuel
to execute it. A paused or failed task cannot restart. A terminal `collect`
may release everything except the result and closes the restart window.

The register window is cleared and captured entry cells are allocated afresh.
Global objects, prototype mutations, host bindings, stored closures and their
original cells remain in the same realm. Repeated declarations and side effects
can therefore be observable. The heap, statistics, dynamic code limit and
remaining integer work persist. A fresh cell allocation may fail under quota.
Use separate tasks for different trust domains or independent executions.

```rust
use ruvex_engine::{compile_script, Progress, Task, Value};

let program = compile_script("Array.prototype.n=(Array.prototype.n||0)+1").unwrap();
let mut task = Task::start(&program, 1 << 18).unwrap();
let mut fuel = 20_000;
assert_eq!(task.resume(&mut fuel), Progress::Done(Value::Number(1.0)));
task.restart().unwrap();
assert_eq!(task.resume(&mut fuel), Progress::Done(Value::Number(2.0)));
```

## Optional object storage reuse

`Task::set_object_reuse(slots)` permits the collector to retain cleared headers
and buffers of at most four fields for future ordinary objects. No guest roots
are retained. The default is zero. The maximum is one slot per 32 KiB of heap
limit, capped at 256. The free list is reserved when enabled. Changing its size
discards the previous cache, and zero releases it. Use
`Task::recycled_object_bytes()` to inspect the additional storage outside
logical live heap charges. Measure representative workloads before enabling it.

## Boundaries

Each input gets its own parser, directives and early errors. The linker retains a single owner for literal indices and function records. A closure created in one Script can access an object or text allocated by another in the same task. Register windows can be reused across top-level sections. Captured root block cells have disjoint indices. No mutable JavaScript state is shared when a second task starts from that program.

A host with an explicit `RunScript` grant may enter a separate Script from a guest call. It uses the same global environment, preserves the caller's script ordinal and does not capture its lexical scope. Compilation consumes the dynamic source budget. A syntax error is catchable. A missing host operation remains a separate failure.

Only the current Script instantiates its declarations. A later declaration cannot make a name visible while evaluating an earlier Script. Functions resolve shared names when executed. A private traced dictionary distinguishes variables, provisional implicit globals, mutable and immutable lexical names and their initialization states. A read before initialization throws even under typeof. Strict assignment to a missing binding fails. Sloppy assignment can introduce a provisional name. Local references need no host resolver. A host can opt into a [task-scoped memory namespace](native-modules.md#task-scoped-memory-operations) for an otherwise unresolved Script name. Use `compile_scripts` even for a single source when linking a host name.

`Task::script_index()` reports the current entry ordinal for diagnostics, including while running a callee from a different section. It is not an authorization check. Embedders can reserve unavailable shared names using `reserve_script_globals`. A lookup of an undeclared reserved name stops with a distinct unsupported-host-binding indication. This does not install a host service. Guest declarations retain their normal behavior. After an uncaught object reaches a terminal result, `uncaught_has_prototype` can compare its direct prototype with a named constructor's data property without invoking guest code. This query establishes identity, not provenance.

## Limits and checks

This interface precompiles every section before executing any. It cannot append a new source to a running task. [For-in](control.md#property-enumeration) can enumerate object-backed variable and function declarations. Lexical bindings never become properties of the global object. Non-strict eval distinguishes variable and function declarations on global data properties. A non-extensible global rejects new global declarations while existing writable properties and local variables remain usable. Configurable built-ins can be redefined as accessors. General host job scheduling remains separate. A failure during a later parse prevents the whole group from starting. A runtime exception stops the ordered execution. Use a new task for an unrelated group.

Use `cargo scripts` to exercise cross-Script lookup, redeclaration, closures, isolation, numeric and string literals, early exits, single-word resumption and collection. The file integration test also drops the producer and executes an encoded linked group in another process. The [test driver](../tools/README.md) supplies real helper sources and records helper failures separately.

## Identifier spelling

The parser recognizes [ECMAScript identifier names](https://tc39.es/ecma262/2026/multipage/ecmascript-language-lexical-grammar.html#sec-names-and-keywords) with Unicode 17.0 `ID_Start` and `ID_Continue`, plus the JavaScript additions for dollar signs and underscores. This includes supplementary code points, combining marks in continuation positions, and both join controls. A Unicode escape must denote a valid code point for its position. A pair of separately escaped surrogates is invalid in an identifier.

```js
let \u03B1 = 40;
let e\u0301 = 2;
let \u00E9 = 0;
α + e\u0301 + é;
```

This returns `42`. Raw and escaped spellings of the same code points address the same name. Canonically equivalent sequences remain distinct. No normalization or case folding occurs. Escaping a letter cannot turn a name into a keyword token. Reserved words are still rejected in binding positions after decoding. Property names and private identifiers have their own grammar.

Source spans use the original UTF-8 offsets. Decoding leaves the source untouched. Only escaped names require owned spellings during lowering. Bytecode carries the resulting UTF-16 constants and needs no Unicode tables at execution time.

## Short-circuit expressions

Use `value ?? fallback` to supply a default for `null` or `undefined`. This preserves zero, false and the empty string. Parenthesize mixtures of `??` with `&&` or `||`. The assignments `??=`, `&&=` and `||=` read the target once. When the left value decides the result, execution skips both the right operand and the write.

An optional chain can guard a named property, a computed key or a call. In `obj?.method?.(arg())`, a missing object skips the property read. A missing method skips the argument. A call on a present method retains `obj` as its receiver. An existing non-callable value still causes a TypeError. Parentheses end the chain, so `(obj?.child).value` reads from the result even when the chain produced undefined.

```js
let settings = { count: 0 };
settings.count ??= 12;
let size = settings.measure?.() ?? 42;
settings.count + size
```

An optional chain cannot itself be an assignment target. Deleting a property through a skipped chain yields true. A private field still requires a valid declaration and a brand check on a present receiver. The compiler uses existing register operations and control-flow edges, so these expressions require no additional RVBC feature flag.
