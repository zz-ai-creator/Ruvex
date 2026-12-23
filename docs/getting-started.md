# Run and embed Ruvex

[Documentation](README.md) · [JavaScript examples](examples.md) · [简体中文](getting-started.zh-CN.md)

Use Rust 1.88.0 and Cargo from the repository root. The CLI accepts a Script and prints its completion value. A final expression works without a console API.

```sh
cargo rv "let price = 14; price * 3"  # 42
```

## Embed in Rust

For a separate Cargo project next to a checkout named `Ruvex`, add this path dependency. The standalone `ruvex` parser package has a different API.

```toml
[dependencies]
ruvex-engine = { path = "../Ruvex/crates/engine" }
```

Use this as `src/main.rs` and run `cargo run --offline`.

```rust
use ruvex_engine::{compile_script, Progress, Task, Value};

fn main() {
    let program = compile_script("let price = 14; price * 3").unwrap();
    let mut task = Task::start(&program, 65_536).unwrap();
    let mut fuel = 1_000;
    assert_eq!(task.resume(&mut fuel), Progress::Done(Value::Number(42.0)));
}
```

The program holds verified instructions. The task owns the live execution state. The second argument to `Task::start` budgets register storage in bytes. The value passed to `resume` counts fuel units.

| Need | Entry point |
| --- | --- |
| Return a primitive once | `evaluate_script(source, fuel, frame_bytes)` |
| Evaluate a single expression | `evaluate(source, fuel, frame_bytes)` |
| Resume after `Progress::Paused` | Give the same task more fuel and call `resume` again |
| Keep the realm across runs | [Restart a completed task](scripts.md#repeating-an-entry-in-one-task) |
| Isolate independent executions | Start a new task from the same program |

A host should cap the total fuel it grants across resumes. Fuel cannot enforce a wall-clock deadline. A task can retain an object result. The one-shot API returns primitives. See [memory limits](memory.md) and [host services](native-modules.md).

## Save a program

Save `let price = 14; price * 3` as `main.js`. Use a fresh destination. Each command starts a separate process.

```sh
cargo rv compile main.js -o main.rvbc
cargo rv disasm main.rvbc
cargo rv run main.rvbc
```

The last command prints `42`. The last two commands need only the image. Source text may still be embedded for function introspection. Review [source metadata](bytecode-files.md#function-text-metadata) before using `--strip-source`.

The default CLI execution budget is 1,000,000 fuel units. For example, `cargo rv --fuel 10000000 run main.rvbc` raises that budget for one invocation. Exhaustion exits with status 1. The default source limit is 64 KiB. File compilation with `--large-source` allows up to 256 KiB for the input, mapped script and individual function source spans. UTF-16 input requires a byte-order mark.

RVBC is experimental. A reader must support the version, features and required host services. See [format and validation](bytecode-files.md) and the [cross-platform checks](bytecode-files.md#cross-platform-gate).
