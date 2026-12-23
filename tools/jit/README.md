# Optional JIT contracts

See the [architecture and Phase 81–120 plan](../../docs/jit-next.md).
The isolated no_std compiler interface uses verified bytecode and the
optional VM `jit` module. The shipping workspace has no dependency on this
tool. Default interpreter builds omit the entry marker and session API.

1. Ask `Session::candidate` for a VM-observed function entry or taken backedge.
   Build a `Unit` and call `Compiled::new`. Declines leave the task untouched.
2. `Compiled::run` checks program identity, function, entry and PC. Every
   decision receives a short-lived view of live slots. The VM validates
   predicted edges and commits pure results directly to the task.
3. On `Helper` or `Deopt`, use `Session::helper` or resume ordinary dispatch.
   Stop on suspension or exhausted fuel. Read terminal results from the task.
   Service collection or interrupts on a safepoint before attempting reentry.
4. Re-query the candidate after a backedge. Units installed dynamically
   remain interpreted. A session never stores raw guest handles.

Tests lower input sets for arbitrary functions and exercise real frame
handoff. The separate [native host](native) uses the verified graph and a
task-local cache. Its Linux x86-64 machine code executes bounded runs of
statically proven numeric instructions. The VM still owns control transfers,
fuel and all effectful operations. See [G1 reproduction](g1/README.md).

Run from the repository root with the local tool directories from AGENTS.md.

```sh
cargo test --offline --locked -p ruvex-vm --features jit --lib
cargo clippy --offline --locked -p ruvex-vm --features jit --all-targets -- -D warnings
cargo fmt --manifest-path tools/jit/Cargo.toml --check
cargo test --offline --locked --manifest-path tools/jit/Cargo.toml
cargo test --offline --locked --release --manifest-path tools/jit/Cargo.toml
cargo clippy --offline --locked --manifest-path tools/jit/Cargo.toml --all-targets -- -D warnings
```
