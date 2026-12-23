# Local incremental validation and full CI acceptance

- Use the repository root. Keep generated files, caches, tool homes and temporary output under ignored target directories. Check ignore rules before running local tools. Set process-local overrides for Cargo, build and temporary directories. Do not change global settings.
- Run `python -B tools/validate.py` before committing. Select a validation level using [the build guide](docs/build.md). Inspect the changed paths including deletions, staged edits and untracked files. Escalate uncertain impact to full integration. Run the highest appropriate level directly.
- Keep Cargo locked and offline. Preserve isolated checks, Debug and Release, host-memory, differential checks and native and WASI image execution. Keep benchmark runs serial and below five minutes including warmup. Never warm a cold audit from the development cache.
- Record the command inventory, environment, failures, omissions and actual platform execution. A cached image never substitutes for execution. Merge and validate every Test262 partition before reporting coverage.

- Batch related edits into one push. Do not push without authorization. Local success permits continued development. Only the Check workflow's successful acceptance job for the exact revision completes a stage.
- Monitor CI while working on independent changes. Prioritize failed jobs, newly lost matches and new faults before advancing the stage. Reproduce failures with focused tests, preserve the previous successful baseline and rerun the complete workflow after a fix. Never weaken gates to clear a failure.
- Treat CI timings as trend data. Confirm performance claims on fixed hardware. Report coverage against the pinned edition inventory and distinguish unsupported features from regressions.

## Execution architecture

Follow the [long-term execution principles](docs/architecture.md#long-term-execution-principles) for runtime and compiler work. Apply [the general JIT engineering rules](docs/jit-general.md) for all JIT changes, including migrations.
