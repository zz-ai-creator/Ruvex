# General JIT engineering rules

These rules implement the [long-term execution principles](architecture.md#long-term-execution-principles).
They apply to VM region discovery, IR, lowering, runtime bridges and
optimizing passes across all JIT backends.

## Ownership

**The interpreter and shared runtime own JavaScript semantics and reusable
algorithms. The JIT accelerates execution of those same operations.**

* Specify observable behavior once. Conversions, property resolution, proxy
  traps, exceptions, allocation, GC barriers, built-ins, regular expressions
  and work accounting belong in shared runtime code. Improvements to their
  algorithms must also work with JIT disabled.
* The JIT may use feedback, inline caches, guarded direct loads, inlining,
  unboxing, constant folding, redundant check elimination, loop optimization
  and instruction selection. Prove equivalence under explicit assumptions.
  Never substitute a second implementation of an entire built-in or user
  algorithm because its bytecode resembles a familiar workload.
* For example, the runtime owns indexed access, detachment and hole semantics.
  Native code may consume a checked numeric value. A missing element must
  use normal lookup, including any inherited getter. A failed assumption
  resumes before the first unperformed effect without double charging fuel.
* Review criterion: if an improvement remains useful without code generation,
  implement it in the shared engine first. Verify it with JIT off. Isolate
  compiler-only improvements and measure them against that same runtime.

## Compiler rules

* Decode individual operations and derive control flow and data dependencies
  from their semantics. Allocate temporaries independently of guest registers.
* Never select compilation by benchmark identity, source text, literal test
  values, fixed guest register numbers, exact region length or a prescribed
  whole sequence of instructions. Resource ceilings must apply uniformly.
* Specialize only with a semantic justification such as proven types, feedback,
  shape guards or checked ranges. Equivalent expressions must remain composable.
  An optimization that does not apply must leave the generic path available.
* Document supported control flow, effects and value representations. Reject
  unsupported effects before mutation. Preserve the interpreter PC, observable
  state, fuel, exceptions, poll boundaries and GC roots at every exit. Never
  expose a movable heap pointer to native code. Publish executable code W^X.
* Each change needs differential tests for results, fuel and resumption,
  positive coverage counters for varied expressions and register layouts,
  and negative tests for invalid assumptions. Include previously unseen variants.
  No benchmark result alone establishes coverage or correctness.
* Keep benchmarks, conformance adapters and product code separate. Compare
  warmed execution with compilation frozen. Report refusals, guard misses and
  native fuel separately. Validate all pinned Test262 partitions before making
  coverage claims. Preserve the jit branch as the historical control.

## Migration boundary

The branch starts at 8f6184d. The fused comparison and conditional backedge
are the VM entry contract for this first region compiler. The 96-word cap
bounds the scratch array. Neither determines the shape of the loop body.
The first migration keeps the Linux x86-64 ABI, code cache, budget and W^X
contract. It adopts runtime property hints, environment storage reuse,
JSON and string work accounting, comparison drivers and Test262 diagnostics
from 868b4fb separately from native lowering.

No phase whitelist, packed kernel, fixed-register fusion, call template,
fixed-width reduction or preselected loop trace is imported. A generic Get
is guarded independently of its consumers. Its current one-iteration limit
ensures a copied element never survives an index change. General CFGs,
effectful calls, indexed stores and mid-iteration deoptimization are future
work. Existing VM interpreter paths are outside this compiler policy.

For review, vary bounds, parameter order, number of loads, arithmetic and
storage kinds. Run the loops integration suite with --features jit, compare
the same scripts with JIT disabled, inspect rejected regions, and check
invalid indices, accessors and proxies. Preserve the raw results alongside
the tested revision. Record any unsupported cases explicitly.
