# Ruvex architecture

## Commitments

Ruvex starts with a pure Rust interpreter, independent tools and an explicit register instruction set. A complete implementation must support the mandatory semantics of [ECMA-262, 17th edition](https://262.ecma-international.org/17.0/). Edition changes require a documented baseline change. Browser-only legacy features, internationalization, proposal tests and host extensions have separate ledgers. No historical compatibility mode is planned. A fast restricted host profile cannot claim the conformance of the unrestricted implementation.

No existing engine is an implementation dependency, a source of internal design, or an execution fallback. A test coordinator may invoke independently installed programs and compare their public output. A failed optimization returns to ordinary verified register operations. There is no operand-stack dispatcher. Guest function activations, lexical environments, exception records, async tasks and roots have independent representations.

## Long-term execution principles

These commitments apply to the interpreter, shared runtime and every optional
compiler backend, regardless of branch or target.

1. **One definition of observable behavior.** The interpreter and shared
   runtime define JavaScript operations. Compiled execution must preserve
   results, exceptions, effect order, fuel and suspension state. On a failed
   assumption, resume at the first unperformed effect.
2. **Shared algorithms.** Put improvements that work without native code in
   the common engine. For example, improve JSON cycle detection once and test
   it with JIT disabled. Keep runtime helpers available to all execution tiers.
3. **General execution acceleration.** Compile operations that compose.
   Specialize using proven facts or guarded runtime feedback. Never depend
   on a benchmark identity, a particular register layout or a fixed loop
   template. Keep native code and feedback out of portable bytecode.

For each optimization, reviewers should identify the shared semantics,
the assumptions that justify faster execution, and the recovery path.
Require differential tests with changed inputs and code shapes. Measure
coverage and elapsed time separately against the same runtime. A new native
entry alone does not establish a speedup. See the [JIT engineering rules](jit-general.md)
for the implementation and validation checklist.

## Permanent portability requirements

1. Implement the engine in pure Rust. Retain a portable Rust interpreter as an execution path throughout the project, even if optional native acceleration becomes available.
2. The core libraries remain `no_std` with `alloc` where needed. Hosts provide operating system services. Peripheral tools, including the CLI, may use `std`. Keep compiler, bytecode, memory management and execution independent of ambient OS APIs.
3. The same `.rvbc` bytes must load and execute without recompilation or conversion across supported operating systems and CPU architectures with the required format, features and host APIs. Use explicit byte order and fixed-width fields. Never encode native pointers, Rust memory layouts, ABI details, paths to local source or host-specific executable code.

The [image acceptance gate](bytecode-files.md) requires one producer and byte-identical artifacts on all consumers. Record hashes, actual platforms and observed outputs. A cross-build is a separate check and cannot substitute for execution. Missing targets stay unverified until a run produces evidence.

## Components and data flow

Source text → scanner and parser → syntax tree with byte ranges → scope and early-error pass → typed control-flow graph → effect and liveness analysis → register placement and edge copies → encoded function → verifier → immutable executable → per-realm execution → explicit completion.

Source storage retains original units for source extraction and diagnostics. The UTF-8 API validates input. A code-unit entry must also preserve lone surrogates and exact line breaks. Never normalize identifier or string text implicitly. Ranges retain both source identity and a bounded map to UTF-16 locations. The scanner disambiguates regular expressions, division and template continuations with lexical goals supplied by the parser. Parsing has explicit nesting, token, memory and work limits. Syntax and early errors are distinct from module link failures and execution exceptions. All three remain attributable to source sites.

Each compilation unit has an independent constant pool, logical operation identifiers, register bound, nested functions, environment descriptions, handler table, resumable sites, GC maps and source ranges. Executables carry no realm-owned handles. At link time each realm owns its atoms, environments, literal instances and inline caches. The restriction on cross-realm sharing applies only to compiled artifacts. Within an agent, values crossing realms retain object identity and the correct originating intrinsics. Well-known symbols and the global symbol registry are shared across realms in the required identity domain. Coordinate well-known identities across agents and preserve the specified registry scope for Symbol.for. A realm is not an isolate. A code cache can be added later with a compiler/feature identity, input digest, size limits and full verification on load. Cached input is never trusted.

## Compiler decisions

The current [register lowering and control-flow pass](flow.md) implements direct local operands, block facts, conservative liveness and relocation before final verification. Its isolated build requires only the bytecode crate. The general SSA and allocation design below remains a target.

Start with basic blocks and explicit block parameters for expression joins and uncaptured local values. Use sparse SSA names inside a function, including the single-block case. Assign monotonically generated names and seal loop headers when all predecessors are known. Unresolved backedges create pending parameters. Remove a redundant parameter only after replacing uses and updating simultaneous edge arguments. A direct virtual-register builder for tiny functions remains a measured alternative. Neither path requires a stack ISA.

A binding becomes an environment cell when captured or exposed through dynamic name resolution. Mutable heap state, mapped arguments, private names, strictness, derived-this state, lexical TDZ, per-iteration environments and module live bindings are not scalar copies. A direct eval or with scope conservatively invalidates affected name assumptions. Reads may call guest code, mutate, throw or suspend. Record the reference base, receiver and original computed key value once, including super. Do not move property-key coercion before its specified phase. For a[k] = rhs perform the conversion at the store, after rhs. For compound assignment perform it during GetValue and reuse the converted key on the same reference. A suspended conversion stores its stage without repeating user effects. Preserve observable evaluation order, coercion, short circuit, object identity, and iterator close order. Attach exceptional successors before scheduling code.

A pure numeric node may be folded only when the appropriate ECMAScript type and all numeric corner cases are established. Value facts, effects, abrupt exits and fuel spans must survive folding. Initially allow copies and last-use reuse. Extend to sparse constant propagation, dead pure values, common subexpressions and loop motion only with independent off switches. Keep cold code compact. Do not split language semantics between optimized and ordinary handlers. Every new specialization needs a measured target class and a tested miss.

Compute liveness backwards at each operation and each transfer phase. Represent a potentially throwing, suspending or reentrant operation by separate successor edges at that point (or split the block). For each successor, simultaneously substitute edge arguments for its live block parameters. Subtract only values defined on that edge, including injected resume values. Union those outstanding predecessor demands, then add the operation's actual reads, implicit environment, phase temporaries and pending completion roots. This is the live set before the operation. Propagate through all earlier instructions in reverse order. Iterate loops to a fixed point. Keep deoptimization roots live even if ordinary evaluation no longer reads them. An exceptional edge cannot use an uncommitted normal destination.

For example, in a block taking x, computing y = f(x) and passing y to a block returning its parameter, the exit needs y and the entry needs x (plus f if it is a local). If a catch reads the previous binding z, z remains live at the call on the exceptional path. Do not recycle z before the call returns successfully. An in-flight call also retains any saved receiver and keys until the last phase using them. Verify diamond merges, swapped loop arguments, exception-only uses, resume injections, GC at reentry and overlapping call windows against unallocated execution.

 Allocate intervals in reverse-postorder numbering using a linear scan with holes or conservative extension through loops. Coalesce non-interfering names, reserve call windows and use one scratch slot for a parallel-copy cycle. Resolve critical edges in dedicated blocks. Scratch registers participate in bounds and root maps. Reject unrepresentable functions with a resource error. Offset zero, wraparound, large graphs and unreachable bytes receive structural validation. No value may be silently dropped at a merge.

See [linear scan on SSA form](https://doi.org/10.1145/1772954.1772979). The [instruction contract](instructions.md) specifies recovery and the ordinary execution path.

## Runtime protocol

Each agent has an explicit activation chain, job queues, realm handles, a shared budget and a cancellation source. The interpreter steps until a return, guest throw, suspension, host request, budget stop or fatal resource error. A binding to the host cannot bypass these contracts. The standard library uses built-in IDs and a small value/call protocol. A host request stores the return destination and any live roots before transferring control. All script, native and job entries charge the same checked ledger. Nested guest requests cannot create a new unrestricted budget.

Model the spec completion record explicitly. Finally paths can replace a prior normal, return, break, continue or throw outcome, with labels and iterator-close state preserved. Catchable errors have an associated realm. Termination, invalid executable and hard host limits are separate from guest exceptions. Generator and async continuations carry live registers, environment, pending completion, resume operation, exception path and realm. Resume by next, return or throw through the corresponding verified edge. An executing generator cannot be entered again. Use distinct job queues and host hooks for microtask policy, kept-alive objects, promise rejection events and module loading. Cycle-aware module linking and top-level await dependency tracking are separate from evaluation. Tail calls in required strict tail positions replace the frame after all required observable work and cleanup.

A fuel pause, host request or cooperative scheduler yield does not complete a Job. Retain exclusive ownership of the current Job on its agent, keep its roots and kept-alive set, and do not run another Job on that agent until the current one finishes or terminates. Nested synchronous execution remains part of the same Job. A language suspension, such as await, first completes the specified surrounding steps. Promise Jobs run in enqueue order and carry the specified Realm, active Script or Module and host-defined context. Clear kept objects only at the permitted job boundary. Test computed keys and interruption, nested finally, competing disposal and iterator failures, async generator queues, cyclic imports and rejection through top-level await.

The [Ruvex native module design](native-modules.md) scopes exports, handles and asynchronous jobs to a realm. The embedding host supplies services and drives scheduling. The core has no ambient I/O. Optional capabilities, timers, module retrieval and logging belong to the embedding contract. A future native tier can consume verified IR and the same safepoint maps, subject to the same tests, deoptimization rules and fuel. The [Cranelift and local cache candidate](native-tier.md) is deferred to measured optimization work. There is no native tier in the initial build.

## Script bindings

Retain declaration forms, source spans, block identity and statement order in the parser. Collect and resolve declarations before emission, rejecting early errors before evaluating initializers. Follow [global declaration instantiation](https://tc39.es/ecma262/2026/#sec-globaldeclarationinstantiation) and [block declaration instantiation](https://tc39.es/ecma262/2026/#sec-blockdeclarationinstantiation). Separate uninitialized lexical locations, initialized undefined bindings and unresolved references. Preserve the difference between a binding value and an empty statement completion.

Allocate fixed local registers for proven non-escaping locations. Keep lexical initialization and read checks explicit in verified control flow. Preserve references across right-hand side evaluation before assignments. Object-backed globals, captured names and dynamically resolved references require environment records. The initial isolated Script cannot claim shared-realm semantics. Check pauses, GC maps, early errors and file round trips before advancing to shared-realm and callable behavior.

### Current implementation

The compiler examines the complete statement sequence twice before emission. First it records declarations and scope boundaries. Each lexical scope owns a contiguous range following its parent. Siblings reuse the same slots. All `var` declarations in the Script belong to the root. A subsequent pass checks the path from each `var` site to the root for conflicting lexical names, including later declarations. Sorted name tables support duplicate detection and binary lookup. After collecting uses, the compiler assigns storage only to referenced bindings. It evaluates every initializer even if no one can observe the resulting local. A name mentioned by a descendant may need a shared cell even when its declaring body never reads it. The compiler conservatively reserves cells and passes each child the visible locations referenced in its subtree. Direct eval and host-observable global environments will require additional proofs.

[Control flow](control.md) includes conditional and switch statements, loops with per-iteration environments and try regions. In ordinary blocks a lexical declaration precedes any reachable use outside its temporal dead zone. Case selection can skip initializers in a shared switch scope. Those lexical bindings use environment cells with dynamic initialization checks. Both paths raise catchable reference errors on premature reads. A failing write emits its error after lowering the right operand. A declaration can use a separate temporary while the last nonempty completion stays live. The verifier traces that destination through initializers and excludes untaken exceptional exits. Long left-associated expressions use iterative emission in source order with the same nesting guard on recursive children.

A fresh task seeds declared variables with undefined. In a closed Script without functions, possible unresolvable writes in non-strict code reserve a value and an absence flag. The compiler rejects that provisional mechanism when it would cross function boundaries. Only an executed write clears that flag. Strict writes to a missing name raise a reference error. The three immutable global properties have restricted declaration and assignment rules. Unsupported intrinsic objects are rejected. This model applies to a closed Script with no ambient host bindings.

Captured lexical bindings have a runtime initialization bit. Dynamic environments and control flow that can bypass an initializer require the same check or a control-flow proof. Keep the runtime state separate from the verifier's assigned-register invariant. Add a real global object and per-realm environments before evaluating harness scripts and their tests together.

## Primitive property reads

The front end retains the receiver and key as separate nodes. Unescaped dot names enter the UTF-16 pool. The register instruction reads the evaluated receiver and key before replacing its destination. A computed key may change the source binding without changing the saved receiver. The [property access algorithm](https://tc39.es/ecma262/2026/#sec-evaluate-property-access-with-expression-key) makes abrupt completion during key evaluation observable even with a null receiver.

The interpreter implements length and indexed unit reads following [string own property semantics](https://tc39.es/ecma262/2026/#sec-stringgetownproperty). An in-range index yields one UTF-16 unit, including an unpaired surrogate. A [String object](intrinsics.md#string-receivers-and-utf-16-operations) exposes the same units through virtual descriptors and retains its backing text. A Number key of negative zero addresses the first unit. A text key spelling negative zero does not. Out-of-range keys consult the prototype chain when it has been installed. The standard library supplies inherited properties for strings, numbers and booleans. Operations requiring a missing primitive prototype can terminate with `Unsupported(PrimitivePrototype)`. This is a capability gap, distinct from a guest exception or an exhausted budget.

## Ordinary data objects

The [object initializer](https://tc39.es/ecma262/2026/#sec-object-initializer) lowers to a fresh register value followed by source-ordered data definitions, a possible prototype setter and spread operations. Ordinary lookup respects shadowing and null prototype termination. A prototype reference to another task object carries identity. The default prototype resolves to [task-local roots](intrinsics.md) once installed. Before installation it is a sentinel. Unsupported methods retain explicit capability errors. Deleting a property considers only the receiver's own descriptor. The legacy prototype setter can throw on a cycle even in non-strict code.

The independent object crate handles complete data descriptors and [own key ordering](https://tc39.es/ecma262/2026/#sec-ordinaryownpropertykeys). The heap owns handles, mutations, charges and reachability. The VM combines these services with literal lookup, primitive conversion, [assignment semantics](https://tc39.es/ecma262/2026/#sec-ordinarysetwithowndescriptor) and strictness. Simple property assignment retains the evaluated base and raw key across the RHS. Compound operations read once and reuse a converted key. Postfix updates preserve the converted previous number or integer. Short-circuit branches return the selected operand with its original identity. The [instruction contract](instructions.md) describes multi-step spread.

### Literal field positions

Each task keeps 64 two-byte field offsets shared by string property access and script binding lookup. Name resolution selects the current binding table before consulting an offset, including after dynamic declarations. A literal selects a candidate offset by its string pool index modulo 64. A computed string selects one by length and endpoint code units. Reads can borrow the full string. Writes and general lookups that need a mutable heap borrow use temporary storage for up to 32 UTF-16 units and otherwise retain the general conversion path. At that position the engine checks the entire UTF-16 key against the current receiver and reads its current descriptor. A collision, a changed position or an unrepresentable offset costs a lookup. The hints retain no handles, property values or prototype assumptions. They are absent from RVBC and need no tracing.

Only an own data value can complete a direct read. Direct writes also require a writable descriptor. Deferred methods, mapped arguments, proxy traps, inherited members and accessors use ordinary execution. An array's virtual length is handled separately. Integer indices on ordinary objects reuse the validated receiver to probe the sorted index prefix. An out-of-range typed array index must still stop before the prototype.

### Numeric registers

Bitwise operators on Number registers share the same low-word conversion and shift semantics as converted operands. Values with magnitude below 2^63 truncate to a signed 64-bit integer before narrowing. Larger inputs and non-finite values take the modulo path to avoid a saturating conversion. Objects still perform observable conversions in order. BigInt operations retain their own arithmetic and work limits. A primitive result consumes the original instruction debit and requires no additional bytecode or RVBC feature.

The grammar for [exponentiation](https://tc39.es/ecma262/2026/#sec-exp-operator) associates to the right and restricts unparenthesized unary bases. [BigInt exponentiation](https://tc39.es/ecma262/2026/#sec-numeric-types-bigint-exponentiate) uses bounded repeated squaring. A negative exponent throws a RangeError. Insufficient storage or arithmetic work is a host limit. The [Number operation](https://tc39.es/ecma262/2026/#sec-numeric-types-number-exponentiate) handles signed zero, infinities and NaN before a finite approximation. The portable implementation uses binary range reduction, paired residuals and fixed-length series. Sampled agreement does not establish correct rounding for all inputs.

## Register calls and remaining execution boundaries

[Register calls](calls.md) use immutable per-body records, traced function identities, explicit return destinations and a separate window per activation. A single interpreter dispatches all bodies. Each invocation can preserve its own pending spread, receiver and environment through accessor callbacks and suspension. The same unit can arrive from source compilation or portable RVBC. The compiler emits the current narrow instructions directly. The verifier reconstructs protected intervals and exceptional edges. General CFG allocation and optimization remain target architecture.

The current global receiver provides identity only. A [linked group of Scripts](scripts.md) has per-Script declarations, a private shared name table, one set of literal pools and task-local intrinsics. Harness sources execute before the test in a fresh task. Independently loaded programs still need a lifetime and linking policy. [Array execution](arrays.md) shares descriptor storage and explicitly named argument lists with the call protocol. Other open work includes symbols as keys, proxies, general iterators, intrinsic methods, inline caches and reentrant conversion.

## Dynamic source execution

The interpreter borrows the initial verified program. All four dynamic
function constructors compile additional units in the same task. Non-string
input to intrinsic `eval` passes through unchanged. String evaluation
compiles a verified Script unit. The register engine executes its entry
with a fresh environment in the existing realm. Non-strict global variable
declarations can create deletable bindings. Lexical declarations and strict
variables stay local. Direct calls inherit strictness at parse time without
inserting a directive or moving source offsets.

For a potential direct call with local bindings, the compiler allocates
addressable cells and records the visible names at the call site. Only a
call resolving directly to the intrinsic uses this metadata. The new entry
aliases the existing cells by identity, so writes remain visible to escaped
closures. A fresh iteration keeps its own copied or uninitialized cells.
Read-only import aliases cannot become mutable through an evaluation scope.

Ordinary functions share their receiver and arguments bindings with
direct evaluation. Arrow calls inherit the enclosing bindings. Calls whose
first argument is known to produce a non-string value can use normal
dispatch because the intrinsic passes that value through unchanged.

Direct calls carry the enclosing new.target and method home cells when
available. Class fields pass the restriction on arguments through lexical
arrows. Private identifiers are checked against the visible class scope
before execution. Indirect calls omit those names. A non-strict function with a potential direct evaluation opens a private
variable directory. New eval variables survive in this activation and its
closures. Block renewals share the directory, while separate invocations
have independent directories. During default parameter initialization the
parameter bindings participate in declaration conflict checks. Body-only
bindings stay out of the parameter environment. Existing function variables
can be reused without resetting their values.

A non-strict `with` statement boxes its operand once. Identifier lookup
checks each visible object from the inside out using ordinary property
operations, including proxy traps and the well-known unscopables symbol.
The selected object and key remain in registers during assignment.
Functions capture the object by a traced cell. Re-entering the statement
in a loop renews that cell. A direct eval receives object environments
through verified scope descriptors. Indirect eval uses the global scope.

Local evaluation remains partial. Super constructor calls, packed private
keys, and interactions between nested eval, destructuring and object
environments need further work. The sections
below distinguish current mechanisms from remaining goals.

### Code ownership

The task owns additional verified programs. Disjoint virtual ranges identify
instructions, functions and constant pool entries across calls, handlers,
suspensions and jobs. The interpreter translates references on access.
Relative jumps and register numbers remain local. An installation leaves
the caller's instruction words and verifier metadata unchanged.
Hosts can lower the aggregate code budget with `Task::restrict_dynamic_code`.
A zero budget prevents installation. Units live until task destruction.

Literal identities that escape a frame must remain meaningful after a call
returns. Resolve local string, integer and regular expression indices through
a table of stable task-wide keys before publishing guest values. Include the
unit in template identity and source lookups. Keep short literal operands
local even when the task contains more than 256 strings. Guard against
index overflow before installation. Initially retain units until task
destruction and cap aggregate code, metadata and literal bytes. Reclamation
requires tracing every live code reference, including suspended calls and
unobserved promise reactions.

### Observable semantics

- For `Function`, generator, async and async generator constructors, convert
  arguments in order, validate the formal parameters and body separately,
  then check the complete function and its early errors. Create the function
  in its constructor realm with the appropriate global environment and
  derived prototype. Keep the specified anonymous function source text.
- Classify a potential direct eval call in the compiler. At runtime check
  the resolved reference and intrinsic identity. A replaced function follows
  ordinary call dispatch. An alias, optional call or comma expression calls
  intrinsic eval indirectly. A direct call preserves strictness, lexical and
  variable environments, private names, receiver, super and new.target
  context as permitted by the calling code.
- Make potentially visible bindings addressable before register allocation.
  Retain even otherwise unused bindings and their initialization state.
  Closures and direct eval share the same mutable cells. Check declaration
  conflicts before publishing any sloppy eval variable bindings. Strict eval
  declarations stay local. Preserve empty completion separately from
  `undefined` when evaluating the last statement.
- An indirect eval starts with the realm global environment. Both forms
  execute on the existing register machine and propagate thrown values and
  completion records through normal call boundaries. Neither form receives
  new host capabilities.

### Installation and verification

The host policy controls string compilation per realm. The engine supplies
a compiler service, keeping the interpreter independent of the parser.
Charge source conversion, parsing, verification, allocation and execution
to the invoking task. Check cancellation between bounded stages. Keep
conversion side effects on failure, discard unpublished units, and separate
syntax errors from resource exhaustion. A cache hit must still check policy
and context. Cache verified code only, never a closure or an environment.
Runtime keys and host addresses are excluded from RVBC.

Verify in this order:

1. Load two units with colliding local indices. Return literals, nested
   closures and regular expressions across units. Exercise catch and finally,
   collection at every instruction, suspended generators and queued jobs.
2. Test constructor coercion order, independent parameter parsing, lexical
   isolation, source identity and prototype selection. Exercise indirect eval
   against the same global object before enabling direct eval.
3. Compare direct and indirect evaluation under shadowing, reassignment,
   temporal dead zones, strict mode, classes and private environments.
   Include global declaration conflicts, runtime errors and empty completion.
4. Run the fixed conformance inventory, including disabled-policy,
   cancellation and allocation failure tests separately. Measure initial
   compilation, cache hits, ordinary call overhead and retained bytes.
   Check single-unit execution against the unchanged baseline.
