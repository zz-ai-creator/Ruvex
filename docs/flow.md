# Register lowering and control-flow simplification

## Build boundaries

The compiler chooses bindings, destinations and evaluation order. The independent `ruvex-flow` library accepts a single compiler-generated body at the end of a word buffer. It depends only on `ruvex-bytecode` and uses `no_std` with `alloc`. Changes to the optimizer can be tested with `cargo flow`. The engine integration target is `cargo registers`. Changing the pass alone leaves the parser, verifier, interpreter, heap and file codec fresh. The optional timing driver lives in its own workspace.

## Direct registers

A formal can occupy its initialized input register for the entire call. The final occurrence owns a duplicate name. Missing inputs start undefined. Default parameter expressions still run in order in the parameter environment. Rest construction precedes publication of captured bindings. Each captured or mapped formal initializes its cell once from the final input. The argument object retains the original actuals unless aliasing is required. Body declarations retain their normal overwrite order.

A name used immediately as an operand can borrow a local register or an immutable function identity. The compiler still emits loads for cells, globals and premature lexical reads. For a binary operation or property read, it snapshots the left operand before any expression that may assign to it. For example, `x + (x = y)` needs the old x. In `x + 1` the literal may occupy the output register. Short circuits preserve the selected value. A bare return, throw or condition can consume a local directly.

When updating an uncaptured mutable local, a discarded update writes the increment or decrement directly. Prefix evaluation returns the updated value. An observed postfix result keeps the converted old Number or BigInt in a temporary. Property, constant and cell operations keep the general read and write sequence. Script completions and pending abrupt transfers remain observable. The VM charges the existing cost for every executed instruction.

The syntax tree summarizes explicit binding writes in postorder, including computed keys, both branches, assignment targets and argument lists. When the right expression has no such writes, only directly accessible, initialized, unmapped locals may remain borrowed. Calls and getters still run in order and can modify cells or globals. A compound operation on an eligible mutable local writes the register only after a successful result. An unused result needs no additional copy. Revisit this proof before introducing direct eval or dynamic environments.

## Bounded simplification

1. At a structured catch boundary the compiler can route a straight-line throw directly into the handler's input. This bounded check admits only a single entry, no unresolved transfers, no read of the discarded initial completion and no earlier operation that can throw. All other regions go through normal emission. The per-body admission screen then looks for guards, branches, terminal transfers and overwritten literals.
2. Build the nested handler map. Reject crossing intervals or shared endpoints. Keep every guard containing an operation that can transfer an exception, including calls, and all its ancestors. A throw already in the target register can branch to that handler without materialization. Remove guards covering only proven quiet operations. Preserve distinct landing sites and nonempty protected ranges.
3. Without remaining guards, thread up to eight jumps per edge and mark reachable words iteratively. Keep a paid edge for infinite loops and the terminal return needed during Script linking. At conditional branches track local facts for undefined, null, booleans and numeric literals. Forget them at merges and control boundaries. Numeric comparisons use the literal values, including NaN and signed zero. Unknown inputs keep their operators.
4. Compute conservative liveness backwards, joining both normal successors of a branch. Treat all slots as live across backward edges. Kill normal writes and generate reads **before** joining the handler's live inputs minus the exception register. An abrupt completion must preserve the old destination. Remove unused literals, dead register copies and redundant jumps. Preserve observable loads, stores, calls, coercions and faults.
5. Assign new word indices before moving any code. Removed targets map to the next retained word. Relocate conditional and unconditional branches and handler markers. Body offsets use the compacted lengths. Reject unrepresentable offsets.
6. Verify the entire unit, including definite initialization, nested handlers, liveness and transfer planning. Image loading uses the verifier directly. If all normal edges point forward, the handler edges also point forward by construction. PC order then suffices for definite initialization and reverse PC order for liveness. Any self-edge or back edge retains the respective worklist algorithm. The two orders use the same per-word transfer rules.

The optimizer keeps two 32-bit entries per word and a 256-bit mask per distinct destination. Up to 48 words and eight destinations fit the local buffers. Larger arrays use fallible reusable storage. The handler array doubles as the reachability worklist when there are no surviving handlers. The original word bound applies before compaction. The pass has no recursive graph traversal. Precise loop analysis and general cross-block register allocation remain open.

See the [measurement protocol](../tools/README.md) for the dedicated dispatch study. JS compilation, Rust incremental builds, first execution and warm execution are separate measurements.

## Short-circuit control flow

Each optional link checks the current value before evaluating its key or arguments. Links in a continuous chain share a forward exit. Nested chains and parenthesized expressions have their own exits. A call carries its receiver in the adjacent register even when a getter, an argument or a spread suspends execution. Logical assignment guards the right operand and the store together. The target and converted property key stay live through the taken branch.

The constant pass can simplify loose equality and inequality for known numbers, booleans, null and undefined. This removes redundant nullish guards and leaves an eligible call immediately before a return or a forward jump to it. Unknown values retain their runtime comparisons.
