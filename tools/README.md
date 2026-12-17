# Independent evaluation tools

Normal Cargo builds do not import, generate or run these tools. Use Python 3.10 or newer. Keep raw outputs outside the repository. The Test262 inventory reader uses PyYAML. The optional `--numeric-reference` check uses a separate Python interpreter with the `quickjs-ng` distribution. The driver records its version and native extension digest. Neither tool is linked into the Rust engine.

## Checks

After building the Release CLI, run `python -B tools/documentation.py target/release/ruvex` (add `.exe` on Windows). The checker validates local destinations and headings, crate names, explicitly named integration tests and commands. Each published CLI example runs from source and from a compiled file after source removal.

```text
python -B -m unittest discover -s tools
python -m pip install -r tools/conformance/requirements.txt
python -B -m unittest discover -s tools/conformance
```

The [build guide](../docs/build.md) covers graph validation, affected-file selection, disposable build snapshots and regression reports. The [evaluation protocol](../docs/evaluation.md) defines separate acceptance criteria for language semantics and performance.

## Expression check

Build the CLI, then specify an empty output location and independent drivers. Use the platform executable suffix as needed.

```text
cargo build --release --locked --offline -p ruvex-cli
python -B tools/differential.py <new-output-directory> --engine Ruvex expression target/release/ruvex --engine V8 console node
python -B tools/differential.py <new-text-directory> --suite text --engine Ruvex expression target/release/ruvex --engine V8 console node
python -B tools/differential.py <new-integer-directory> --count 1024 --suite integer --engine Ruvex expression target/release/ruvex --engine V8 console node
python -B tools/differential.py <new-bits-directory> --count 1024 --suite bits --engine Ruvex expression target/release/ruvex --engine V8 console node
python -B tools/differential.py <new-property-directory> --suite property --engine Ruvex expression target/release/ruvex --engine V8 console node
```

Each expression runs in a new process. The expression driver accepts one source argument. Console and print drivers accept the JS shell option `-e` with a small observation wrapper. Inputs are generated locally from a closed grammar. Never evaluate arbitrary input with this harness. A sign-preserving decimal round trip lets the checker compare binary64 payloads, with a single representation for NaNs. The independent evaluator handles only the generator's supported primitives and operators. The reference engine cannot vote a failing result into a pass. Full artifacts and stimulus sets are identified by SHA-256. Only exact guest exception reports are accepted from a failing expression process. Other nonzero exits, malformed responses, timeouts, mismatches and missing trials fail the check. No execution timing is inferred from this check.

The primitive and text sets each have 256 cases by default. They combine explicit expectations with independent, seeded generation. Strings are compared as sequences of UTF-16 units, preserving unpaired surrogates. Each process writes one UTF-8 line with JSON escaping for strings.

## Test262 inventory

Obtain the archive identified by [the pin](conformance/pin.json) and retain it outside the checkout. Run the following command to verify its SHA-256 and read the metadata.

```text
python -B tools/conformance/inventory.py <archive> <new-output-directory>
```

The inventory reads test metadata and enumerates modes. A metadata category alone cannot prove edition membership.

## Test262 execution ledger

The [interpretation rules](https://github.com/tc39/test262/blob/61dc4de40b466df629a796773055b825e7a9e8fe/INTERPRETING.md) require per-case realm isolation, host facilities and exact negative-test phases. The independent host under `conformance/host` is an isolated Cargo workspace. The runner verifies the archive and inventory digests and gives the host raw source bytes, mode flags and separate harness scripts. It preserves line endings. Strict script mode adds the required directive, semicolon and newline. The host receives no expected answer, feature list or test path.

```text
cargo build --locked --offline --release --manifest-path tools/conformance/host/Cargo.toml
python -B tools/conformance/run.py <archive> <inventory>/cases.jsonl tools/conformance/host/target/release/ruvex-conformance <fresh-output>
python -B tools/conformance/compare.py <previous-output> <fresh-output>
python -B tools/conformance/parse_reference.py <archive> <inventory>/cases.jsonl <fresh-output> <reference-output>
```

Use the platform suffix for the host executable. A delivery batch is capped at 256 entries and five seconds. Process failure or a malformed response invalidates the batch. A missing language production cannot satisfy a negative test. Only a definite lexical failure or supported static binding error can currently produce a parse-phase SyntaxError. The optional reference replay validates the complete candidate ledger and independently passes each matched parse-negative Script to Node's Script compiler. It preserves the delivered mode and source, excludes separate harness files and never runs the scripts. It checks the phase and error class, without claiming the two parsers found the same offending token. Comparisons require the complete path and mode set. The runner intentionally exits with status 2 for an incomplete implementation and 1 for mismatches, transport errors, invalid bytecode or timeouts. Comparison exit 0 means no new observed regression.

### Memory hook conformance

The [task-scoped memory operations](../docs/native-modules.md#task-scoped-memory-operations) let the test host provide `$262.detachArrayBuffer` and `$262.gc`. Other host facilities remain incomplete. A missing capability is recorded separately from a JavaScript throw. Use `cargo host-memory` to exercise isolation and grants.

### Array reduction conformance

Run `cargo visits` for [array traversal](../docs/arrays.md#visiting-array-elements). The [reduction corpus](fold_cases.py) supplies deterministic expected results for comparing both directions.

### Bounded byte movement

The [movement corpus](movement_cases.py) exercises aliasing, offsets, getter effects, coercion, partial writes, resizable buffers and lengths around the transfer limit. Run `cargo binary` for engine tests and `cargo buffer` for storage tests.

## Timing and profiling

The profiling client in `tools/dispatch` counts instructions separately from uninterrupted timings. Its lifecycle example accepts a trusted Script file and a finite numeric expected result. It reports compilation and first execution before seven timed batches of twenty runs. Each run uses a fresh task. The optional `--phases` mode reports the mean of each batch for setup, resume and release in nanoseconds, followed by fuel used, peak managed bytes, allocations, collections, requested bytes and reclaimed bytes. The client waits for a final input line to permit independent sampling of process memory.

```text
cargo test --offline --locked --manifest-path tools/dispatch/Cargo.toml --all-targets
cargo build --release --locked --offline --manifest-path tools/dispatch/Cargo.toml --example lifecycle
```

For paired measurements, [paired.py](paired.py) computes per-case ratios and bootstrap intervals. Report the lifetime of each engine context. Warm reuse and fresh task execution measure different costs.
