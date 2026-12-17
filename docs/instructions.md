# Instruction and recovery contract

## Current portable subset

The current verifier accepts only the 32-bit single-word forms. The low byte selects an opcode. Extension forms are reserved and rejected. [Experimental .rvbc files](bytecode-files.md) preserve instruction words exactly and reconstruct the same verifier state. The broader encoding below describes future options.

The scalar path handles constant loads, copies and selected Number operations before preparing a resumable effect. All reads use the verified register indices. Each word consumes one unit on either path. A type miss retains both inputs and continues the same instruction. No additional opcode or file feature is required. [Object conversions](intrinsics.md#operator-conversions) can suspend, keeping the first converted value live while the second operand runs guest code. Each return to the instruction pays another unit. The destination changes only on completion.

A `Raise` word stores a checked guest exception tag in operand A. Both other bytes are zero. It reads and writes no registers, has no normal successor and costs one instruction. A refused budget leaves the PC at the word. Re-observing the terminal result costs nothing. Dead words still pass structural validation. A catch can receive a materialized error. See [control flow and suspension](control.md) for the distinction between guest throws and host failures.

For an own data read with a literal name, the interpreter borrows the UTF-16 spelling from the verified program. It inspects the receiver only after handling scalar operations and any active callback. A hit returns the current data value. The interpreter consults the ordinary lookup path for an inherited property, an accessor, a deferred method, a protected global, a missing key or a pending collection. There is no cached descriptor to invalidate. Deletion and membership tests can also borrow literal names. Dynamic keys still use the conversion machinery.

The `Get A B C` word reads the base in B and key in C and writes A. Both sources must be defined even if A aliases one of them. A failed primitive unit-string allocation may retry after tracing both inputs at the original instruction. Boxed string indices can return a traced view into the immutable text. For verified literal keys, a direct read can return a stored data value or array length. A miss requires ordinary lookup. It cannot establish absence, especially for accessors, mapped parameters, deferred methods and virtual string indices. Prototype-dependent access outside the implemented subset returns an explicit unsupported outcome.

| Instruction | Register effects |
| --- | --- |
| `Guard A s16` | Protect the following nonempty interval up to its forward target. An exceptional transfer defines A with the thrown value. |
| `Throw A` | Read A as the thrown value. No normal successor. |
| `InstanceOf A B C` | Read B and C, check the right callable and follow the left object's prototype chain. Write A only on normal completion. |
| `NewObject A` | Allocate a fresh identity into A. |
| `Define A B C`, `Set A B C`, `StrictSet A B C` | Read receiver A, key B and value C. Mutate the receiver, preserving all three registers. |
| `SetPrototype A B` | Read receiver A and prototype input B. |
| `Has A B C` | Test key B in object C, writing the Boolean into A. |
| `Delete A B C`, `StrictDelete A B C` | Remove key C from base B and write the Boolean into A or throw. |
| `ToKey A B`, `ToNumeric A B`, `Increment A B`, `Decrement A B` | Convert or update B into A. A separate store commits an update. |
| `Spread A B` | Read target A and source B. Visit the next own property or UTF-16 unit. |
| `Power A B C` | Raise B to C and write A. The integer path also consumes arithmetic work. |
| `Closure A BC` | Create a callable for a direct child body at index BC and write A. |
| `Call A B C`, `Construct A B C` | Read the callee, receiver and C actuals from the consecutive window beginning at B. Commit A only after successful return. |
| `Receiver A` | Bind the active receiver and write A. Arrows read a captured receiver with LoadCell. |
| `LoadCell A B C` | Read cell C through B parent links into A. |
| `InitCell A 0 C`, `StoreCell A B C` | Read A and initialize or change a cell. Initialization is local. |
| `Getter A B C`, `Setter A B C` | Read receiver A, key B and callable C. Preserve the other half of an existing accessor. |
| `Arguments A` | Use r0 and the suspended caller's inputs. Materialize the actuals into A, charging separately for setup, each index and publication. |
| `MapArgument A B C` | Associate an existing argument B of object A with local cell C in a non-strict function with simple formals. |
| `NewArray A` | Create an empty sparse array and write A. |
| `Elide A` | Read A and advance its length by one without defining an element. |
| `Append A B` | Read target A and define the next indexed property with B. |
| `Extend A B` | Read target A and iterable B. Append one yielded value per successful step. |
| `Rest A B` | Create an independent array in A from the caller's actuals beginning at immediate B. C must be zero. |
| `CallList A B C`, `ConstructList A B C` | Read callee B, receiver B+1 and dense input list C. Commit A on successful return. |

The [array execution contract](arrays.md) specifies elisions, iterable continuations and length changes. Rest may appear only inside a function whose last input has the specified formal index and whose expected argument count excludes that input. The use iterator includes the full call range, with an exclusive end computed in u16. The verifier bounds every access and branch by the owning body. Only callee, receiver and formal input registers start assigned in a non-root body. An argument index and a cell index are immediate values. Neither denotes a dynamic register. See [register calls](calls.md) for the continuation rules.

Spread retains its logical PC and both live source registers while more input remains. An activation-local cursor advances after each committed property or skipped nonenumerable entry. Each visit and the final end check cost one fuel unit. An empty budget cannot change the cursor. A retry after collection resumes the same unpublished step. For a source that can invoke getters the VM first snapshots keys in enumeration order. It pays for the snapshot incrementally and rechecks the descriptor before each read. The caller keeps the returned value traced until it can define the target property. A getter cannot be replayed by a fuel pause or an allocation retry.

## Encoding under evaluation

Use a word-addressed instruction stream. The first candidate is a 32-bit little-endian word with a seven-bit opcode, one extension bit and three unsigned eight-bit fields A, B and C. The logical format comes from an exhaustive opcode descriptor. ABC arithmetic writes A after reading B and C. A constant read uses A and one unsigned BC index. A conditional edge reads A and a signed displacement in BC. An unconditional edge has a signed ABC displacement. Return reads A. Every unused bit must be zero. Internal offsets are measured from the first word after the complete instruction. Use checked wide arithmetic before narrowing.

An extended instruction has a second 32-bit payload. For ABC it carries high bytes for each of A, B and C with the last byte reserved zero. For A+BC it adds eight high bits to A and sixteen high bits to BC, leaving eight reserved zero. An extended unconditional displacement uses zero ABC and a signed 32-bit payload. Reject redundant extensions, overflow, unknown opcodes, extra entry points into payloads and unrepresentable indices. For a branch, decide whether the short form fits after hypothetically shrinking that instruction and adjusting later addresses. A backward displacement of −32769 in extended form becomes −32768 when shortened, so the extended form is redundant. Start wide, relax to a fixed point, then verify actual targets independently. The decoder consumes words deterministically independent of branch conditions. Byte serialization is not a public interchange format.

The encoding experiment compares byte length and dispatch mechanics only. Its unsigned laboratory tape has no external loader and uses another high-bit packing for wide operands. The verified ISA must have its own round-trip and adversarial test suite before adoption. An alternate fixed-wide decoded form stays a benchmark candidate for unusually large functions. No accumulator is necessary to supply a hidden operand. A handler may retain the last result locally only as a disposable cache. Invalidate at every join, discontinuous edge, poll, call, host return and resume unless provenance is proved on all paths. Exercise bypassed writes, callbacks and actual branches before adopting a cache.

## Verification

1. Bound work and allocations before decode. Validate every instruction, including structurally unreachable portions, all operand widths and constant tags. A register index must be strictly less than the frame width. The ABI bounds width by 65,535 registers including scratch and hidden state. Reject invalid spans with checked arithmetic.
2. Build an instruction-start map. Reject out-of-range entry, branch, catch, finally, suspension, cleanup and resume targets. Require explicit terminators. Check lexical and handler nesting, including exits and pending completions. Bind source ranges to the owning function.
3. Entry parameters and explicit initializers define the initially written registers. For each reachable normal or exceptional edge propagate definitely written sets by intersection and types by conservative join. Validate uses against the fixed point. A failed operation does not define its normal result. A lambda capture or frame map may only read initialized locations. A TDZ sentinel is a defined internal value with explicit checks before exposure.
4. Check parallel edge transfers against the original predecessor values. Verify that a suspension, host transfer or poll records every live root, not just ordinary successor uses. Resume inputs have their own definitions. Verify transfer width, pending destination, handler state and completion kind. A missing mapping rejects the function.
5. Only opaque verified functions can run. A typed builder and a future cache loader use the same verifier. No guest can construct unchecked opcodes. Negative fuzzing covers malformed bytes, invalid cross-function edges, bad constants, huge offsets, joins, live aliases and dead handlers.

## Register maps in the current subset

Verification shares the instruction read and write sets between definite initialization and backward liveness. Each instruction takes the union of successor live-ins, kills its destination and adds the original operands. This order preserves overlapping reads. Branches and backedges participate in the same fixed point. The resulting bitmap uses one bit per register, rounded up to a byte per instruction. Failure to converge within the work budget rejects the program. During collection a paused task clears dead slots and scans the remainder. A primitive allocation retry uses the allocating instruction's input map. Exceptional edges and resumable calls require additional maps before those operations can be admitted.

## Effects and dispatch

The instruction descriptor defines input reads, output writes, branch targets, source span, cost, non-local state changes, potential allocation, guest reentry, failure, suspension and host effects. Unknown effects are conservative. Write the destination after all source reads. Arithmetic may need user conversions, additions may concatenate, reads may call accessors, and a store may call proxy traps. Guards are valid only until the next relevant mutation, guest call, collection or host boundary.

Each logical instruction has positive cost. A logical PC belongs to the pre-optimization operation stream, not the physical encoding, so a wide payload adds no charge. A frame is (executable, realm, logical PC, physical PC, base, width, return destination, lexical environment, handler chain, pending completion). Normal calls pass a named window and explicit receiver; constructors carry new.target. Borrowing the window is legal only with the lifetime, mutation and reentry checks of the call protocol. Copy or capture before escape. Reentry never holds a Rust borrow into movable storage. Grow an activation chain with checked bounds rather than recursively invoking the native dispatcher.

A resumable instruction begins at an unpaid logical PC. Verify cancellation and reserve the next unit before any guest-observable work. On insufficient fuel expose an opaque stopped execution with that PC. On success commit its effect once and advance. If a paid instruction triggers user code, store a paid continuation, explicit phase, result destination and live roots before entry. Resume the continuation without re-reading a key, calling a getter twice or charging the caller again. A throw consumes the attempted operation's charge and follows its verified exceptional edge. No charges on inspecting a finished result. Hard resource termination does not enter catch handlers or run unbounded cleanup.

For ordinary pure runs the dispatcher may precharge a complete sequence only if all guards succeed, no intermediate poll or abrupt completion is required, and the full cost fits. On a miss return to the first unpaid logical PC. Keep a reconstructible ordinary code path for every fused or deleted span. For a reduced loop reserve only complete safe iterations with checked products, bound the cancellation interval and retain the induction and reduction states. No partial vector writes across a failing guard. Calls, getters, proxies, coercions and user iterators break speculation unless an independently verified guard excludes reentry. Step budgets for native work use bounded chunks and resumable phases. For allocation failure or a failed preflight leave no partially published objects.

## Test gates

For each instruction family test explicit operand locations directly, boundary encodings, zero fuel, every pause until completion, overlap with destinations, invalid spans, exception edges and interrupts during reentry. Compare ordinary and specialized register execution on every boundary, including partial output, visible writes, pending jobs and remaining fuel. Tests of numeric operations include signed zero, NaN, infinities, shifts, large conversions and mixed type errors. Gate specialization by hit counters plus rejection cases. Track static instruction coverage, actual dispatch, specialization counts, semantic service calls and fuel separately.

## Global name operations and library calls

LoadGlobal writes register A from the binding named by UTF-16 pool entry BC. StoreGlobal reads register A and updates that binding. Both operands are verified even for unreachable words. An uninstalled or unknown binding cannot grant a capability. TypeOf reads B, writes A and requires zero in C. The compiler handles a missing identifier independently of a binding before initialization.

[Library calls](intrinsics.md) use ordinary call or constructor inputs, either consecutive registers or a list. [Bound callables](calls.md#bound-functions) can suspend a native operation. The activation counts pending callbacks and the interpreter traces their saved state separately. There is no built-in dispatch opcode that can bypass property lookup or invoke a native address from an image. A pending service call keeps the caller live at that instruction while the next step is unpaid. After a guest getter returns the pending reply is traced separately, including when a fresh closure was returned. The caller destination is committed only when the operation terminates.

## Strict tail positions

For programs with strict nested functions, verification derives one two-byte return code per word and one argument-observation flag per function. Both tables use fallible bounded allocations. A zero code blocks skipping the continuation. A positive code names the result register plus one. Only a matching call outside a protected interval can use the [transfer contract](calls.md). Unconditional forward jumps can propagate a return code. No executable pointer or unverified table is loaded from an image.

## Iteration and linked Script bindings

FreshCells and NextCells require zero in A and an inclusive current-environment range B through C. The verifier checks the bounds against the owning function's cell count. The former clears the bindings. The latter preserves their previous values in independent cells. The instructions neither push operands nor alter the lexical parent. The enclosing control flow determines when to execute them.

BeginScript requires zero A and records a diagnostic ordinal in BC. DeclareName takes a declaration kind in A (0 variable, 1 mutable lexical, 2 immutable lexical). These operations and InitName are restricted to the entry body. All name instructions except BeginScript use a checked UTF-16 pool index in BC. InitName, StoreName and StoreLoose read A. LoadName and ProbeName write A. ProbeName tolerates absent names but still checks initialization. StoreLoose can create an implicit global. The verifier checks register reads and constant bounds independently of guest binding resolution. See [linked Scripts](scripts.md).

## Closure names

`Closure A, BC` produces a function with an empty name. `NamedClosure`, `GetterClosure` and `SetterClosure` read the UTF-16 name from A, check the dynamic type, and write the fresh function back to A. The latter two prepend `get ` or `set `. BC is a verified child function index. A missing input fails definite assignment, a non-string input produces a guest TypeError. The caller's live-in set retains the name across a pause before allocation. Disassembly shows both the destination and the name source. See [function metadata](calls.md#names-and-initializer-environments).

## Initialization and resumable operations

The dispatch loop debits each word before testing operands. A Number increment or decrement with no collection due reads the source directly and writes the result once. BigInt values and other operands keep their conversion and error paths. If a collection is due, both update operations enter the scheduled path even for Numbers.

NewObject, NewArray and Define with a verified literal key share a small initialization routine. Define checks the destination object, preserves the protected global boundary and uses the same descriptor operation as a computed field. A computed name or an unsupported target goes through ordinary property handling. A failed storage preflight can trace the input registers at the original word and retry once. The scheduled and pressure-triggered paths share a single collection point. The VM tests set an allocation budget one byte below the measured peak, then check the next PC, the number of collections and the surviving field value.

Resumable operators have their own Rust module in the VM crate. They can request an accessor, a conversion or more work on the current logical operation. The callback protocol distinguishes a method result from a setter result. See [callback arguments and results](calls.md#callback-arguments-and-results). These paths use the same verified register format and require no additional portable instructions.

## Enumeration instructions

Both instructions read B and write A. C must be zero. The [image feature](bytecode-files.md#wire-layout) is 262144. The verifier checks register bounds and definite assignment before dispatch.

* `Enumerate` boxes a primitive source or uses an existing object. It produces a cursor with private state. Null and undefined produce undefined.
* `NextKey` returns a string or undefined at exhaustion. A pending search resumes at the same word with its input live, without publishing a destination. Passing an ordinary object as a cursor fails the runtime brand check.

The compiler reserves a distinct register per nested traversal outside the temporary expression region, switch selectors and cleanup pairs. A strict comparison with undefined preserves the empty string as a valid key.

## Computed reference keys

`ReferenceKey A, B, C` reads the unconverted key in B and the receiver in C. It rejects a nullish receiver before invoking any key conversion. The result in A is a string or symbol used by the subsequent read and write. An observable getter or conversion method can suspend the instruction before A becomes visible. A may reuse the key register.

Computed compound assignments and updates use this word. Standalone reads, simple writes and computed definitions retain their own evaluation order. The image requires both the object and checked-key feature bits. The loader checks all three register indices, both source live ranges and the exact feature set. Symbol identities are created in the consumer realm and never serialized.
