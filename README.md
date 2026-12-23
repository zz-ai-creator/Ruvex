# Ruvex

**An embeddable JavaScript engine written in Rust, with a register VM and resumable execution.**

<sub>Implemented by OpenAI Codex.</sub>

English · [简体中文](README.zh-CN.md) · [Quick start](#quick-start) · [Documentation](docs/README.md) · [License](LICENSE)

## Test262

**90,047 / 91,125 test modes matched (98.82%)** in the ECMAScript 2026 review set at [`b11beae`](https://github.com/zz-ai-creator/Ruvex/actions/runs/51213179131/job/158185876256). **Full CI acceptance failed.**

The [pinned Test262 suite](https://github.com/tc39/test262/tree/61dc4de40b466df629a796773055b825e7a9e8fe) covers 103,864 modes across all categories. A file can run in both strict and non-strict mode. Matches include expected syntax errors. The percentage measures this selection under default limits, not how much of the standard is implemented.

[Coverage, limits and regressions](docs/test262.md) · [Implementation status](docs/roadmap.md)

## Quick start

From a checkout with Rust 1.88.0 and Cargo, run a script and read its final value.

```sh
cargo rv "let price = 14; price * 3"  # 42
```

| What you want to do | Where to start |
| --- | --- |
| Try JavaScript features | [Runnable examples](docs/examples.md) |
| Embed the engine in Rust | [Compile a script and resume a task](docs/getting-started.md#embed-in-rust) |
| Compile once and run without the source file | [Save and inspect an RVBC program](docs/getting-started.md#save-a-program) |

## Performance

Median **nanoseconds per warm script execution** on Windows x86-64, lower is faster. Each engine reuses a compiled script and execution context. The Ruvex benchmark uses a development snapshot with changes after the Test262 revision above.

| Script | Ruvex | V8 | QuickJS-NG | Boa |
| --- | ---: | ---: | ---: | ---: |
| 6 × 7 | 50 | 85 | 172 | 169 |
| Arithmetic × 64 | 3,428 | 500 | 2,895 | 42,242 |
| Function calls × 32 | 1,968 | 475 | 2,682 | 78,874 |
| Property updates × 32 | 4,454 | 453 | 2,298 | 22,708 |
| String appends × 16 | 3,031 | 484 | 1,424 | 12,817 |
| Sum loop × 100 | 1,502 | 239 | 4,053 | 14,971 |

Ruvex recorded a lower median than QuickJS-NG in 3 of 6 scripts, V8 in 1 of 6 and Boa in 6 of 6. String appends took 2.13 times as long as QuickJS-NG. The scalar row includes host entry and result checks. These six microbenchmarks do not predict application throughput.

[Exact scripts, versions, fresh-task costs and measurement method](docs/performance.md)

## How it runs

```mermaid
flowchart LR
    JS[JavaScript] --> C[Rust compiler]
    C --> P[Verified register program]
    F[RVBC file] --> D[Decode and verify] --> P
    P --> T[Task]
    T --> R[Result or exception]
    T -->|Fuel exhausted| S[Paused]
    S -->|Resume| T
```

The pure Rust interpreter uses `no_std` with `alloc`. The host supplies system services. Each task owns its execution state, so a host can pause and resume a script or start a fresh task from the same program.

> [!IMPORTANT]
> Fuel and managed storage limits do not bound wall time or total process memory. Ruvex alone is not a security boundary. RVBC is experimental and requires a compatible reader and host.

## Documentation and license

[Engine guide](docs/README.md) · [Build and test](docs/build.md) · [Contributing](CONTRIBUTING.md) · [MITNC-1.0](LICENSE)

The [standalone parser](release/ruvex/README.md) exposes a smaller expression grammar. Use the workspace package `ruvex-engine` for execution.
