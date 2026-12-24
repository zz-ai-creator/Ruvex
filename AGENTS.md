# Local incremental validation and full CI acceptance

- Use the repository root. Keep generated files, caches, tool homes and temporary output under ignored target directories. Check ignore rules before running local tools. Set process-local overrides for Cargo, build and temporary directories. Do not change global settings.
- Run `python -B tools/validate.py` before committing. Select a validation level using [the build guide](docs/build.md). Inspect the changed paths including deletions, staged edits and untracked files. Escalate uncertain impact to full integration. Run the highest appropriate level directly.
- Keep Cargo locked and offline. Preserve isolated checks, Debug and Release, host-memory, differential checks and native and WASI image execution. Keep benchmark runs serial and below five minutes including warmup. Never warm a cold audit from the development cache.
- Record the command inventory, environment, failures, omissions and actual platform execution. A cached image never substitutes for execution. Merge and validate every Test262 partition before reporting coverage.

- Batch related edits into one push. Do not push without authorization. Local success permits continued development. Only the Check workflow's successful acceptance job for the exact revision completes a stage.
- Monitor CI while working on independent changes. Prioritize failed jobs, newly lost matches and new faults before advancing the stage. Reproduce failures with focused tests, preserve the previous successful baseline and rerun the complete workflow after a fix. Never weaken gates to clear a failure.
- Treat CI timings as trend data. Confirm performance claims on fixed hardware. Report coverage against the pinned edition inventory and distinguish unsupported features from regressions.

## Optional JIT and mandatory G1 gate

- Follow the [G1 admission standard](docs/jit-next.md#g1-通用-jit-准入标准) and run the [isolated checks](tools/jit/README.md). The VM owns semantics and shared algorithms. Preserve the portable interpreter and bytecode format.
- Permanently forbid workload-specific paths, including benchmark or function identity, source matching, fixed constants, registers, loop lengths, instruction templates and algorithm substitution. G1 never waives this rule.
- Before independent G1 acceptance, allow general compilation, static proofs and feedback collection only. Do not introduce feedback-based type specialization, speculative inlining, shape speculation or feedback-driven inline caches, even behind disabled flags. This overrides phase schedules.
- Require all G1 gates together. Geometric mean speedups must reach 3.00× over the current interpreter, 5.00× over Boa 0.22.0, 1.50× over pinned QuickJS-NG and 2.50× over the current interpreter on independent holdouts. Require ≥85% native step coverage, ≥60% per compute case, ≥90% gain retention on variants, ≤5% stable per-case slowdown and zero new Test262 failures, crashes or timeouts.
- Require ≥60% CPU time reduction, ≤30% steady RSS growth, ≤5% deopts, ≤1% disabled overhead, a bounded code cache and reported compile cost and break-even counts. Use the four frozen suites and five interleaved warmed pairs defined in the architecture. Keep a historical baseline and requalify after major interpreter changes. Missing evidence blocks admission. Review threshold changes independently with profiling evidence.

- On jit-next read [the roadmap](docs/jit-roadmap.md) before editing. Run
  `python3 -B tools/jit/g1/audit.py`, differential tests and paired ablations.
  Record the proof, fallback, counterexample tests, cost and disposition per
  change. Never promote a development sample to G1 evidence.
