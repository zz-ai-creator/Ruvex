# Optional Temporal parser

This adapter uses [temporal 1.0](https://github.com/boa-dev/temporal)
without its default system clock and local time zone features. It needs
Rust 1.95 and an allocator. The default Ruvex workspace does not resolve
the external library. Add a path dependency on this package in the host
and use its `engine` re-export.

```rust
use ruvex_temporal::{Temporal, engine::{Task, Progress, Value, compile_script}};

let code = compile_script("Temporal.PlainTime.from('10:42').minute").unwrap();
let mut task = Task::start(&code, 1 << 18).unwrap();
task.enable_temporal(&Temporal).unwrap();
assert!(matches!(task.resume(&mut 10000), Progress::Done(Value::Number(42.0))));
```

Configure each task once before execution. The adapter reads borrowed UTF-16
for Instant, PlainDate, PlainDateTime and PlainTime. Ruvex checks bracketed
annotations and resolves ambiguous compact time forms. Object conversion,
range validation, arithmetic and storage remain in Ruvex. The adapter exposes
ISO dates only. It does not install Intl, load a zone database or enable
wall-clock access. Native parser calls are synchronous and their internal
allocations are outside the guest heap budget.

## Verification

From this directory with dependencies cached, run:

```sh
cargo test --locked --offline
cargo check --locked --offline --target wasm32-unknown-unknown
cargo build --release --locked --offline --manifest-path conformance/Cargo.toml
python conformance/probe.py conformance/target/release/ruvex-temporal-conformance /path/to/corpus
```

Use the binary under the configured Cargo target directory if overridden.
The corpus contains the pinned `tests.tar.gz` and `cases.jsonl`. The probe
runs Temporal-tagged edition review cases only. It excludes the separate
Intl inventory and does not replace whole-engine acceptance.
