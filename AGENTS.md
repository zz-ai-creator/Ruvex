# Validation

- Use the repository root. Keep generated files, caches, tool homes and temporary output under ignored target directories. Check ignore rules before running local tools. Set process-local overrides for Cargo, build and temporary directories. Do not change global settings.
- Select a validation level using [the build guide](docs/build.md). Inspect the changed paths including deletions, staged edits and untracked files. Escalate uncertain impact to full integration. Run the highest appropriate level directly.
- Keep Cargo locked and offline. Preserve isolated checks, Debug and Release, host-memory, differential checks and native and WASI image execution. Keep benchmark runs serial and below five minutes including warmup. Never warm a cold audit from the development cache.
- Record the command inventory, environment, failures, omissions and actual platform execution. A cached image never substitutes for execution. Merge and validate every Test262 partition before reporting coverage.
