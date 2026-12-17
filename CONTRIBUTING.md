# Building and testing Ruvex

The [build guide](docs/build.md) lists package boundaries and incremental checks. For example, these commands build the compiler and run two focused engine tests without compiling the CLI.

```text
cargo check --locked --offline -p ruvex-compiler
cargo function-names
cargo projections
```

The [architecture](docs/architecture.md) describes the portable interpreter and host interfaces. The [measurement protocol](docs/evaluation.md) covers JS compilation, first execution and steady-state measurements. The [implementation status](docs/roadmap.md) tracks implemented and pending features.
