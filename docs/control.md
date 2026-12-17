# Register control flow and exception recovery

The implementation targets [conditional statements](https://tc39.es/ecma262/2026/#sec-if-statement), [switch selection](https://tc39.es/ecma262/2026/#sec-switch-statement), [throw](https://tc39.es/ecma262/2026/#sec-throw-statement) and [try](https://tc39.es/ecma262/2026/#sec-try-statement) within the current Script subset.

## Lowering

The front end emits a bounded list of statement events per body. The compiler lowers them into explicit register reads, writes and branches. No operand stack or runtime handler stack is needed. Each conditional initializes its completion to undefined before testing the condition in a temporary. Empty statements and declarations preserve the current statement list completion.

A switch evaluates its input once outside the case scope and saves it in a dedicated register. A selector mismatch transfers to the next test. A matching body can fall through directly to the next body without evaluating its selector. A missed search transfers to the default body only after all relevant tests have run. This includes a middle default followed by additional tests. The selector comparisons use strict equality. Lexical bindings in this shared scope use cells because a direct transfer may bypass an initializer. A binding that has not been initialized must still throw on access. An unlabelled break exits the nearest enclosing switch or loop. An unlabelled continue crosses a nested switch to the enclosing loop.

A catch can omit its binding or bind a single identifier. A closure can capture the caught value. For try with both catch and finally, the inner region covers the try block, and the outer region includes the catch path. The compiler emits each cleanup once. It reserves two registers per active cleanup, one payload and one internal tag.

When no return, break or continue crosses a cleanup, the two reachable tags only distinguish normal completion and rethrow. Test the tag even when the payload is false, null or undefined. A cleanup that itself exits abruptly still replaces the pending completion. The [flow pass](flow.md) keeps handler inputs live across a failing instruction even when a successful instruction would overwrite one of them.

| Register tag | Action after normal completion of finally |
| --- | --- |
| undefined | Restore the previous normal completion |
| false | Return the saved value, passing through enclosing cleanup if needed |
| true | Rethrow the payload at this site |
| null | Restore the break completion and transfer through intermediate cleanups to the selected exit |
| Number zero | Continue through intermediate cleanups to the next iteration |

A new abrupt completion inside finally replaces its pending completion. A break from a switch nested within try stays inside that try. Cleanup runs when the try is left. The compiler uses a distinct payload register so user values equal to a tag remain unambiguous.

## Validation, interruption and collection

A guard at word g with positive signed displacement d protects [g + 1, g + 1 + d). The exclusive end is its handler entry. Intervals must be disjoint or strictly nested within one verified body. Handler lookup is derived from validated words. Programs without guards allocate no handler lookup entries. Otherwise the side table uses one u32 per word. [RVBC](bytecode-files.md) contains no serialized handler table.

For a protected instruction the verifier merges the pre-instruction set of defined registers plus the exception destination into the handler. A failed write cannot initialize its ordinary destination. Backward liveness preserves the old value of a destination that a handler reads, excluding the exception register overwritten by the transfer. The same analysis applies to suspended calls.

A thrown value and active callback state are separate roots. On a guest exception the interrupted operation is abandoned. Each discarded caller boundary or transfer to a handler consumes one additional unit of fuel. Unwinding pauses before an unpaid step and resumes at the throwing word or suspended call site without repeating its effects. A caught VM error uses the original realm prototype even if guest code has overwritten its global constructor. Allocation failure, exhausted storage, unsupported operations and other host failures bypass guest cleanup. Zero fuel pauses an unfinished task.

At an uncaught completion the task distinguishes a known error category, another object and a borrowed primitive payload. The one-shot API returns the category or an uncaught error. Inspecting the terminal task costs no fuel. Task collection retains an uncaught managed payload while it is observable.

## Iteration and closure lifetime

While tests precede the body. Do-while tests follow it. Classic for accepts an optional initializer, test and update, with comma expressions evaluated left to right. Continue in a for loop enters the per-iteration transition before the update. In the other forms it reaches the condition. The compiler tracks the relevant cleanup depth for each target. A nested switch does not consume a continue.

[ForBodyEvaluation](https://tc39.es/ecma262/2026/#sec-forbodyevaluation) makes a new binding before the first test and again before each update when the initializer declares captured mutable lexical names. NextCells copies only that range. FreshCells instead clears the captured block range before re-entering its body. Both operations retain the same lexical parent. Cells outside the range become shared lazily so writes through earlier closures stay visible. The heap checks storage before promotion and the collector traces both directories and shared cells. The ordinary register-only counter loop requires no environment allocation. A back edge remains a paid instruction even with an empty body.

## Ordinary prototype testing

The current [ordinary instance test](https://tc39.es/ecma262/2026/#sec-ordinaryhasinstance) validates the callable target before returning false for a primitive left operand. For objects it reads the current prototype, resumes a guest getter exactly once if required, rejects non-object prototypes and compares identities along the prototype chain. [Bound functions](calls.md#bound-functions) delegate to the target before the ordinary prototype test. A custom `Symbol.hasInstance` method receives the left value and its result is converted to Boolean. Proxy handling and recursive custom hooks through bound targets remain open.

## Focused checks and limits

Use `cargo front`, `cargo lower`, `cargo code`, `cargo image` and `cargo control` for isolated checks. The integration test compares direct execution to one-unit resumption with tracing between steps, including nested cleanups and accessor failures. The [evaluation tools](../tools/README.md) independently compare script outcomes with an external process.

Labels, catch patterns, for-of, destructuring in loop heads, complete error constructors and messages, cancellation within long primitive work and unrestricted dynamic environments remain open. Direct branches use signed 16-bit displacements. Excessive spans, scope counts and register requirements must fail explicitly. No general Script conformance or performance claim follows from these checks.

## Property enumeration

A [for-in statement](https://tc39.es/ecma262/2026/#sec-for-in-and-for-of-statements) can bind one name with var, let or const or assign to a name or property. The source runs once. Its lexical header remains uninitialized until the first key arrives. Each subsequent body receives a fresh lexical binding when the name is captured. A var uses one binding across iterations. The receiver and index of a property target are evaluated for each delivered key. A null or undefined source skips the body.

The [iterator](https://tc39.es/ecma262/2026/#sec-for-in-iterator-objects) snapshots names for one object at a time and checks current descriptors before yielding keys. A deleted property can expose an inherited key. A present but non-enumerable property hides that key. Enumeration never calls the getter for an ordinary property. Each snapshot entry and each group of up to 16 comparisons with names from earlier levels consumes another step. Descriptor lookup and copying one long name can still take synchronous work. Deep chains with many names can require quadratic comparisons.

A Script containing an enumeration may expose its top-level names through an alias of the global receiver. Such units use the linked Script binding path. [Global instantiation](https://tc39.es/ecma262/2026/#sec-globaldeclarationinstantiation) preserves the order of the last function declarations followed by the first declarations of other variables. The iterator skips lexical entries without suppressing inherited properties. General global property access, Proxy traps, destructuring and Annex B var initializers remain incomplete.

Use `cargo enumeration` to check direct execution, one-unit resumption and collection between steps. `cargo scripts` checks visibility across separate Script boundaries and `cargo mem` exercises allocation failures. The [register instructions](instructions.md#enumeration-instructions) require no operand stack.
