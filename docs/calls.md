# Register calls and realm execution

A Script and its nested functions run in the same pure Rust register interpreter. Source compilation and [RVBC loading](bytecode-files.md) produce the same verified Program. Each Task owns its heap, register windows and receiver identities. Run `cargo calls` for integrated tests.

## Ownership and build scopes

| Module | Responsibility | First independent check |
| --- | --- | --- |
| syntax | Declarations, expressions, formal parameters, return boundaries and directive context | `cargo front` |
| ir | Function-local register regions, contiguous argument inputs and continuation destinations | `cargo ir` |
| bytecode | Function records, call inputs, per-function control flow and root maps | `cargo code` |
| image | Portable function table, bounded decoding and disassembly | `cargo image` |
| object and heap | Identity, captured bindings, callable metadata and graph edges | `cargo objects` and `cargo mem` |
| flow | Block-local facts, conditional branches and register liveness before verification | `cargo flow` |
| compiler | Static checks, parameter initialization, capture selection, call and return emission | `cargo lower` |
| vm | Activation lifetime, call entry, suspension, return and exceptional exit | `cargo vm-all` |
| intrinsics and engine | Built-in entry identifiers, realm ownership and embedding boundaries | `cargo builtins` and `cargo engine` |

Keep compiler and runtime independent. The verifier consumes register code with no source import. The VM receives immutable verified records, with no parser, test runner or CLI dependency. A built-in request must carry its realm, receiver, arguments, continuation, budget and live roots across the boundary. Do not add a VM dependency on the embedding application.

## Lowering and verification

The parser builds a node list per body with absolute source offsets. The compiler visits parents before children and shares literal pools within the unit. A closure instruction creates a fresh identity and keeps the current environment alive. A binding that might be accessed by a descendant becomes a traced cell. Each queued child receives only names used in its subtree.

For fixed arity the consecutive input window contains callee, original receiver and actual values. The verifier computes its exclusive end in a wider integer, checks every input and keeps arguments live across suspension. On entry, r0 holds the callable and r1 the receiver. Formal inputs start at r2 with missing values padded to undefined. Ordinary calls retain the actuals in the caller. A strict tail transfer retains a snapshot if the callee can observe the actuals. A destination may overlap an input. It changes only on return.

Resolve the reference before [evaluating the call](https://tc39.es/ecma262/2026/#sec-evaluatecall). A parenthesized member retains its receiver. A detached value loses it. Arguments run once in source order, including surplus values and observable failures. The callable or constructor check follows argument evaluation. Ordinary constructors have a prototype object with a constructor link. An explicit object result replaces the instance. A primitive result leaves the instance as the result. Arrows and methods cannot be constructed.

## Parameters and receiver

Ordinary functions and methods use [receiver binding](https://tc39.es/ecma262/2026/#sec-ordinarycallbindthis). A lexical receiver crosses nested arrows via an environment cell. A strict detached call sees undefined. A primitive accessor receives the original primitive. Strict code preserves it. Non-strict code observes one [Number or Boolean wrapper](intrinsics.md#numeric-and-boolean-wrappers), [BigInt wrapper](intrinsics.md#bigint-conversions-and-wrappers) or [String object](intrinsics.md#string-receivers-and-utf-16-operations) per invocation for those primitive types. A native constructor may suspend to invoke a guest conversion method. The reply goes back to the constructor before the outer expression resumes. Sloppy calls and the Script can share a global identity. Its property surface requires a future realm, so those operations stop with an unsupported result.

[Declaration instantiation](https://tc39.es/ecma262/2026/#sec-functiondeclarationinstantiation) handles hoisted ordinary functions, identifier formals, duplicate names where permitted, and a subset of default expressions. The first initializer ends the expected argument count. Reading a later uninitialized parameter raises ReferenceError. Captured lexical bindings distinguish uninitialized cells from initialized undefined values.

A used `arguments` binding receives the original actuals, including surplus values. Building the object can suspend after each index. In a non-strict function with simple formals, [mapped arguments](https://tc39.es/ecma262/2026/#sec-createmappedargumentsobject) alias the last occurrence of each supplied parameter. Deletion breaks that link. A captured binding and an escaped arguments object can outlive their invocation and still share the cell. Strict functions and functions with defaults use [independent values](https://tc39.es/ecma262/2026/#sec-createunmappedargumentsobject) and reject callee access. An arrow can capture an enclosing arguments binding.

## Suspension and collection

The VM pushes a caller record and swaps register banks. No native recursion or operand stack is involved. At most 1,024 callers may be suspended. The combined register payload must fit the frame budget. Activation metadata, scratch and unused capacity contribute to actual memory use outside that budget. Caller records keep an input PC, destination and operation. Each suspended caller uses its call-site live map. The active body uses the next unpaid PC. The collector also follows receivers, environments, arguments under construction, key snapshots and pending accessor results.

A task reads its verified entry descriptor once. One empty register allocation can survive a return, exception unwind or tail replacement. Nested returns keep the larger capacity. Each new activation still checks the entire live frame charge before reusing storage. The window starts with undefined values and receives the current inputs. The spare contains no live values, contributes no roots and cannot be shared across tasks. It holds space for at most one verified window of up to 256 slots plus allocator slack. The task releases it on drop.

A getter returns to the original destination. A setter result is discarded. Spread with getters first snapshots keys, then checks each descriptor at the time of its visit. It resumes with a rooted result and commits the data field once. A guest throw abandons the pending operation and follows [verified exceptional edges](control.md). Handler lookup in the suspended caller uses the original call site. Only an uncaught completion ends the task.

## Validation and open work

Tests cover overlapping destinations, invalid input windows, bad cell references and branches across bodies. Integrated tests pause before every instruction, repeat zero-fuel resumes and collect at each cut, including during accessor callbacks and escaped parameter aliases. CLI tests remove source files before loading and disassembling images. See the [differential checks](../tools/README.md).

[Variable-arity calls and rest bindings](arrays.md) use the same activation and return protocol with an explicit dense input list. Open work includes general iterables, destructuring, general parameter environments, classes and super, generators, async functions, direct eval, complete function metadata and built-in prototypes. There is no general host callback API or shared realm. Preserve the owner of each program's pools and function indices before linking Script units. For Test262 each harness and test must execute in one fresh realm as separate compilation units. Do not concatenate sources or substitute assertions.

## Verified tail transfers

The interpreter can replace a strict guest activation when a direct or list call returns its result unchanged. During verification a backward pass propagates return registers through forward-only jumps. It marks eligible call sites separately from return registers. A jump to a marked call still has work to do and cannot pass that mark to an earlier call. Dispatch reads one precomputed entry. A local protected interval, construction, host callback entry or remaining computation prevents transfer. The Script entry cannot transfer. These decisions are derived from the verified words and function metadata on every load. Images do not supply trusted execution hints. See [tail position calls](https://tc39.es/ecma262/2026/#sec-tail-position-calls).

A direct transfer reuses an existing register allocation when it fits. For an ordinary direct call with no previous argument snapshot, a callee that needs neither actual argument materialization nor a new lexical environment can immediately reuse the already charged space. Both routes reset the active receiver, function, pending operations and program counter. A captured environment, an observable arguments list or an outstanding snapshot still requires the general transfer path. Overlapping arguments move before unused slots are cleared. A larger body or spread call prepares a replacement before committing it. All fallible validation and environment allocation precede the transfer, so a retry still sees the original input. Each executed call remains metered. A transferred activation no longer dispatches the skipped jump and return instructions. Normal returns, guest exceptions and suspended callbacks all use the retained caller continuation.

An activation that reads arguments or rest parameters needs the full supplied argument sequence. Keep a charged snapshot of direct arguments or a rooted list handle, replacing the previous snapshot on each transfer. A constructor also retains its original receiver across any subsequent tail transfers for the primitive-result case. Collection traces these roots even when the original activation was discarded. Source compilation and image loading both produce a verified register program.

Use `cargo tails` to exercise deep mutual recursion, conditional returns, protected calls, finalizers, captured variables, argument lists, getters, constructor fallback and forced collection between paid instructions. Storage and fuel limits are distinct. A constant call depth does not imply that long-running programs complete within a single slice.

## Direct inputs and legacy caller behavior

The [register lowering rules](flow.md) apply to ordinary calls and strict transfers. Run `cargo registers` to exercise overwritten parameters, duplicate formals, mapped arguments, captured values, update semantics and collection at each cut.

The engine installs restricted accessors on the function prototype under [CreateIntrinsics](https://tc39.es/ecma262/2026/#sec-createintrinsics) and [AddRestrictedFunctionProperties](https://tc39.es/ecma262/2026/#sec-addrestrictedfunctionproperties). A caller-chain extension is outside the current scope. There is no synthesized caller, no forced undefined value for these inputs and no access to an activation from another realm. This is distinct from accessing a property on the arguments object itself. Revisit extension support only as an explicit host policy with an independent isolation review.

## Forwarding a call

The standard [call](https://tc39.es/ecma262/2026/#sec-function.prototype.call) and [apply](https://tc39.es/ecma262/2026/#sec-function.prototype.apply) methods resolve through the ordinary function prototype. Their names have no special meaning to the compiler. A detached method, an inherited property, a user replacement and deletion all follow ordinary property lookup.

A native step checks callability before reading an argument list. For call, it advances a view over the actual arguments. For apply, null and undefined mean an empty list. Otherwise the receiver of the indexed reads must be an object. Read length once, complete any observable numeric conversion, then read each index in increasing order into a private list. This allows inherited entries, holes and getters that change later inputs. No iterator is consulted. A failed read abandons the route before entry to the target.

The interpreter keeps the target, receiver and input location at the caller's depth. Forwarding along the same call replaces the pending route. An accessor can suspend a native step, keep its route rooted and open a separate route before entering guest code. Every resumption consumes fuel. Roots include pending receivers, lists and the state needed to resume a getter. Ordinary calls and verified strict tail transfers use the same register ABI. Only functions that observe the argument sequence need a retained snapshot or list view. Prepare the destination and environment before committing the transfer.

Run `cargo forwarding` for nested calls, conversions, descriptors, exceptions, interruption, forced collection and tail transfers. The depth checks exercise up to 3,000 transfers with a 4 KiB register-window budget. This budget excludes the managed heap.

## Resolving a callable

Each callable has one target kind, a guest closure, a native method or a bound record. Ordinary entry and forwarded entry each perform one checked heap lookup for the target. The collector traces the captured environment for a guest target, while a native target stores only the local method code. Non-callable objects still have their ordinary identity. Foreign and reclaimed handles fail validation before use.

The heap has a separate initial data field operation for new function metadata. It checks value ownership and rejects duplicate fields. It cannot replace an alias or accessor or overwrite an array's virtual length. The general descriptor operation remains available for observable changes by the Script. The initial operation still uses the regular field storage, allocation limits and field accounting.

## Names and initializer environments

[Name inference](https://tc39.es/ecma262/2026/#sec-setfunctionname) for ordinary functions and arrows covers identifier bindings, simple assignments, parameter defaults and [object literal definitions](https://tc39.es/ecma262/2026/#sec-object-initializer-runtime-semantics-propertydefinitionevaluation). Explicit names take precedence. Computed keys are evaluated once, including getter and setter names. The special prototype setter in a literal does not supply an inferred name. A symbol description supplies a bracketed name. A symbol without a description supplies the empty name. Private names remain open.

An inferred name is an own configurable, non-writable, non-enumerable property. A named function expression also has an immutable inner binding that can escape through nested functions. [Parameter initializers](https://tc39.es/ecma262/2026/#sec-functiondeclarationinstantiation) can create closures over live formal cells, the original arguments binding, the receiver and outer names. A later formal is uninitialized until its turn. A body declaration with the same spelling cannot redirect a closure created during initialization. Run `cargo function-names` for interruption and collection checks.

Guest functions have their own descriptors, including length and name and, for constructors, the prototype. Fixed property keys borrow immutable UTF-16 slices. Each record allocates its own field array. Deleting a borrowed key reclaims its descriptor only. Re-adding a dynamic key accounts for its owned code units. The collector traces prototype cycles and dynamic names through the usual heap edges.

## Simple local return values

The compiler examines function declarations in an isolated Script or a local scope. An eligible declaration has simple parameters and a single return statement. All uses must be direct calls without spread, and the binding must remain private and unchanged. Top-level declarations shared between Scripts are excluded.

A return of a formal parameter can borrow the corresponding argument. With duplicate names the final position wins. A small unary or binary expression over formals and supported literals can reuse the two call-header registers. The compiler checks the expression tree against both the scratch space and a seven-node limit. Ordinary register operations still perform conversions and can throw. A free identifier can use a delayed binding read only in an eligible strict local scope. All argument expressions still run from left to right. A selected argument keeps its original value and a missing argument yields undefined. Free reads occur after the last argument. Shadowing, captures of the helper, constructors, aliasing, defaults, rest parameters and observable use of the helper object keep ordinary calls. Function bodies still undergo static validation. Run `cargo projections` for both paths and a bounded tail recursion check.

## Bound functions

`cargo rv "function add(a,b){return this.x+a+b}add.bind({x:38},1)(3)"` returns `42`.

[Binding](https://tc39.es/ecma262/2026/#sec-function.prototype.bind) checks callability and [captures the target prototype](https://tc39.es/ecma262/2026/#sec-boundfunctioncreate) before any observable metadata reads. A traced record holds the target, receiver and leading arguments. Only an own length participates. Positive numeric lengths are truncated before subtracting the prefix count, with a lower bound of zero. Name lookup follows inheritance and preserves UTF-16 code units. The new length and name are configurable, non-writable and non-enumerable. A newly bound function has no own prototype property.

[Call and construction](https://tc39.es/ecma262/2026/#sec-bound-function-exotic-objects) redirect at the original register instruction. Each wrapper consumes fuel. A route can reuse the caller inputs or a private prefix if either sequence is empty. Otherwise it joins arguments in order, one element per paid step. Calls use the innermost saved receiver. Construction ignores saved receivers and follows the actual target's construction rules. An ordinary guest constructor uses its current prototype and falls back to the new instance when it returns a primitive. An [ordinary instance test](https://tc39.es/ecma262/2026/#sec-ordinaryhasinstance) unwraps one target per step. The same route supports `ArrayBuffer.slice` species construction, including bound guest constructors. Classes and explicit alternate new targets remain open.

A bound call or a built-in that can suspend may interrupt a getter, setter or conversion step. The interrupted operation retains its key list, conversion state, pending result and outer route. Normal completion restores that state before delivering the result. Unwinding discards the interrupted routes for that activation. Pending routed callbacks and guest callers each have a separate limit of 1,024. The interpreter uses no recursive dispatch.

Run `cargo bound` for ordinary and stepped calls with collection between instructions, `cargo tails` for strict transfers and `cargo mem` for allocation failures and tracing. The [test guide](../tools/README.md) describes differential checks.

## Callback arguments and results

A suspended operation keeps the callback arguments and the use of its result separate. A getter or primitive conversion calls without arguments. A setter passes the assigned value and discards the return. A transformation such as a root [toJSON call](intrinsics.md#bigint-conversions-and-wrappers) passes a key and consumes the return. An [array visitor](arrays.md#visiting-array-elements) passes the value, index and receiver together. The caller inspects the predicate result or ignores the completion for forEach. A reduction prepends the accumulator and uses undefined as the callback receiver. This leaves four live argument slots in either form. A bound function can still supply its own receiver and leading arguments. The invocation record carries this choice through ordinary, bound and built-in calls. A resumed operation consumes its saved result before starting the next conversion.

Only built-ins that can complete in a single step may take the direct native callback path. Other built-ins use the same suspended operation record as bound calls. For example, converting an element in [an array join](arrays.md#array-string-conversion) can invoke another join through the element's string conversion method. Both operations retain their own receiver, index and conversion state. Cycling back to a receiver in a suspended traversal contributes empty text. An abandoned heap record left after an exception has no effect on later calls.

## Sharing an empty lexical environment

An invocation that needs a parent and has no captured local cells can share the active environment if it consists of a single immutable link to that exact parent. Parent identity includes the heap and handle generation. Changing the parent or introducing any local cell requires a separate environment. Ordinary calls, forwarded calls and tail calls use the same rule.

The link still occupies one lexical level. A closure keeps it alive through the usual traced edge. This preserves the depth of outer reads and writes even when a caller has returned. Receivers, return destinations and argument registers stay with the invocation. Run `cargo tails` to check distinct captures, shared writes, call forwarding and equal managed allocation counts at depths 16 and 10,000.
