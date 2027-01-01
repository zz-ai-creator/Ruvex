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

[Declaration instantiation](https://tc39.es/ecma262/2026/#sec-functiondeclarationinstantiation) handles hoisted ordinary functions, identifier and pattern formals, duplicate names where permitted, and a subset of default expressions. References bound by formal names in a child function do not force the parent to allocate cells for those names. The check includes nested closures and preserves references from sibling functions. Declarations confined to the body cannot hide an outer name used in an initializer. The first initializer ends the expected argument count. Reading a later uninitialized parameter raises ReferenceError. Captured lexical bindings distinguish uninitialized cells from initialized undefined values.

A used `arguments` binding receives the original actuals, including surplus values. Building the object can suspend after each index. In a non-strict function with simple formals, [mapped arguments](https://tc39.es/ecma262/2026/#sec-createmappedargumentsobject) alias the last occurrence of each supplied parameter. Deletion breaks that link. A captured binding and an escaped arguments object can outlive their invocation and still share the cell. Strict functions and functions with defaults, destructuring or rest use [independent values](https://tc39.es/ecma262/2026/#sec-createunmappedargumentsobject) and reject callee access. An arrow can capture an enclosing arguments binding.

## Reflective calls

[Reflect.apply](https://tc39.es/ecma262/2026/#sec-reflect.apply) accepts a callable, a receiver and an array-like object. [Reflect.construct](https://tc39.es/ecma262/2026/#sec-reflect.construct) accepts a constructor, an array-like object and an optional constructor to use as `new.target`. Both validate the targets before collecting arguments. Supplying `undefined` explicitly as the third argument to `Reflect.construct` throws a TypeError.

```js
function Point(x, y) { this.sum = x + y }
function Marker() {}
const p = Reflect.construct(Point, { 0: 40, 1: 2, length: 2 }, Marker)
p instanceof Marker && p.sum // 42
```

The caller keeps the collected arguments and construction target live across suspension. A bound constructor replaces its own identity with its target when unwrapped. A distinct target survives derived calls and determines the prototype of the new instance. Returning a primitive from a base constructor preserves the instance even when the reflective call occurs in tail position.

Run `cargo reflect-calls` to compare continuous execution with one instruction per resume and collection between steps.

## Parameter patterns

Ordinary declarations, function expressions, arrows, methods and setters accept nested array and object patterns. For example, `cargo rv "function f([x],{y=x+2}={}){return y}f([40])"` returns `42`. A pattern counts as one formal even when it binds several names. Defaults inside a pattern do not shorten the function length. A default on the entire parameter or a rest parameter ends the count.

Bindings become available in source order. Computed keys and default expressions run before body declarations. A failed initialization skips the body and follows the same [iterator cleanup](control.md#binding-patterns) rules as a declaration. Closures can capture a binding before its initialization but reading it too soon throws.

Each consumed argument releases one input register. When a pattern needs more slots, the compiler shifts later arguments up by the largest excess of bound names over consumed arguments. The move runs from high to low so it preserves overlapping inputs. Rest parameters read the original argument list. The frame still has a hard limit of 256 registers, including temporaries.

Run `cargo patterns` for direct calls, resumption with collection, overlapping input ranges and invalid parameter lists.

## Base classes

The compiler implements [class definitions](https://tc39.es/ecma262/2026/#sec-runtime-semantics-classdefinitionevaluation) for base classes. A declaration introduces a mutable lexical binding. Inside a named definition, methods capture a separate immutable name. The name is uninitialized while computed keys run. When captured, it has a fresh cell on each evaluation. An anonymous definition can infer a display name from a binding or object property without creating an inner lexical binding.

```js
class Counter {
    constructor(value) { this.value = value }
    get next() { return this.value + 1 }
    static initial() { return new Counter(41) }
}
let Saved = Counter
Counter = null
Saved.initial().next
```

The result is `42`. The constructor and methods run in strict mode. An omitted constructor receives an empty body. Both direct and forwarded calls reject class constructors before executing their bodies. Construction supports ordinary arguments, spread and bound arguments. Constructor objects own a non-writable prototype property. The prototype retains a writable constructor link. Instance and static methods, getters and setters are configurable and non-enumerable. Literal and computed keys support strings, numeric names and symbols.

### Auto-accessors

Ruvex supports the proposed `accessor` modifier on public and private
class fields, including static fields. A public instance accessor installs
a getter and setter on the prototype. Each instance stores its own value
in a private slot. A computed name is evaluated once per class definition.
A line break after `accessor` starts a separate class element.

```js
class Meter {
    accessor value = 40
}
const meter = new Meter()
meter.value += 2
meter.value
```

This returns `42`. Calling the getter on an object without the matching
private slot throws a TypeError. Decorator expressions remain unsupported.

## Derived classes

A [heritage clause](https://tc39.es/ecma262/2026/#sec-runtime-semantics-classdefinitionevaluation) selects the constructor's parent and the instance prototype's parent. The superclass must be a constructor or null. Its prototype must be an object or null. Evaluation checks constructibility before reading the prototype and finishes the lookup before evaluating computed member names.

```js
class Base {
    constructor(n) { this.value = n }
}
class Child extends Base {
    constructor(n) {
        const read = () => this.value
        super(n + 1)
        this.read = read
    }
}
new Child(41).read()
```

This returns `42`. A [super call](https://tc39.es/ecma262/2026/#sec-super-keyword) resolves the active constructor's parent before evaluating arguments. It forwards the original `new.target` for allocation. Only a successful construction binds `this`. Reading it earlier or binding it twice raises a reference error. A second call still runs its parent's side effects first. An omitted derived constructor forwards the actual arguments directly, independent of array iteration.

A direct call to an implicit derived constructor can reuse the caller's arguments. The VM checks the complete forwarding sequence, the absence of formal parameters and the current superclass. For an ordinary guest base it copies the base identity into the callee register and keeps the original construction target. The shortcut covers a single inheritance link. Explicit bodies, bound targets and built-ins retain the ordinary instruction sequence.

An explicit object return replaces the instance. Returning `undefined` or reaching the end requires an initialized receiver. Any other primitive return raises a type error in the caller after cleanup. A constructor in a class extending null can return an object explicitly.

Ordinary calls observe `undefined` as `new.target`. Arrows capture the enclosing function's target and receiver independently. A nested non-arrow function establishes its own context. Script-level `new.target` and `super()` outside a derived constructor or its arrows are rejected.

### Super properties

A [super property](https://tc39.es/ecma262/2026/#sec-super-keyword) combines the current prototype of a method's home object with the receiver of the current call. The home object is the class constructor for a static method, the class prototype for an instance method or constructor, and the object under construction for a method in an object literal.

```js
class Base {
    get value() { return this.n }
}
class Child extends Base {
    read() { return () => super.value }
}
let read = Child.prototype.read.call({n: 42})
read()
```

This returns `42`. The arrow keeps the receiver and home object alive after the method returns. Replacing the prototype of `Child.prototype` before calling the arrow changes where the lookup starts. A nested ordinary function introduces a new receiver and cannot inherit a super reference.

Methods that need a home object capture a fresh cell when created. Other closures can share the same surrounding bindings. A computed access checks the receiver before evaluating its key expression and reads the prototype after that expression. A compound assignment holds the resolved base, receiver and converted key through the read, arithmetic and write. An inherited setter receives the actual receiver. A writable inherited data property leads to an own property check on the receiver. A failed write throws in strict code. Deleting a super reference raises a reference error.

## Public fields and static blocks

The compiler evaluates computed names once, in source order across methods and fields. A fresh set of cells holds those keys for each evaluation of the class. After installing the methods and binding the inner class name, the interpreter makes the instance initializer available and runs static fields and blocks in source order. A static field can construct an instance even if the instance fields occur later in the definition.

```js
class Counter {
    static initial = new Counter()
    static { this.initial.value += 2 }
    value = 40
}
Counter.initial.value
```

The result is `42`. Each static block has a separate declaration scope. Its receiver is the class, and its arrows can capture that receiver. Computed names use the surrounding context. Instance initializers run on the new receiver before a base constructor evaluates its parameter defaults. A derived constructor runs its initializers after `super()` binds the receiver, including when the parent returns a replacement object.

The compiler emits ordinary register code for both initializer bodies. Defining a public field creates a writable, enumerable and configurable own property, bypassing inherited setters. An omitted initializer supplies `undefined`. A failed definition or a thrown initializer interrupts the remaining steps. Initializers can suspend at normal instruction boundaries and retain the same resource limits as other calls.

## Private elements

Class bodies can declare instance and static private fields, methods and accessor pairs. Each class evaluation creates fresh names. A nested class can use an enclosing name or shadow it with its own declaration. Methods and accessors are installed before the first field initializer on each side. Fields become visible one at a time in declaration order.

```js
class Counter {
  #value = this.#start();
  #start() { return 41 }
  static has(value) { return #value in value }
  increment() { return ++this.#value }
}
let counter = Object.freeze(new Counter());
Counter.has(counter) && counter.increment();
```

This returns `42`. Private storage is separate from ordinary properties and public symbols. A brand check uses the exact receiver, without following prototype links. An unrelated object fails the check. A primitive on the right of `in` throws a TypeError. Private reads and writes on a receiver without the element also throw. The heap traces keys, stored values and accessors through the receiver. Freezing the surface does not freeze a private field. [The default host operation](https://tc39.es/ecma262/2026/multipage/abstract-operations.html#sec-hostensurecanaddprivateelement) also allows private initialization on an ordinary object that is already non-extensible.

Generator methods follow the [synchronous generator protocol](#synchronous-generators). Async methods use the [async function protocol](#async-functions). A class containing an unsupported element fails compilation. Subclassing built-ins depends on the supported constructor and method algorithms. Proxy construction and arbitrary custom new targets remain outside this subset.

## Suspension and collection

A direct guest call reserves the full register window, copies the callee, receiver and supplied formal inputs, then fills the remaining slots with `undefined`. This order avoids writing the input range twice. Actuals remain in the caller for argument objects. A tail transfer that needs a larger window uses the same initialization order.

The VM pushes a caller record and swaps register banks. No native recursion or operand stack is involved. At most 1,024 callers may be suspended. By default an attempt to exceed this depth fails with `StorageError::Limit`. The Test262 host opts into `set_catchable_call_depth(true)` to raise a guest `RangeError` at that same boundary for ordinary calls, forwarded calls and generator resumes. This setting does not convert register or heap exhaustion into guest exceptions. The combined register payload must fit the frame budget. Activation metadata, scratch and unused capacity contribute to actual memory use outside that budget. Caller records keep an input PC, destination and operation. Each suspended caller uses its call-site live map. The active body uses the next unpaid PC. The collector also follows receivers, environments, arguments under construction, key snapshots and pending accessor results.

A task reads its verified entry descriptor once. A return, exception unwind or tail replacement can retain two empty register allocations per task. One accommodates a full verified window of up to 256 slots plus allocator slack. The other retains at most 32 slots to avoid repeated allocation on nested calls. A request that fits the small allocation consumes it first. Each new activation still checks the entire live frame charge before reusing storage. The window starts with undefined values and receives the current inputs. Neither allocation contains live values, contributes roots or crosses task boundaries. Both are released when the task is dropped.

A getter returns to the original destination. A setter result is discarded. Spread with getters first snapshots keys, then checks each descriptor at the time of its visit. It resumes with a rooted result and commits the data field once. A guest throw abandons the pending operation and follows [verified exceptional edges](control.md). Handler lookup in the suspended caller uses the original call site. Only an uncaught completion ends the task.

## Validation and open work

Tests cover overlapping destinations, invalid input windows, bad cell references and branches across bodies. Integrated tests pause before every instruction, repeat zero-fuel resumes and collect at each cut, including during accessor callbacks and escaped parameter aliases. CLI tests remove source files before loading and disassembling images. See the [differential checks](../tools/README.md).

[Variable-arity calls and rest bindings](arrays.md) use the same activation and return protocol with an explicit dense input list. Open work includes general iterables, general parameter environments, dynamic async function construction, direct eval, complete function metadata and built-in prototypes. There is no general host callback API or shared realm. Preserve the owner of each program's pools and function indices before linking Script units. For Test262 each harness and test must execute in one fresh realm as separate compilation units. Do not concatenate sources or substitute assertions.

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

## Synchronous generators

A `function*` declaration, expression or generator method creates a callable without construction semantics. Parameter initialization runs during the original call. The body starts on the first `next()`. Each iterator owns a continuation with its register window, environment, receiver and resume position. Only live values keep heap objects reachable across suspension. An executing continuation has a separate root until it suspends, returns or unwinds. A nested attempt to enter the same running iterator throws a TypeError.

`yield` delivers an iterator result. A later `next(value)` supplies the value of that expression. The compiler routes `throw` and `return` through exception and cleanup paths so that a `finally` block can itself suspend before completing the original transfer. Delegation with `yield*` captures the delegate's next method once, forwards abrupt inputs and preserves the identity of nonterminal iterator results. See [generator evaluation](https://tc39.es/ecma262/2026/multipage/ecmascript-language-functions-and-classes.html#sec-generator-function-definitions-runtime-semantics-evaluation) and [GeneratorResume](https://tc39.es/ecma262/2026/multipage/control-abstraction-objects.html#sec-generatorresume).

After completion, `next()` reports done, `return(x)` completes with x and `throw(x)` throws x. Fuel exhaustion can pause a task independently of any language-level yield. The portable program stores instructions and static metadata only. Dynamic generator constructors use the same suspension machinery as statically declared generators.

## Bound functions

`cargo rv "function add(a,b){return this.x+a+b}add.bind({x:38},1)(3)"` returns `42`.

[Binding](https://tc39.es/ecma262/2026/#sec-function.prototype.bind) checks callability and [captures the target prototype](https://tc39.es/ecma262/2026/#sec-boundfunctioncreate) before any observable metadata reads. A traced record holds the target, receiver and leading arguments. Only an own length participates. Positive numeric lengths are truncated before subtracting the prefix count, with a lower bound of zero. Name lookup follows inheritance and preserves UTF-16 code units. The new length and name are configurable, non-writable and non-enumerable. A newly bound function has no own prototype property.

[Call and construction](https://tc39.es/ecma262/2026/#sec-bound-function-exotic-objects) redirect at the original register instruction. Each wrapper consumes fuel. A route can reuse the caller inputs or a private prefix if either sequence is empty. Otherwise it joins arguments in order, one element per paid step. Calls use the innermost saved receiver. Construction ignores saved receivers and follows the actual target's construction rules. An ordinary guest constructor uses its current prototype and falls back to the new instance when it returns a primitive. An [ordinary instance test](https://tc39.es/ecma262/2026/#sec-ordinaryhasinstance) unwraps one target per step. The same route supports `ArrayBuffer.slice` species construction, including bound guest constructors. Explicit alternate new targets remain open.

A bound call or a built-in that can suspend may interrupt a getter, setter or conversion step. The interrupted operation retains its key list, conversion state, pending result and outer route. Normal completion restores that state before delivering the result. Unwinding discards the interrupted routes for that activation. Pending routed callbacks and guest callers each have a separate limit of 1,024. The interpreter uses no recursive dispatch.

Run `cargo bound` for ordinary and stepped calls with collection between instructions, `cargo tails` for strict transfers and `cargo mem` for allocation failures and tracing. The [test guide](../tools/README.md) describes differential checks.

## Callback arguments and results

A suspended operation keeps the callback arguments and the use of its result separate. A getter or primitive conversion calls without arguments. A setter passes the assigned value and discards the return. A transformation such as a root [toJSON call](intrinsics.md#bigint-conversions-and-wrappers) passes a key and consumes the return. An [array visitor](arrays.md#visiting-array-elements) passes the value, index and receiver together. The caller inspects the predicate result or ignores the completion for forEach. A reduction prepends the accumulator and uses undefined as the callback receiver. This leaves four live argument slots in either form. A bound function can still supply its own receiver and leading arguments. The invocation record carries this choice through ordinary, bound and built-in calls. A resumed operation consumes its saved result before starting the next conversion.

Only built-ins that can complete in a single step may take the direct native callback path. Other built-ins use the same suspended operation record as bound calls. For example, converting an element in [an array join](arrays.md#array-string-conversion) can invoke another join through the element's string conversion method. Both operations retain their own receiver, index and conversion state. Cycling back to a receiver in a suspended traversal contributes empty text. An abandoned heap record left after an exception has no effect on later calls.

## Sharing an empty lexical environment

An invocation that needs a parent and has no captured local cells can share the active environment if it consists of a single immutable link to that exact parent. Parent identity includes the heap and handle generation. Changing the parent or introducing any local cell requires a separate environment. Ordinary calls, forwarded calls and tail calls use the same rule.

A parent environment can also point weakly to a previously allocated empty child. A sibling call can reuse that child while the handle remains valid. Collection traces the link from child to parent and ignores the hint in the opposite direction. Once collection frees the child, the next call checks its generation and allocates a new link. Renewing a lexical environment starts with an empty hint.

The link still occupies one lexical level. A closure keeps it alive through the usual traced edge. This preserves the depth of outer reads and writes even when a caller has returned. Receivers, return destinations and argument registers stay with the invocation. Run `cargo tails` to check distinct captures, shared writes, call forwarding and equal managed allocation counts at depths 16 and 10,000.

## Class key storage

Small classes store captured keys directly in lexical cells. When the combined keys and class bindings would exceed the frame's cell range, the compiler groups each affected class's keys in a fresh internal array. Each class evaluation owns its own array. Private names are created before computed members. Methods and computed keys fill their slots in declaration order, using own data properties. No user getter or setter participates in the storage operation. References resolve the nearest class and use its captured cell and index. The existing bytecode operations for array creation, definition and access keep the register and cell operands at eight bits. The frame limit for ordinary lexical cells and the source and heap budgets still apply.

## Function source

[Function.prototype.toString](https://tc39.es/ecma262/2026/#sec-function.prototype.tostring) returns the original grammar production for a source-backed function. An arrow ends at the last token of its body. Methods include the accessor or generator prefix and exclude a surrounding static modifier. An explicit or implicit class constructor represents the full class. Neither name inference nor subsequent property writes change the spelling.

The compiler merges overlapping byte ranges in source order within each Script. Nested closures share text. The VM reads an immutable range by function index and allocates the resulting UTF-16 string against the task heap budget. Built-ins keep their initial name alive even if the guest deletes the name property. Bound functions, callable proxies including revoked ones, and functions whose source was [omitted](bytecode-files.md#function-text-metadata) return a native function representation. Reflection bypasses observable property reads and never unwraps a proxy. A non-callable receiver throws TypeError.

Run `cargo function-text` to compare continuous and interrupted execution with forced collection.


## Async functions

Async declarations, expressions, arrows and methods return a fresh Promise. The call creates the Promise before evaluating parameters. A guest exception in the parameter prologue or body rejects that Promise. Storage failure and fuel exhaustion remain host outcomes.

The VM starts the body synchronously. At an `await` it saves live registers, the lexical environment, receiver and resume position using the verified suspension machinery. The suspended owner stays private. Fulfillment supplies the result register and rejection follows the ordinary throw path, including active catch and finally regions. The await operation uses the intrinsic Promise constructor and attaches reactions directly. It does not call a guest replacement for `Promise.prototype.then` on a same-constructor Promise.

The task drains its FIFO at the outer Script return, preserving the original completion register. A fuel pause leaves the active reaction rooted. Pending promises without queued reactions do not keep dispatch running. Dynamically compiled async functions use this queue as well. Top-level await remains separate work.

## Async generators

An async generator call initializes parameters and creates a private register
activation. The returned iterator owns a FIFO of requests. Each call to
`next`, `throw` or `return` creates a separate promise, including calls made
while the body is running or waiting. Only the head drives the activation.
The collector follows the iterator, request arguments and pending reactions
through managed references. Completed requests leave the queue before the
next request runs.

An internal await resumes the current request. A plain yield awaits its
operand before publishing an iterator result. With `yield*`, an asynchronous
delegate supplies the value directly, while a synchronous delegate goes
through the same value adaptation as [asynchronous iteration](control.md#asynchronous-value-iteration).
An explicit return expression is awaited before the enclosing cleanup runs.
The portable image contains the function flags and instructions. Queue nodes,
pending promises and active frames remain task-local.

The shared async iterator prototype supplies `Symbol.asyncIterator` and
`Symbol.asyncDispose`. Disposal looks up `return` on the receiver, awaits
its result when present and fulfills with undefined. A lookup or invocation
failure rejects the disposal promise. This hook is independent of syntax
support for resource declarations.

### Dynamic constructor continuations

After argument conversion and successful compilation, a derived constructor
keeps the new function in a traced continuation slot. Its code is installed
before looking up the new target's prototype. A getter may invoke another
constructor, throw or suspend without repeating compilation. A throwing
getter discards the unpublished function. Installed code remains charged to
the task until destruction.

Non-strict functions inherit the restricted accessors on
`Function.prototype`. Reading `caller` throws even for ordinary non-strict
functions. Legacy tests that assume a non-throwing read remain recorded
as mismatches in the full inventory.
