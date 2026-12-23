# Optional Temporal provider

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
annotations and resolves ambiguous compact time forms. For PlainDate and
PlainDateTime the provider also projects ISO dates into calendar fields, including eras,
month codes and leap months. It accepts annotated dates and numeric date
fields with calendar identifiers, era and eraYear. Non-ISO calendar
addition and subtraction use calendar-specific month and year rules.
The provider also merges partial field updates and computes calendar
differences with the requested units, increment and rounding direction.
ZonedDateTime preserves calendar identifiers through time zone changes,
plain date projections, string round trips and calendar arithmetic.
PlainYearMonth and PlainMonthDay retain both an ISO reference date and a
calendar identifier. The provider handles field construction and replacement,
conversion to and from complete dates, and year-month arithmetic. Named-zone
differences, partial date error ordering and localized formatting still have
coverage gaps. The provider
does not install Intl, load a zone database or enable wall-clock access. Native parser calls are synchronous and their internal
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
