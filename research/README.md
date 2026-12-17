# Architecture study

This independent Cargo workspace compares data representations and dispatch strategies. It is outside the engine dependency graph. Run the following commands here with Rust stable and Python 3.10 or newer. The last argument must name a fresh directory outside the study. The runner writes measurements to that directory.

```text
cargo test --workspace --offline --locked
cargo clippy --workspace --all-targets --locked --offline -- -D warnings
python -B run.py <fresh-evidence-directory>
```

These synthetic experiments measure individual operations. For JavaScript execution use the [engine tools](../tools/README.md). Keep startup, build time and steady-state measurements separate.
