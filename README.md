# Ruvex

**An embeddable JavaScript engine written in Rust, with a register VM and resumable execution.**

<sub>Implemented by OpenAI Codex.</sub>

English · [简体中文](README.zh-CN.md) · [Quick start](#quick-start) · [Documentation](docs/README.md) · [License](LICENSE)

## Test262

**90,047 / 91,125 test modes matched (98.82%)** in the ECMAScript 2026 review set at [`b11beae`](https://github.com/zz-ai-creator/Ruvex/actions/runs/51213179131/job/158185876256). **Full CI acceptance failed.**

The [pinned Test262 suite](https://github.com/tc39/test262/tree/61dc4de40b466df629a796773055b825e7a9e8fe) covers 103,864 modes across all categories. A file can run in both strict and non-strict mode. Matches include expected syntax errors. The percentage measures this selection under default limits, not how much of the standard is implemented.

[Coverage, limits and regressions](docs/test262.md) · [Implementation status](docs/roadmap.md)

## Quick start

From a checkout with Rust 1.95.0 and Cargo, run a script and read its final value.

```sh
cargo rv "let price = 14; price * 3"  # 42
```

| What you want to do | Where to start |
| --- | --- |
| Try JavaScript features | [Runnable examples](docs/examples.md) |
| Embed the engine in Rust | [Compile a script and resume a task](docs/getting-started.md#embed-in-rust) |
| Compile once and run without the source file | [Save and inspect an RVBC program](docs/getting-started.md#save-a-program) |

## Performance

QuickJS-NG 0.18.0 · V8 15.8.62.23-rusty · Boa 0.22.0

Warm execution on Windows x86-64, 16 rounds per script. The table records the development baseline before the targeted changes in the linked report. Each cell shows the number of scripts with a lower Ruvex median and the median of per-script Ruvex/reference time ratios. Below 1× favors Ruvex.

| Group | QuickJS-NG | V8 | Boa |
|---|---:|---:|---:|
| Basic scripts | 5/24 · 3.19× | 2/24 · 15.92× | 15/24 · 0.86× |
| Composite scripts | 1/12 · 4.68× | 0/12 · 28.32× | 7/12 · 0.94× |
| Scaled Boa workloads | 0/3 · 3.78× | 0/3 · 13.98× | 1/3 · 1.07× |

A separate 16-pair rerun reduced median paired time for arithmetic by 65.7%, calls by 50.0%, UTF-16 reads by 18.9% and sorting by 20.8%. Shared host load limits precision.

[All 39 results, versions, limitations and reproduction](docs/performance.md)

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
