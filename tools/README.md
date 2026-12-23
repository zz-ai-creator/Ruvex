# Independent evaluation tools

Normal Cargo builds do not import, generate or run these tools. Use Python 3.10 or newer. Keep raw outputs in ignored subdirectories of `target/work/` or an external CI scratch directory. The Test262 inventory reader uses PyYAML. The optional `--numeric-reference` check uses a separate Python interpreter with the `quickjs-ng` distribution. The driver records its version and native extension digest. Neither tool is linked into the Rust engine.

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

## Synchronous iteration

Use a fresh directory outside the checkout for each run. The nested-proxy suite checks 128 integer results for nested invariants, serialization and parsing. The proxy suite checks 128 integer results for trapping, delegation, invariant checks and revocation. The reflect-calls suite checks 128 integer results across receiver binding, array-like inputs, constructor targets, exceptions and derived calls. The array-movement suite checks 128 integer results for shift, unshift, fill, copyWithin and reverse. The array-copy suite checks 128 integer results for slice, splice, concat and the void operator. The array-search suite checks 128 values covering forward and backward searches, holes, large keys, inherited values and index conversion. The array-creation suite checks 128 numeric results for constructors, iteration, abrupt cleanup, holes, callbacks, species and converted elements. The generators suite checks 128 numeric completions across parameter timing, suspended calls, delegation, exceptions, cleanup, method receivers and independent iterators. The iteration suite covers 128 integer completions across bindings, holes, captured cells, abrupt exits, nested cleanup and iterator protocol failures. The pattern suite adds 128 integer completions for declarations, loop headers, rest copies, defaults and iterator cleanup. The assignment suite covers another 128 completions for reference order, destructuring writes, loop heads and catch binding scopes. The parameter suite adds 128 completions across function forms, parameter scopes, argument preservation and iterator cleanup. The classes suite exercises 128 completions across construction, binding lifetime, descriptors, computed names and forwarding. The heritage suite checks 128 completions across prototype links, receiver initialization, argument forwarding and derived returns. The home suite checks 128 completions for super references, borrowed methods, arrows, computed names and descriptor effects. The fields suite covers 128 completions for initialization order, computed keys, constructor returns, property descriptors and static scopes. The private suite checks 128 completions for field access, method identity, accessor pairing, initialization order, lexical capture and brand checks. The identifiers suite checks 128 completions for Unicode names, code point escapes, property names, and distinct bindings with canonically equivalent spellings. The short-circuit suite checks 128 completions across optional calls, skipped keys and arguments, receiver binding, nullish coalescing, logical assignment and deletion. The prefix suite checks another 128 completions for dense arrays, iterator overrides, close hooks, indexed getters and short inputs. Each source runs in its own process. Pass `--numeric-reference` with a Python executable that has QuickJS-NG installed to retain both Node and QuickJS-NG observations. A mismatch against the selected reference fails the run. The home suite uses Node. In the computed key case, [evaluation of the key precedes lookup of the home object's prototype](https://tc39.es/ecma262/2026/#sec-super-keyword). QuickJS-NG 0.18.0.2 observes the earlier prototype in this case. For heritage, some Node versions evaluate computed keys before rejecting a non-object superclass prototype. The gate uses the pinned numeric reference and records each Node result separately. Keep the individual observations and check them against the expected result before drawing conclusions.

```text
python -B tools/bindings.py target/release/ruvex <iteration-directory> --suite iteration
python -B tools/object_gate.py <iteration-directory> --suite iteration
python -B tools/bindings.py target/release/ruvex <patterns-directory> --suite patterns
python -B tools/object_gate.py <patterns-directory> --suite patterns
python -B tools/bindings.py target/release/ruvex <assignments-directory> --suite assignments
python -B tools/object_gate.py <assignments-directory> --suite assignments
python -B tools/bindings.py target/release/ruvex <parameters-directory> --suite parameters
python -B tools/object_gate.py <parameters-directory> --suite parameters
python -B tools/bindings.py target/release/ruvex <classes-directory> --suite classes
python -B tools/object_gate.py <classes-directory> --suite classes
python -B tools/bindings.py target/release/ruvex <heritage-directory> --suite heritage --numeric-reference <reference-python>
python -B tools/object_gate.py <heritage-directory> --suite heritage
python -B tools/bindings.py target/release/ruvex <home-directory> --suite home
python -B tools/object_gate.py <home-directory> --suite home
python -B tools/bindings.py target/release/ruvex <fields-directory> --suite fields --numeric-reference <reference-python>
python -B tools/object_gate.py <fields-directory> --suite fields
python -B tools/bindings.py target/release/ruvex <private-directory> --suite private --numeric-reference <reference-python>
python -B tools/object_gate.py <private-directory> --suite private
python -B tools/bindings.py target/release/ruvex <identifier-directory> --suite identifiers --numeric-reference <reference-python>
python -B tools/object_gate.py <identifier-directory> --suite identifiers
python -B tools/bindings.py target/release/ruvex <short-circuit-directory> --suite short-circuit --numeric-reference <reference-python>
python -B tools/object_gate.py <short-circuit-directory> --suite short-circuit
python -B tools/bindings.py target/release/ruvex <generators-directory> --suite generators --numeric-reference <reference-python>
python -B tools/object_gate.py <generators-directory> --suite generators
python -B tools/bindings.py target/release/ruvex <array-creation-directory> --suite array-creation --numeric-reference <reference-python>
python -B tools/object_gate.py <array-creation-directory> --suite array-creation
python -B tools/bindings.py target/release/ruvex <array-movement-directory> --suite array-movement --numeric-reference <reference-python>
python -B tools/object_gate.py <array-movement-directory> --suite array-movement
python -B tools/bindings.py target/release/ruvex <array-copy-directory> --suite array-copy --numeric-reference <reference-python>
python -B tools/object_gate.py <array-copy-directory> --suite array-copy
python -B tools/bindings.py target/release/ruvex <array-search-directory> --suite array-search --numeric-reference <reference-python>
python -B tools/object_gate.py <array-search-directory> --suite array-search
python -B tools/bindings.py target/release/ruvex <prefix-directory> --suite prefix
python -B tools/object_gate.py <prefix-directory> --suite prefix
```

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

The [task-scoped memory operations](../docs/native-modules.md#task-scoped-memory-operations) let the test host provide `$262.global`, experimental `$262.createRealm`, `$262.evalScript`, `$262.detachArrayBuffer` and `$262.gc`. Other host facilities remain incomplete. A missing capability is recorded separately from a JavaScript throw. Use `cargo host-memory` to exercise isolation and grants.

### Agent conformance

The native test host grants agent operations for linked agent scripts and tests specifying a blocking policy. Each case owns a fresh group of up to 16 workers. Workers execute independent compiled scripts with separate heaps and the same instruction limit. Bounded channels deliver shared blocks and copied reports. The host joins workers at teardown, including workers still waiting for a broadcast. Failure to provide a requested host capability cannot satisfy a negative JavaScript test.

The test host implements a one-shot timeout callback using a private waitAsync location and host-driven monotonic polling. It retains the pinned harness scripts. Blocking permission is independent of async support. Agent cases run in separate subprocess batches under the same partition deadline, with a four-second group budget. This host does not model every embedding or provide a general event loop.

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

## Identifier tables

The identifier crate includes a compact table derived from [Unicode 17.0 DerivedCoreProperties.txt](https://www.unicode.org/Public/17.0.0/ucd/DerivedCoreProperties.txt). The [Unicode license](../crates/identifier/src/UNICODE-LICENSE.txt) accompanies the data. Builds require no downloads or generation step. Verify the checked-in table with `python -B tools/unicode_identifiers.py DerivedCoreProperties.txt --check`. The generator checks the source file digest and extracts the two identifier properties. Omit `--check` to regenerate the table.

Regular expression case equivalence and code point sets use [Unicode 17.0](https://www.unicode.org/Public/17.0.0/ucd/) and the [Unicode license](../crates/regexp/src/UNICODE-LICENSE.txt). The generators verify their inputs by SHA-256. Run the following with the original UCD archive and its extracted directory. Omit `--check` to regenerate. The set generator uses the parser's accepted spelling list and excludes properties of strings.

```sh
python -B tools/unicode_cycles.py UCD --check
python -B tools/unicode_sets.py UCD.zip --check
```

## Typed array elements

Use Node 24 with Float16Array support for the V8 reference. The `elements` suite uses ten scripts for each of twelve element types and eight additional conversion cases. Run `tools/bindings.py` with `--suite elements` and use the same suite name with `tools/object_gate.py`. The checks compare integer completions, including explicit checks of signed zero, clamping, rounding and 64-bit wraparound. The portable image suite also exercises aliasing, species constructors, iterators and callbacks.

The `view-access` suite checks register keys, direct loads and stores, object conversions and canonical spellings for all twelve types. Use the same differential commands as for `elements`. Both suites keep the bytecode execution checks independent of reference engines.

The conformance runner splits a timed-out batch into smaller batches before attributing a timeout to an individual mode. The overall deadline and instruction limit still apply. The summary records the number of splits.

## Property access and bitwise operators

The `property-access` suite checks 64 property reads and writes and 64 bitwise operations using independently computed integer expectations. Property cases vary name length, canonical and noncanonical numeric keys, receivers, descriptor kind and insertion order. Numeric inputs include fractions, signed zero, large finite values, infinities and NaN. Use the same differential commands as for `view-access`, selecting `--suite property-access` in both commands. Run `cargo property-access` to check continuous execution against one instruction per resume with collection between steps.

The `function-text` suite checks exact source across 16 function forms and eight trivia variants. It covers direct calls, explicit receivers, string conversion, grouping and redefined names. Use `--suite function-text` in both the differential driver and the result checker. The `cargo function-text` tests also cover native names, proxy revocation, overlapping ranges and forced collection.

## Static module fixtures

The matrix runner and replay tool read the pinned archive without extracting
files. Module packets include the entry's relative specifier for self-imports
and same-directory `_FIXTURE.js` siblings. Each packet owns a fresh source
table. The linker visits only reachable sources and performs no filesystem
lookup. The host bundles siblings for dynamic import, including named static
dependencies between siblings. Parent paths, nested directories and JSON
resources are outside this transport.

Script packets containing `import` also carry sibling fixtures. A script runs as a script, but importing its own URL evaluates a separate module instance once per task.

An entry syntax failure, a dependency resolution failure and a runtime throw
have distinct statuses. Only an exact phase and error match earns credit.
An absent file stays unsupported. Compare linked runs separately from
single-source reference probes.
