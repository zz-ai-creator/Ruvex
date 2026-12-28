# Local incremental validation and full CI acceptance

- Use the repository root. Keep generated files, caches, tool homes and temporary output under ignored target directories. Check ignore rules before running local tools. Set process-local overrides for Cargo, build and temporary directories. Do not change global settings.
- Run `python -B tools/validate.py` before committing. Select a validation level using [the build guide](docs/build.md). Inspect the changed paths including deletions, staged edits and untracked files. Escalate uncertain impact to full integration. Run the highest appropriate level directly.
- Keep Cargo locked and offline. Preserve isolated checks, Debug and Release, host-memory, differential checks and native and WASI image execution. Keep benchmark runs below five minutes including warmup. Serialize timing by default. Only isolated calibration trials may probe concurrency without a validated calibration. Require matching calibration before parallel scoring. Run audits, tail latency, memory pressure and application measurements exclusively. Never warm a cold audit from the development cache.
- Record the command inventory, environment, failures, omissions and actual platform execution. A cached image never substitutes for execution. Merge and validate every Test262 partition before reporting coverage.

- Batch related edits into one push. Do not push without authorization. Local success permits continued development. Only the Check workflow's successful acceptance job for the exact revision completes a stage.
- Monitor CI while working on independent changes. Prioritize failed jobs, newly lost matches and new faults before advancing the stage. Reproduce failures with focused tests, preserve the previous successful baseline and rerun the complete workflow after a fix. Never weaken gates to clear a failure.
- Treat CI timings as trend data. Confirm performance claims on fixed hardware. Report coverage against the pinned edition inventory and distinguish unsupported features from regressions.

## Core optimization priorities

Apply the [optimization policy](docs/evaluation.md#core-optimization-policy)
in order. Per-case results against other engines are diagnostic. Do not
require all cases to win or use a win-rate quota. Keep every loss visible.

- P0. Preserve semantics, safety, budget enforcement, error behavior and ownership without regressions.
- P1. Use a single general kernel per operation. Keep memory policy and lifetime management outside the kernel. Prefer the simpler measurable design.
- P2. Allow at most 5% regression in each of representative mixed elapsed time and CPU cycles.
- P3. Allow at most 10% regression per predeclared critical operator and retain its existing reference advantage. Check integer multiplication, division and remainder separately against QuickJS-NG.
- P4. Allow up to 15% for ordinary operators and cases. Reproduce, explain and explicitly review larger losses. Avoid case-specific repairs.
- P5. Track rare inputs, tails, peak memory and adverse lifetimes separately. Keep limits and worst-case behavior bounded.
- P6. Default to no micro-specialization. Require replicated material gains on independent inputs, a safe fallback and an acceptable complexity cost before considering an exception.

Use paired candidate / previous ratios for tolerances. Declare workloads,
weights, critical operations and holdouts before measurement. Keep the frozen
control, immediate parent and external references separate. Preserve stricter
correctness checks and report missing evidence. Never infer an application
speedup from native operation timings.

## General execution first

- Use the current diagnostic-general build for all optimization baselines, profiling decisions and paired improvement claims. Compare like with like. Measure default builds separately for regression only. Audit each touched path for unregistered shortcuts before and after editing. Refresh the disabled baseline whenever its coverage changes. Do not claim this partial inventory removes all specialization.

- Until representative general workloads demonstrably beat QuickJS-NG in aggregate, do not add, expand or tune specialized execution paths. This overrides conditional guidance below. Improve shared algorithms, representation, allocation, lookup and dispatch. Preserve existing paths for correctness and measurement. Fix correctness defects independently. Missing evidence keeps the restriction in force. Never count a single-word resume loop as a specialization-disabled build.

- Before optimizing, identify a semantic operation, measure its cost and state a falsifiable cause. Try shared representation, algorithm, allocation, lookup and dispatch changes first. Record what was tried and why any remaining cost requires specialization.
- Never recognize benchmark source, case names, constants chosen for a workload, fixed trip counts or business logic. Keep one authoritative semantic path. Guarded paths must document their invariant, invalidation, observable effects and exact fallback position. Do not repeat observable work or perform unbounded speculative scans.
- For a new specialization, compare the unchanged baseline, general change alone and general plus specialization on identical inputs. Keep the general implementation independently measurable. Require semantic differential tests, missed guards, mixed order, memory, code size and tail checks. Omit a specialization lacking independent incremental benefit. Do not add runtime switches solely for measurement.
- Follow the [general execution checks](docs/build.md#general-execution-checks). Keep the frozen baseline separate from the immediate parent. Never tune on holdout cases or weaken thresholds after seeing results.

## Audit existing specialization on every optimization

- Develop and measure general optimizations exclusively with `diagnostic-general` enabled. Match the disabled feature set across both builds and refresh the comparison if the inventory changes. Use the default build for semantic regression only. Recheck the edited path for unmarked shortcuts after each change.
- Before editing a hot path inspect its producers, consumers and fallback across compiler, VM, heap and builtins. Report the audited scope and findings even when no shortcut is found.
- On discovery, register each existing shortcut in [the inventory](docs/specializations.md) and mark its guard in source. In the same change provide a named, independently selectable compile-time disable feature, wire it into the diagnostic aggregate, and verify the default, disabled and aggregate paths. Keep default behavior unchanged. This is measurement work, not permission to add or tune a shortcut.
- If no equivalent fallback exists, record the dependency and a concrete differential test in the pending inventory. Resolve that prerequisite before optimizing the affected path or claiming it is general. Never remove required semantics, validation, limits or safety checks to implement a switch.
- Check observable effects, failures, fuel and memory boundaries. Report active switches, unresolved paths and measured evidence separately. Run the inventory tests and relevant semantic suites. A complete switch inventory requires source review beyond these mechanical checks.

## Foundation sequence policy

- Use Sequence implementations for all dynamic vectors in Foundation runtime,
  types and operators. Only the StdVec backend may name the standard vector
  or perform a raw ownership handoff. Independent controls and test fixtures
  may use the standard type. Preserve borrowed slices and fixed arrays.
- Accept the smallest useful capability. Prefer static dispatch. Keep budgets,
  growth, reuse and fallible ownership transfer in Runtime. Reserve before
  publishing state. Do not expose mutable access to an unbounded vector.
- Select storage by measured lifetime, size distribution, access pattern,
  live owner count and retained bytes. Extend the relevant general container
  when a capability is missing. Keep controls, holdouts and regressions visible.
- Run the [sequence checks](foundation/docs/SEQUENCES.md) for changes to
  storage owners, interfaces and consumer paths. Do not add VM dependencies.
