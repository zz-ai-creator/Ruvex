# Build architecture

## Everyday commands

| Goal | Command | Scope |
| --- | --- | --- |
| Fast type check | `cargo check --offline --locked` | bytecode, VM, heap, calendar, buffer, integer, object and value |
| Bytecode, VM or storage tests | `cargo code`, `cargo vm`, `cargo mem` | one library test target per command |
| Byte blocks and view layouts | `cargo buffer` | one independent library with no package dependencies |
| [Function source](calls.md#function-source) | `cargo function-text` | source ranges, receiver checks, initial names and collection |
| [Literal field access](architecture.md#literal-field-positions) | `cargo property-access` | field reordering, descriptor changes, bitwise conversions and resumption |
| [Indexed access](arrays.md#indexed-access-and-copying) | `cargo view-access` | numeric indices, reentrant writes, aliasing and method identity |
| [Typed arrays](arrays.md#typed-arrays) | `cargo elements` | numeric domains, callbacks, copying and sorting |
| ArrayBuffer, DataView and Uint8Array | `cargo binary` | only the binary storage integration target |
| Task-scoped memory operations | `cargo host-memory` | only the opt-in integration target. A direct edit to `crates/vm/src/memory.rs` selects the VM feature in the workspace tool |
| Multiword arithmetic | `cargo integer` | integer library alone |
| File codec tests | `cargo image` | bytecode and image only, no VM, compiler or CLI |
| Parser or compiler tests | `cargo front`, `cargo lower` | frontend only, no runtime |
| Built-in library alone | `cargo builtins` | library and storage, no VM or compiler |
| Service boundary | `cargo intrinsics` | engine integration target for built-ins and callbacks |
| Numeric conversions and reductions | `cargo math` | only the engine Math integration target |
| [Template literals](templates.md) | `cargo templates` | conversion order, tagged calls, site identity and suspension |
| Joint iteration and object methods | `cargo joint-iteration` | capture, row generation, grouping, cleanup and low-memory resumption |
| Nested proxies and JSON | `cargo nested-proxy` | only the nested proxy and JSON integration target |
| Proxy traps and revocation | `cargo proxy` | only the proxy integration target |
| Reflective invocation and construction | `cargo reflect-calls` | only the reflective call integration target |
| Array movement and in-place updates | `cargo array-movement` | only the movement integration target |
| Array copying and splicing | `cargo array-copy` | only the copy and mutation integration target |
| Array text and implicit conversion | `cargo array-text` | one engine integration test binary |
| Array callbacks and searches | `cargo visits` | only the array traversal integration target |
| Arrays, elisions and rest bindings | `cargo arrays` | only the engine array integration target |
| Key enumeration, synchronous value iteration, resumption and tracing | `cargo enumeration` | only the enumeration integration target |
| Binding and assignment patterns | `cargo patterns` | only the pattern integration target |
| Statement control, loops, cleanup and prototype tests | `cargo control` | engine control integration target only |
| Linked Script declarations and lifetime | `cargo scripts` | only the Script group integration target |
| Function and receiver semantics | `cargo calls` | only the engine call integration target |
| Register control flow | `cargo flow` | flow and bytecode, without parser, interpreter or CLI |
| Direct operands and suspended updates | `cargo registers` | the register integration test only |
| Numeric and Boolean receivers | `cargo wrappers` | one engine integration test binary |
| BigInt conversion, narrowing and wrappers | `cargo bigints` | one engine integration test binary |
| String receivers, conversions and UTF-16 operations | `cargo strings` | one engine integration test binary |
| Bound functions, receivers and construction | `cargo bound` | one engine integration test binary |
| Function call and apply forwarding | `cargo forwarding` | only the forwarding and resumption integration target |
| Names and captured default initializers | `cargo function-names` | one engine integration test binary |
| Operator conversions and interrupted getters | `cargo conversions` | only the conversion integration test binary |
| Descriptor maps and array length conversion | `cargo descriptors` | one engine integration test binary |
| Simple direct call elimination | `cargo projections` | one engine integration test binary |
| Strict tail transfer | `cargo tails` | only the tail call integration target |
| Engine integration | `cargo engine` | tests of the embedding library, no CLI |
| Other individual crates | `cargo test --locked -p ruvex-value --lib` | name the package explicitly |
| Binding and scope behavior | `cargo bindings` | only the engine binding integration target |
| Symbol keys, conversions and iteration | `cargo symbols` | one engine integration target, including GC between steps |
| Iterator consumers, protocol reads and cleanup | `cargo iterators` | one integration target with suspension and GC |
| Data descriptors and own keys | `cargo objects` | object library alone |
| Object script semantics | `cargo object-scripts` | only the engine object integration target |
| Primitive property semantics | `cargo properties` | only the engine property integration target |
| Debugger build | `cargo build --locked -p ruvex-cli --profile inspect` | full debug information in a separate profile |
| Check declared and resolved dependencies | `python -B tools/workspace.py graph` | guard regular, target, optional, dev and build edges |
| Check changed packages | `python -B tools/workspace.py check` | Git index, tracked changes, deletions and untracked files |
| Compile a selected module | `python -B tools/workspace.py build crates/heap/src/arena.rs` | heap and its dependencies |
| Inspect a build before running it | `python -B tools/workspace.py build crates/vm/src/lib.rs --affected --plan` | print Cargo commands |
| Test selected unit targets | `python -B tools/workspace.py test crates/vm/src/operations.rs --unit` | VM library tests only |
| Test a standalone example | `python -B tools/workspace.py test tools/dispatch/examples/activation.rs` | only the example and its dependencies |
| Test a single integration target | `python -B tools/workspace.py test crates/vm/tests/text_lifetime.rs` | one binary, no consumers |
| Test one edit and all affected packages | `python -B tools/workspace.py test crates/vm/src/lib.rs --affected` | VM, engine and CLI tests |
| Audit measured rebuilds | `python -B tools/build_audit.py <sweep-folder> ...` | prove the selector agrees with the observed packages and compiler counts |
| Time a package against the whole build | `python -B tools/build_probe.py <new-output-folder> --package object` | paired fresh, unchanged and incremental builds |
| Check the standalone parser | `python -B tools/workspace.py check release/ruvex` | explicit selection of the standalone workspace and its lockfile |
| Check one independent test host | `python -B tools/workspace.py check tools/conformance/host` | only the selected host manifest and its direct and transitive dependencies |
| Verify each crate independently | `python -B tools/workspace.py isolated` | one check per package with no default features |
| Integration gate | `cargo verify` | whole shipping workspace with doc and CLI tests |
| Run a saved register program | `cargo rv run main.rvbc` | CLI and linked engine, using a previously [compiled file](bytecode-files.md) |
| Product build | `cargo build --locked --release -p ruvex-cli` | release executable |

A local check or test accepts one or more repository-relative paths in place of Git discovery. Omit `--affected` for only the packages owning the edits. Workspace-level changes and unknown paths select the full shipping graph. A Git-based scan excludes distribution, tools, documentation and workflows. Explicit paths under `release/ruvex`, `tools/conformance/host`, `tools/dispatch` and `tools/measurement` select the corresponding independent workspaces, with one Cargo command per manifest. An explicit example source in a standalone package selects the named example from Cargo metadata. A shared example helper selects all examples. An example and an ordinary source in one package select all targets together. Mixed paths select both graphs. A shipping change alone never pulls in an independent workspace. A standalone parser build uses the files in its own package without syncing them or publishing anything. The short library aliases also include `cargo source`, `cargo ir`, `cargo value` and `cargo builtins`. Use `cargo vm-all` for all VM tests. The selector runs all package tests on a source edit and groups selected consumers in one Cargo process. A direct integration target edit selects that test only. Changes to shared helpers under a tests directory select package tests without rebuilding consumers. Use the full gate before integration. There is no build script running Git or Python in the normal Cargo path. The optional tooling uses Python 3.10+.

The toolchain file requests a minimal installation to keep initial setup small. Use `rustup component add rustfmt clippy` for formatting and linting. Install cross targets separately. A compatible newer toolchain can be checked with an explicit Cargo toolchain override. Changing the compiler invalidates its affected artifacts.

## Optional CLI providers

The workspace CLI includes core Temporal and has no dependency on the
optional provider packages. The provider CLI shares its command parser,
source compiler and RVBC decoder. It has a separate Cargo workspace and
lockfile. Use a distinct target directory so both executables can coexist.

```sh
cargo build --release --locked --offline -p ruvex-cli
cargo fetch --locked --manifest-path extensions/cli/Cargo.toml
cargo build --locked --offline --release --manifest-path extensions/cli/Cargo.toml --features full --target-dir target/providers
target/providers/release/ruvex "new Intl.DateTimeFormat('en',{year:'numeric'}).format(Temporal.PlainDate.from('2024-01-01'))"
```

| Provider CLI feature | Services configured before execution |
| --- | --- |
| `default` | Core behavior |
| `intl` | [ICU4X locale services](../extensions/icu4x/README.md) |
| `temporal` | [Temporal provider](../extensions/temporal/README.md) |
| `full` | Both providers |

Run `ruvex --providers` to inspect the external providers selected by
the executable without running guest code. When retaining multiple profiles,
give each one a separate target directory. If `CARGO_BUILD_BUILD_DIR` is set,
use a distinct build directory for each profile as well. They share the same executable
name, so switching profiles in one directory can leave a different binary
at the expected path even after a successful incremental build. The core CLI prints
`{"intl":false,"temporal":false}`. The second field refers to the optional
Temporal provider. Core Temporal operations remain available without it.
Embedding hosts can query `Task::has_locale_provider()` and
`Task::has_temporal_provider()` for each task independently. Compiling a
provider feature alone does not attach it to a task.

The CLI supplies its wall clock to each profile. Provider selection is a
build choice. Scripts, standard input and `run` use the same selection.
Compilation and disassembly do not install services or embed provider data
in the image. A script using optional APIs needs a host that provides them
at execution time. An existing RVBC file can run unchanged across capable
hosts. Use `cargo test --locked --offline --manifest-path extensions/cli/Cargo.toml --features full --test providers --target-dir target/providers`
to check execution with both providers, including stripped images and fuel
exhaustion.

## Select a short unit test cycle

Use `--unit` with `test` or `impact` when iterating on shipping source files. The selector groups the chosen libraries and binaries into one Cargo command. A VM edit runs a single library target. Adding `--affected` includes the engine library and the CLI binary. Explicit integration test paths still run their selected targets. Editing a shared test helper selects the complete package test suite. Selection for independent tool workspaces is unchanged.

```text
python -B tools/workspace.py impact crates/vm/src/initialization.rs --unit --affected
python -B tools/workspace.py test crates/vm/src/operations.rs --unit --affected
python -B tools/workspace.py test crates/engine/src/library.rs crates/engine/tests/bigints.rs --unit
```

The last command links the engine library tests and the BigInt integration target. Omit `--unit` to use the normal package tests. The workspace, isolated-package and release checks retain their full scope.

## Predict an edit before building

```text
python -B tools/workspace.py impact crates/compiler/src/control.rs
python -B tools/workspace.py impact crates/engine/tests/scripts.rs
python -B tools/workspace.py impact crates/flow/src/lib.rs tools/dispatch/src/main.rs --affected
```

The JSON report uses locked, offline Cargo metadata. It runs no build and reads no target cache. With no paths it uses the current Git change set. Before the first commit pass explicit paths to avoid treating every untracked shipping file as a change. The report shows the packages needed for a fresh local target, the warm targets affected by a source edit locally and in a workspace build, and exact local check and test commands as argument arrays. For a compiler-only edit the local rebuild is compiler. The workspace also rebuilds engine and CLI. A change only to scripts.rs selects one integration test and invalidates no shipping library.

Edits to the root README, contribution guide or docs directory select no Rust targets. An edit inside a crate remains local to the crate even for Markdown, since the crate can embed it. Unknown root inputs still select all shipping packages.

These are conservative package sets under unchanged toolchain, feature and profile settings. Build scripts, changed environment, absent artifacts or an incompatible cache can change actual work. A test binary is not a production library. Separate development workspaces appear under `other_workspaces`. For explicit paths the `check_commands`, `build_commands` and `test_commands` arrays also include the selected tool manifests. The `--affected` flag includes consumers in these commands. The `local_commands` field always describes the direct shipping check. Git discovery never schedules a tool workspace. Use `--plan` on a build, check or test to preview the corresponding Cargo commands. This distinction avoids coupling their manifests to ordinary builds.

## Physical layout

The repository uses a virtual Cargo workspace for the engine and CLI. The [standalone expression parser](../release/ruvex/README.md) under `release/ruvex` has its own workspace and lockfile. Default builds leave it untouched. Infrastructure with a large dependency tree (including Test262, external engines, benchmark data, visualization and fuzzers) lives outside the runtime graph. See [Cargo workspaces](https://doc.rust-lang.org/cargo/reference/workspaces.html), [resolver behavior](https://doc.rust-lang.org/cargo/reference/resolver.html) and [profiles](https://doc.rust-lang.org/cargo/reference/profiles.html).

```text
Cargo.toml, Cargo.lock            shipping workspace, explicit members
.cargo/                          short everyday commands
crates/
  source/                        text, diagnostic spans, identities
  identifier/                    Unicode identifier and group name decoding
  syntax/                        lexer and parser
  ir/                            expression regions and register destinations
  flow/                          control-flow simplification and relocation
  image/                         standalone verified image codec and disassembler
  bytecode/                      register format, verification and cost contracts
  compiler/                      lowering, scheduling, emission
  buffer/                        unshared byte storage and view layouts
  regexp/                        ordered UTF-16 pattern search and reusable scratch storage
  integer/                       fallible magnitude operations, conversions and work budget
  value/                         opaque values and typed handles
  object/                        own keys and complete data descriptors
  heap/                          roots, strings, objects and collection
  vm/                            execution and suspended state
  intrinsics/                    built-in algorithms
  engine/                        public instance and host orchestration
release/ruvex/                   independent distribution workspace
apps/cli/                        command-line host
tools/                           dependency checks and external evaluation
  dispatch/                      separate workspace for register cost and timing
docs/                            architecture, build and measurement guides
```

These are ownership boundaries. Create a package when its first executable contract or real implementation lands. Do not add empty compilable shells to give the impression of progress. Avoid crate-per-opcode granularity.

## Maximum direct dependencies

| Consumer | Permitted first-party dependencies |
| --- | --- |
| source | none |
| identifier | none |
| syntax | source, identifier |
| ir | source |
| bytecode | none |
| flow | bytecode |
| compiler | source, syntax, ir, bytecode, integer, flow |
| value | none |
| integer | none |
| regexp | identifier |
| buffer | none |
| object | none |
| calendar | none |
| heap | calendar, buffer, object, value |
| vm | value, heap, bytecode, integer |
| intrinsics | value, heap |
| engine | calendar, integer, source, value, heap, compiler, bytecode, vm, intrinsics, regexp |
| image | bytecode |
| cli | engine, image |
| c, wasm | engine |

The arrows below point from a consumer to a dependency. This high-level view omits redundant direct edges listed in the table.

```mermaid
flowchart TD
    Cli[CLI] --> E[Engine]
    C[Optional C ABI] --> E
    W[Planned WASM host] -.-> E
    E --> Compiler
    E --> VM
    E --> Intrinsics
    Compiler --> Syntax
    Compiler --> IR
    Compiler --> Flow
    Flow --> Bytecode
    IR --> Source
    Syntax --> Source
    Compiler --> Bytecode
    Heap --> Buffer[Buffer storage]
    VM --> Integer
    Compiler --> Integer
    VM --> Bytecode
    VM --> Heap
    Heap --> Object
    Heap --> Value
    Intrinsics --> Value
    Intrinsics --> Heap
    VM --> Value
    Cli --> Image
    Image --> Bytecode
    subgraph Independent
        QA[Black-box tools]
    end
```

First-party packages use the ruvex prefix. Bytecode constants are portable descriptors with no GC pointers or runtime crate types. Source identities cross the executable boundary as bounded numeric indices. Heap function records reference immutable code by opaque ID. The VM reports requests containing rooted argument ranges and continuation IDs. The engine drives requests through a small concrete dispatch interface. Intrinsics return results or a request for a guest call, avoiding a VM ↔ built-in dependency cycle. Root ownership stays in the calling agent. Engine tests exercise the cross-crate contract. Leaf tests use hand-built local data and never depend back on the engine or CLI. Dev and build dependencies are also checked. Test runners must use subprocesses for external comparisons.

## Fast edit loop

- Plain cargo check and cargo test at the root select VM and bytecode. Change to the matching crate directory to focus on one member. Use package-specific commands for parsing, GC and other leaf work. Integration and release commands always specify the workspace or an explicit product.
- A standalone build of the VM must not compile syntax, compiler, intrinsics, engine, C, WebAssembly, CLI or benchmarking code. A parser-only build must not compile bytecode, VM, heap, engine or shipping binaries. An edit confined to intrinsics must not invalidate VM code.
- Use the pinned Rust toolchain, resolver 3, an explicit lockfile and no network during repeatable offline builds once dependencies are fetched. Share a target directory per workspace for a given toolchain, profile and flags. Cross-target artifacts are automatically separated. Isolate instrumentation, PGO and destructive clean-build experiments. Never clean the daily cache to time a build.
- Incremental, unoptimized development and tests with reduced debug information. Provide a separate full-debug profile. Do not set global target CPU, linker, linker plugin, rustflags or build-script environment changes. Default Release has no explicit cross-crate LTO or PGO overrides. Tune an isolated profile only after measurements.
- Avoid public generics over the entire interpreter and heap. Use concrete slice APIs and opaque IDs at stable seams. Keep cold diagnostics out of generic paths. Evaluate small inline helpers with code size and rebuild data. No mandatory procedural macros, build scripts, code generators, generated timestamps or C toolchain dependencies in leaf packages.
- Keep std, diagnostic tracing, external libraries and C ABI opt-in. Core uses no_std plus alloc. Optional features are additive. Compile lean packages in separate cargo invocations so another selected member cannot silently enable std. Keep common features stable while editing.
- CI runs forced package selection, workspace checks, per-package feature isolation, full tests, documentation tests, lints and target builds. A green default build is not the workspace gate. Check the actual Cargo metadata graph and compile traces, including unexpected feature fan-out. Measure fresh target, no edit, leaf body edit, public interface change, unrelated edit and final link time. Count dirty packages, compiler processes, wall time and artifact bytes. Report checkout and dependency-fetch time separately.
- Regressions that pull a forbidden crate into a daily command are blockers independent of elapsed time. Keep package edits local to their reverse dependency cone. Investigate repeatable increases over 10% in median incremental wall time on the same machine, reporting the absolute cost too. This is a triage threshold, not a guarantee for all systems.

Every new production package must repeat the graph and incremental tests as its code arrives.

## Selecting a method table edit

The runtime resolves library methods through the intrinsics package. Check the changed library first and then include the reverse dependencies that execute the methods.

```text
cargo builtins
python -B tools/workspace.py impact crates/intrinsics/src/realm.rs --unit --affected
python -B tools/workspace.py test crates/intrinsics/src/realm.rs --unit --affected
cargo iterators
```

The command with `--unit` omits integration targets unless a selected path names one. Use `cargo verify` for full workspace tests. The [evaluation tools](../tools/README.md) build separately.

## Validation levels

Run from the checkout root with the pinned toolchain. Use a repository-local ignored target directory, Cargo home, build directory and temporary directory. Set CARGO_NET_OFFLINE=true. Use a fresh output directory per run. The level selector prints commands before execution and elapsed seconds and exit status per completed command. Pass --plan for inspection. Without paths it reads staged, unstaged and untracked changes. The default `python -B tools/validate.py` selects affected Rust consumers and relevant Test262 groups, or tool tests for validation scripts and documentation. Empty trees require no work. Unknown impact and deleted Rust files escalate to L3. The explicit numbered modes retain conservative fallback. Use `python -B tools/validate.py auto crates/calendar/src/lib.rs --plan` to preview a selection.

Place the pinned tests.tar.gz and matching cases.jsonl under target/work/test262 for focused checks. Optionally extract a successful conformance-summary artifact into its baseline subdirectory. Missing inputs are reported as deferred to CI. With no baseline, local semantic outcomes are diagnostic. Realm and host changes select linked tests containing `$262.createRealm` across directories. Binary storage and waiter changes select Atomics, SharedArrayBuffer, ArrayBuffer, DataView and TypedArray. Weak reference, collection, and job queue changes exercise WeakRef, FinalizationRegistry, WeakMap, WeakSet, and Promise together. Number wrapper changes include the Number suite. Script binding and dynamic entry changes include global code, identifier resolution, eval, and lexical, variable and function declarations. Calendar changes exercise the entire Date and Temporal directories, including namespace and Now tests, syntax edits exercise identifiers, ASI and whitespace, and VM changes exercise object access and calls. The selection in tools/validate.py is a feedback aid. Every mainline revision still needs the full matrix.

| Level | Entry | Work |
| --- | --- | --- |
| L0 | `python -B tools/validate.py 0 crates/calendar/src/lib.rs` | Local type check |
| L1 | `python -B tools/validate.py 1 crates/calendar/src/lib.rs` | Owner tests or a selected integration target |
| L2 | `python -B tools/validate.py 2 crates/calendar/src/lib.rs` | Reverse dependency tests and applicable host-memory profiles |
| L3 | `python -B tools/validate.py 3` | Local workspace matrix, isolated checks, auxiliary tests, CLI and documentation. Run the CI checks for differential suites, lint and target checks as well. |
| L4 | Check workflow on pull requests, weekly schedule, manual dispatch and published releases | Full matrix including native and WASI execution, frozen suites and build audits |

Use `python -B tools/workspace.py impact --affected crates/calendar/src/lib.rs` to inspect the graph. For a single familiar target use its Cargo alias directly. Avoid repeating the same target through both entry points. Every pull request runs the shipping checks, full inventory and image execution jobs. Superseded pull requests are cancelled.

## Acceptance and cost

Branch pushes do not trigger Check directly. Pushing commits to an open pull request still triggers its pull request checks. To validate a specific mainline revision, run **Actions → Check → Run workflow** on `master_dev` while that revision is at the branch tip. Check also runs weekly and when a release is published. The acceptance job checks all required results, including the merged ledger. Fix failures first and verify the replacement revision. Only a green acceptance job closes a stage.

The latest earlier successful manual or scheduled run on `master_dev` supplies the comparison artifact. Historical successful push runs on that branch remain eligible. Missing or expired artifacts, pin changes and incomplete ledgers fail closed. Preserve an approved baseline before changing the pin. The trend report contains the last 30 measurements and exact regressions and gains. A new fault cannot be offset by another gain. Known mismatches remain visible. The workflow retains this artifact for 90 days subject to repository limits.

CLI trend samples include process launch, compilation and execution of a verified integer loop, with one warmup and seven timed runs. Job wall time includes runner setup. Rounded minutes by OS count only jobs completed at inventory time. Check the final Actions usage view for actual consumption and account allowances. macOS and Windows capacity is reserved for platform-specific execution and shipping checks. The eight Linux partitions share a single host build. Parallel execution reduces latency while adding setup and artifact transfer overhead. Keep fixed-hardware performance gates separate.

## Resource diagnostics

The conformance host uses a one-million-unit execution slice, an 8 MiB managed heap and a 4 MiB per-unit source limit for scripts, helpers and modules. The aggregate compilation budget is 5 MiB so a full-sized guest can share the program with up to 1 MiB of helpers. The 64 KiB retained function and class limit and separate resource module transport limits still apply. These settings belong to the Test262 adapters. Other embedders retain their existing defaults. Use the same binary input packets with `--resume` to measure up to eight slices on a single task. The first two output fields are status and offset. The four additional fields are the first paused instruction, number of resumptions, maximum sampled depth and consumed fuel.

Use `--fuel-only` to replay up to 64 slices with the primary source, heap and collection limits. It reports peak charged heap bytes and collection count in addition to the resume fields. Keep these diagnostics out of the acceptance ledger.

For exhaustive input sweeps still paused after 64 slices, the host accepts `--long-fuel` for up to 256 slices with the same non-fuel limits. Compare the first paused instruction with the shorter replay. This diagnostic cannot replace a primary result.

For a pinned run, `python -B tools/conformance/resume.py ARCHIVE INVENTORY CANDIDATE HOST OUTPUT --fuel-only` checks the first paused instruction against the primary ledger. It writes `fuel-only.jsonl` and `fuel-only.json` separately from the eight-slice continuation report.

The provider comparison records one coverage path per test mode in `coverage_paths`. A failure shared by the core and bundled hosts still fails verification unless the bundled host demonstrates a match in the corresponding source or fuel replay. Only an explicit locale request with an unavailable host can defer to the separate locale inventory. Deferred modes do not count as matches. The locale job must negotiate every requested tag and verify every tagged mode. Primary results remain unchanged.

Use `--standard-source` to replay with the engine's standard compilation budgets, including helper preflight. This profile keeps the original heap and single execution slice. Report its results separately from the compact reference ledger.

Use the host's `--source-only` option to reproduce the historical source diagnostic for units exceeding 64 KiB. It allows 256 KiB per source unit while keeping the 64 KiB limit on each retained function or class source span. This control retains its original 1 MiB aggregate limit, heap size, collection settings and single fuel slice. The output has the same eight fields as `--fuel-only`.

Compare with `--source-functions` to additionally allow retained function and class spans up to 256 KiB each. The aggregate retained text limit remains 1 MiB. Both source profiles preserve the primary heap, work and scheduling budgets.

On manual and scheduled runs on `master_dev`, the **Check** workflow automatically replays the full edition limit cohort when the trend gate finds a new non-Intl limit. The replay also includes newly limited non-Intl modes outside that cohort, selected by exact path and mode from the current trend report. The merged report lists those regressions together with newly limited edition modes in `regression_replays`. Intl remains in the independent provider comparison. For other investigations, enable **Replay resource-limited ECMAScript modes after the primary run** on a manual dispatch to diagnose the merged ledger. Eight parallel partitions reuse the same host, input archive and index. The replay runs even if the subsequent trend gate rejects the primary results. The separate `conformance-diagnostics` artifact contains the verified replay ledger and summary. Supplemental matches never replace primary results or clear an acceptance failure.

Replay historical resource limits from a complete merged baseline with a fresh host.

```sh
python -B tools/conformance/limits.py ARCHIVE INVENTORY BASELINE HOST target/work/replay --status limit-work --status limit-storage --status limit-syntax
```

Omit the status filters to select all historical limits in the edition review.
For correctness checks, `--jobs 1` through `--jobs 8` select the number of
independent host processes. The default is one. Outstanding packets are bounded
to twice that number, and the ledger retains input order. Each case runs its
primary and supplemental profiles sequentially. Use serial runs for performance
measurements. Use
`--partition 0 128` for the first of 128 deterministic partitions and give each run
a fresh directory. Split slower groups further to stay within the 255-second replay
budget. The current primary outcome determines which additional profiles run.
`diagnostics.jsonl` records packet hashes and individual attempts. In
`diagnostics.json`, dispositions count each path and mode once, while supplemental
counts include every profile attempted. Unexpected outcomes take precedence over
matches and fail the command. These diagnostics never update acceptance totals.

When the ledger records a fuel pause, `--paired-fuel` first measures the
64-slice probe using the system clock throughout. It records the first
slice's clock reads and then runs a fresh single-slice task with those
inputs. This keeps compilation and replay time out of the measured wait.
The fresh task must consume the exact trace and reproduce the first pause
or the unpaused result, including its instruction position. A longer probe,
when necessary, still replays the first slice before returning to live time.
Each trace is bounded at one million readings and reset between packets.
The paired primary response appends the number of clock reads and the
range in milliseconds (maximum minus minimum) to the status and offset.
Independent primary inventory runs always use the system clock.
For the same driver, a new work or fuel limit must repeat at the original
instruction. A fuel retry with a changing clock may instead finish or
pause elsewhere. The report lists those differences in
`regression_replays.clock_variations`. Clock activity alone does not prove
causality. A change to another resource remains blocking.

The Check workflow builds the ICU4X conformance host twice, first without
the Temporal provider and then with it. The full Intl audit uses
`--all-intl --icu-only-host PATH` to run the same pinned packets after
both hosts negotiate all requested locales. The `icu_only` column records
the separate primary result. Only modes declaring the Temporal feature
may report an unsupported runtime in this column. For modes without that
feature both primary statuses and offsets must agree before any replay.
A fuel pause requires
an independent bounded continuation, with matching first pause, final
position, pause count and fuel when both hosts pause. Neither host may
lose a primary match from the default core. The CI comparison requires
both ledgers in the combined report with `--accept-intl`. Historical
reports without the second host show `unmeasured`.

The required `inventory` job runs `trend.py --split-intl` on the full
default-core ledger. Only transitions from unsupported to mismatch in
the pinned Intl scope go to the extension gate. All lost matches, new
limits and infrastructure faults remain core blockers in every scope.
The core still runs without Intl. Its standalone host tests require
`Intl` to throw ReferenceError. The raw regression list includes both
sets of modes. `intl_gate_count` records the assignment separately from
the core `blocking_count`. Without the split flag the strict standalone
trend check owns all regressions.

The required `intl-comparison` job runs `intl_compare.py --accept-intl`.
It checks both assignments and the entire Intl matrix, including modes
that the core still reports as unsupported. The combined ICU4X and
Temporal host must match every mode on the first slice. The ICU4X-only
host must also match on the first slice wherever it supports the
operation. Only Temporal metadata permits an unsupported runtime there.
Either gate can fail acceptance independently. Bounded continuations
and diagnostic profiles cannot satisfy either gate.

For newly limited modes the merged report separates a successful primary
retry from fuel continuations. An unresolved fuel pause fails the replay
check. After a work limit the metered literal lookup must match the
higher-work control on status, final instruction, first suspension,
pause count and fuel consumed. Increasing the work budget alone cannot
satisfy this check. If a fuel or work regression instead exhausts another
resource on retry, it remains blocked. Other historical limit types retain
their separate dispositions. Each verified diagnostic match in
`regression_replays.costs` records the mode, profile, total fuel, pauses
and fuel above the original one-million-unit slice. Primary retries have
no diagnostic counters. Compare costs only within the same profile.

To validate the complete selection, run the same command with a new output directory
and replace the partition option with `--merge PART_0 PART_1 ...`. Supply every
partition, including empty ones. The merger checks the baseline, runner and
executable identities, reconstructs each packet and expected probe sequence, and
recomputes dispositions once per mode. It does not execute JavaScript or combine
results produced by different builds.

After the diagnostic merge, `stability.py` runs three fresh single-slice
trials for every historical non-Intl resource limit in
`unsupported-50941831779.jsonl`, including modes that passed this time.
It checks the driver against the merged primary ledger. Every historical fuel
limit that still pauses for fuel or now matches gets an independent
paired clock probe, even when all three trials agree. It must complete
with the expected outcome using at most fuel continuations. Changes in
pause position or between a match and a fuel pause require a nonzero
clock range. The recorded clock measures that
probe alone. Other status changes fail the diagnostic check. Results are
stored separately in `stability.json` and cannot clear the trend gate.
With `--replays DIRECTORY`, CI checks current fuel and work regressions
in this cohort against an independent merged diagnostic run. Packet and
driver identities must match. Reported costs include the first pause,
final position, fuel and pause count for each profile. Different costs
require clock movement in both probes and successful execution using
only the original work policy and fuel continuations. Such variation
does not clear the primary limit.

The Intl comparison also follows former helper limits through their
current core statuses so that clearing a source limit alone does not
count as a passing test.

To separate native work exhaustion from the first fuel pause, replay the same packet with the following profiles. All use the primary 8 MiB heap, collection settings and source limits. Diagnostics return the eight fields described above. The primary run still returns two fields.

| Native work policy | One slice | Up to 64 slices |
| --- | --- | --- |
| Default | No flags | `--fuel-only` |
| Raise the shared work allowance to 512 million | `--work-only` | `--fuel-work` |
| Charge bounded literal cache hits at the original allowance | `--lookup-only` | `--fuel-lookup` |

Compare within one column to isolate native work policy. Compare within one row to isolate resumptions. A transition from `limit-work` to `limit-fuel` identifies a second constraint. Keep both statuses in the diagnostic record.

Compare `--extended` with `--extended-work` to isolate native work exhaustion. The latter changes only the shared work allowance from 64 million to 512 million units per task. By default, repeated regular expression searches charge the logical source length even on cache hits. A diagnostic success does not change the primary result or measure elapsed time.

Use `--extended-lookup` to compare against `--extended` with the same 64 million units. This diagnostic opts into `Task::set_metered_literal_hits(true)`. A resident immutable regular expression literal pays up to eight units for a lookup instead of its full source length. Matching still consumes work. Dynamic patterns, cache misses and evicted literals retain full source charges. A collection retry that refunds work discards cached patterns in this mode. Results depend on cache residency and stay outside the acceptance ledger.

For separate large-input experiments, `--extended` permits up to 64 slices, a 64 MiB managed heap and 256 KiB per standalone script without a module graph. It requests tracing after 8 MiB of net heap growth. Use `--extended-entries` for an otherwise identical run with a 256-entry collection interval instead. Both append peak charged heap bytes and collection count. Charged bytes exclude native process overhead. Supply complete packets followed by EOF. Keep these measurements separate from the primary ledger and the eight-slice replay.

### Separate input construction from regular expression execution

Run an independent diagnostic on a range of Unicode code points with

```sh
python -B tools/conformance/range_cost.py HOST --points 1000000
```

Each stage starts a fresh task. The first fills a dense array in chunks, the
second also converts those chunks to UTF-16, and the third tests the resulting
string with a Unicode regular expression. The diagnostic validates output
length and match success. Use values from 1 through 1114112, including 65537
to exercise a partial chunk and a supplementary character.

`used` counts cumulative VM fuel. `delta` subtracts the previous stage's
fuel. It includes any differences in generated instructions and does not
measure native matcher work or elapsed time. `peak` is charged heap bytes.
These runs use `--fuel-only` and never contribute to acceptance totals.

For a timing series, add `--trials 16 --matches 8`. Trials rotate the three
stages and keep the same input packet hash for each stage. Only the last
stage repeats the test against the constructed string. Each `process_ns`
sample includes process startup, compilation, execution and packet exchange.
The median is cumulative per stage. Subtracting independent process times
cannot isolate a single match. Compare identical stages, counts and hashes
across builds. A changed diagnostic counter within a series stops the run.

## Reuse and evidence

Cargo owns incremental reuse in a single checkout. CI distributes one Linux release executable within the same workflow run. The build identity includes the checked-out tree and lockfiles, toolchain, runner OS and architecture, profile, features, build flags and environment. Do not reuse native artifacts across worktrees or runners with unverified identity. Re-run tests even when the build is fresh. Source paths, native linkers and ambient environment make cross-worktree target sharing unreliable. Avoid persistent pass-result caches.

For daily image iteration append `--cache target/work/images-cache` to the portable producer. The compiler executable digest captures compiled inputs, dependencies and features. Platform, execution settings, image implementation, compile arguments and source text also enter the key. Corrupt entries are rebuilt. Use trusted caches only. Omit the option for full end-to-end production. Always verify every image. CI distributes that single uncached set to Windows, Linux, macOS and WASI. A cross-build alone does not establish execution.

For the pinned conformance runner append `--partition 0 2` and `--partition 1 2` to separate invocations with distinct output directories. Use identical binaries and inputs. Each partition checks all source hashes and includes all modes of its selected scripts. Combine with `python -B tools/conformance/merge.py INDEX OUTPUT PART_A PART_B`. The normal incomplete-conformance exit codes apply. Check summary counts for timeouts and unrun scripts. For incomplete partitions run `python -B tools/conformance/retry.py ARCHIVE INDEX HOST PART_A RETRIED_A` and supply the new directory to the merger. Only timed out and unrun records are eligible within the same validation run. Keep original evidence. Changes to the inventory, runner, host or input ledger invalidate reuse. CI uses eight parallel partitions, retries incomplete partitions once and retains the validated aggregate. Semantic differences are reported separately from infrastructure errors. Compare the merged ledger with the unpartitioned baseline.

Keep build probes isolated. The workflow retains raw observations and audit JSON for 30 days. Compare matching platforms, toolchains and scenarios, separating fresh, unchanged and edited builds. Use repeated paired measurements for performance claims. A single CI sweep checks invalidation only.

### Host request lifecycle measurement

Run `cargo run --release --offline --locked -p ruvex-heap --example host_requests`
on an idle machine. Each CSV row measures 32,768 Promise allocations, request
registrations and out-of-order settlements after a 1,024-request warmup.
Collection runs between batches outside the timer. Divide elapsed nanoseconds
by the request count. The retained byte count covers the reusable request
table only. This probe excludes JS execution, C callbacks, I/O and scheduling.

### Test262 development baseline

Only pushes to `master_dev` compared with successful run 50941831779 may
defer the 2,407 previously unsupported modes observed in run 51428894769.
The inventory matches the exact test path, mode, outcome and host status.
Lost matches and unexpected faults still block acceptance. Deferred cases
remain in the ledger, coverage denominator and diagnostic replay.
The exception expires when the successful baseline advances. Remove the
inventory and development switch then. Run the comparison without
`--development` for strict checks against the original baseline.

### Native heap diagnostics

Run on an idle host with a repository-local Cargo target directory.
Use the platform executable suffix where required.

```sh
cargo build --manifest-path tools/measurement/Cargo.toml --locked --offline --release
python -B tools/op_native.py target/release/ruvex-measure
```

Two warmup processes precede 16 measured processes alternating forward and
reverse case order. Each case starts with an empty heap. The timer covers
allocation, tracing with half of the handles rooted, collecting with no roots,
and refilling the same heap in separate intervals. The tool verifies retained
payloads outside timed regions and checks that the refill reuses arena slots.
A dense case includes 16 numeric stores per buffer. Array and object cases
use empty containers. Text lengths are UTF-16 units and integers use four limbs.

The JSON receipt contains raw nanoseconds, medians, the executable digest
and engine accounting for each size. Heap charges exclude host allocations
such as the root vector. Zero live bytes can coexist with retained arena
capacity. Refill timing includes warm allocator and cache effects. Compare
these measurements separately from process memory and JavaScript throughput.

For an allocation change, save the previous measurement binary before
rebuilding with the same toolchain, profile and disabled shortcut features.
Pass the previous executable as `--baseline` and the candidate as the positional
argument. Append `--validation` for aggregate holdout timings. The native probe
links the heap and VM directly. Enable the corresponding dependency features
in both builds and record the feature list alongside the receipts.

The paired probe alternates executable order (AB, BA, BA, AB) while reversing
case order every other round. A is the baseline. Both binaries must agree on
all accounting counters, including warmups. Use separate single runs to
investigate intentional accounting changes. Sample arrays list the baseline
first. Ratios divide candidate time by baseline time within each round.
A win requires 12 of 16 faster rounds and a median ratio below one.
A regression requires 12 slower rounds and a median ratio above 1.05.
Any zero duration leaves that interval unscored.

Use `--scopes` for lexical environments with 0, 1, 8 and 32 local cells.
Each width runs in a separate process so one size class cannot warm the
allocator for another. The normal counts are 64, 1,024 and 16,384 environments.
The validation run uses 2,054 environments and retains alternating handles.
Creation, collection with half the roots, full release and refill are timed
separately. Heap bytes and allocation counts describe logical entries, not
system allocator calls. A parent stored inside its arena entry still pays
the full binding charge and is traced like the first slot of a directory.
Use the closure and tail-call probes to measure the cost of linked parents
and argument transfer separately from this parentless storage test.

Use `--fields` to measure object allocation with initial property definitions.
The nine cases cross 4, 32 and 128 fields with named, numeric and mixed keys.
Each timed interval starts with prepared UTF-16 spellings and creates 256
objects. The probe checks the surviving descriptors after collection outside
the timer. The validation workload uses 514 objects, descending insertion
order and strided survivors. Both modes support `--baseline`. Initial definitions
reject duplicate properties. These results do not measure general JS literal
creation or assignment to existing properties.

### VM dispatch coverage

Build the host twice using separate target directories. Use the same pinned
Test262 archive and index as the conformance job. Add the executable suffix
required by the host platform.

```sh
cargo build --locked --offline --release --manifest-path tools/conformance/host/Cargo.toml --target-dir target/control
cargo build --locked --offline --release --manifest-path tools/conformance/host/Cargo.toml --target-dir target/profile --features dispatch-profile
python -B tools/conformance/dispatch.py target/profile/release/ruvex-conformance target/work/input/tests.tar.gz target/work/input/index/cases.jsonl --reference target/control/release/ruvex-conformance --partition 0 64 --require-all
```

The diagnostic build counts dispatcher entries per task after the harness.
The normal profile can fold adjacent instructions into one entry. The
single-word profile resumes with one unit of fuel at a time, preserving
the total allowance. It constrains lookahead without disabling all native
optimizations. Neither profile provides production timing. The ordinary
control must agree with the normal profile on status and offset, and with
the single-word profile on status. Only matched executions contribute
witnesses. The first partition also runs independent assertion scripts,
reported separately from Test262. Instruction coverage does not establish
branch coverage or ECMAScript conformance. The default VM has no counter
fields or dispatch increments.

### JavaScript operation suites

Select one suite with `--suite` on `tools/op_baseline.py` or
`tools/op_resident.py`. Each suite pins its own sources, order and answers.

| Suite | Scored cases | Controls | Scope |
| --- | ---: | ---: | --- |
| frozen (default) | 33 | 3 | Original fixed scorecard |
| primitives | 48 | 0 | Primitive conversions, numeric edge cases, UTF-16, arrays, properties and calls |
| conversion | 10 | 0 | Numeric identity calls, signed and wide integer conversions, binary64 rounding |
| division | 10 | 0 | BigInt quotient and remainder, signs, power-of-two and multi-limb operands |
| boa | 3 | 0 | External string concatenation, prototype chain and property access scripts |
| combined | 8 | 0 | Mixed numeric, record, event, parser, array, class and call workloads |
| decimal | 5 | 0 | Number formatting for positive and negative fractions, small integers and both exponent directions |
| callbacks | 12 | 0 | Native filters, guest reductions and strict tail calls at sizes 4, 16 and 64 |
| arguments | 32 | 0 | Direct and bound calls, fixed and spread inputs, formal parameters and arguments objects |
| lookup | 12 | 0 | Named and indexed reads, inheritance, global bindings and mixed workloads |
| writes | 12 | 0 | Property writes, dynamic keys and shared upper-level controls |
| fallback | 12 | 0 | Missing name and integer reads with plain and custom prototypes |
| scaling | 18 | 0 | Six array stages at input sizes 4, 16 and 64 |
| holdout | 6 | 0 | Independent validation only |
| builtins | 32 | 0 | JSON, collections, iteration, descriptors, strings, regular expressions and functions |

The arguments suite supplies a leading value and 1, 8, 32 or 128 additional
values. Each size crosses three independent choices. The first value is
passed directly or bound, the remaining values are written explicitly or
spread, and the function reads the endpoints through formal parameters
or `arguments`. All eight combinations prepare the same array at each size.
Compare matched combinations within a size. Timings include setup and cannot
be attributed to a single VM instruction.

Measure each complete script including setup and result checks. The fixed
operation groups use 32 loop iterations. Arguments, combined, lookup, writes, fallback, scaling and holdout scripts
have individual work sizes and report a null shared iteration count. Each
supplemental suite requires build receipts. Supply the candidate, QuickJS-NG,
Boa and V8 adapters in that order, optionally followed by a frozen candidate
for isolated comparison. The isolated runner rotates engines over 16 paired
rounds and creates eight two-round directories. Reverify with the same
suite, adapter stems and all eight directories after `--verify`. Resident
runs are diagnostic only. Keep denominators separate across suites and
never mix resident requests with independent-process measurements.

Use the same `--suite` option on `tools/op_history.py` and
`tools/op_incremental.py`. Each suite has an isolated evidence database,
retest schedule and sample rotation. The legacy default database stays
associated with the frozen suite. Imported results cannot extend a pass streak.

To inspect two runs, use
`python -B tools/op_trend.py PREVIOUS CURRENT --suite primitives`.
Both directories must contain complete, verifiable trial data with the same
reference binaries, environment and suite. This report compares independent
session medians. Only the within-session candidate versus frozen binary
pairs determine regressions. RSS describes the adapter process.

The combined suite reuses the indicated general scripts. Report it separately
and never count the same script twice in a pooled score. The holdout uses
distinct validation scripts and reference results. Use a full isolated run
after selecting a candidate. Do not train or tune against holdout results.

The fallback suite holds the expected result at 200 missing reads per script.
Plain receivers occupy 0, 5, 50, 95 or 100 percent of the input. The two
half-and-half cases compare clustered and alternating order. These are input
fractions, not measured internal hit rates. Compare each case with its paired
baseline. Differences between cases include prototype traversal and setup.
Attribution to an individual guard requires a separate disabled-guard build.

Use `python -B tools/op_scale.py DIRECTORY` on a verified scaling run.
Each point includes setup and checksum. The literal, factory and filter cases
use the original input length. Map and reduce use its odd half. Pipeline
times cover all stages in a single script. Standalone stage times do not
add up to pipeline time. The median log slope describes sensitivity over
these three sizes only. It does not prove asymptotic complexity.

For `--suite boa`, point `RUVEX_BOA_SCRIPTS` at the
[Boa benchmark scripts](https://github.com/boa-dev/boa/tree/337a3668a0dc86dd401ea20906e782249a64a228/benches/scripts)
for generation and verification. The runner checks each input digest before
reducing the iteration count and wrapping the result. It checks the combined
digest of the transformed scripts and answers separately. Do not pool these
three reduced inputs with the full upstream benchmark suite.

### General execution checks

Apply the [P0–P6 optimization policy](evaluation.md#core-optimization-policy).
The checks below flag reproducible regressions against the previous build.
A diagnostic failure still needs review. External win counts carry no quota.

Use ordinary Release builds and the same measurement settings. For each change
record the shared operation, measured bottleneck, algorithmic cost, allocations
and lookup count. Check scaling at several sizes. Prefer removing repeated work
from all callers before adding guards. Test equivalent programs with different
values, shapes, insertion orders and input sizes.

Run `python -B tools/rvbench.py general COMBINED FALLBACK HOLDOUT` with three
complete isolated result directories. Each must include the same fifth reference
binary. The command verifies raw rotations and receipts, rejects mixed builds
and fails for any case over 5% slower in the paired median with at least 12 of
16 slower pairs. A transfer signal requires a median below parity and at least
one stable win in each of combined and holdout. It is descriptive only.
A clean regression check alone cannot establish an improvement. A localized
improvement needs replication on a separate workload exercising the same
operation. Keep external engine ratios separate from paired improvement.

For a guarded change repeat the comparison with the general build as the fifth
reference. Also compare general against its parent and the shipping candidate
against the frozen baseline. Report these separately. Use a build-time ablation
or separately built revisions. Verify hit and miss counts independently of
timed builds. Include side effects, exceptions, prototypes, aliasing and
resumption boundaries where applicable. Reject semantic differences. Check
binary size, memory, GC and p99 separately before accepting a specialization.
When evidence is missing, retain the general implementation pending review.

#### Independent inputs and paired ablation

Run `python -B tools/rvbench.py coverage` for registered script counts.
The primary development groups are primitives, builtins, combined, and the
union of conversion, division, fallback and scaling. The historical frozen
scorecard is separate. Never remove cases to meet a percentage. The reserved
groups are holdout-l2, holdout-l3, holdout and holdout-l5 respectively.
Counts include size variants. Distinct source strings do not imply independent
algorithm families or executed tests. Unverified layers remain open. Preserve
all correctness tests. If a reserved input directs tuning, retire its entire
family to development and pin fresh independent inputs before comparing again.

Use `python -B tools/rvbench.py isolated OUTPUT CANDIDATE NG BOA V8 BEFORE --suite GROUP`
for each full paired measurement. Raw trials stay local. Reserved suites
exclude partial scheduling, resident diagnostics, priority selection and
per-case trend output. Do not inspect their individual timing data for tuning.

Run `python -B tools/rvbench.py ablation GENERAL SPECIALIZED TOTAL` with three
directories, each containing combined, fallback and holdout subdirectories.
Use the general build against the immediate parent, specialized against general,
then specialized against the same parent. Keep the same reference binaries
and environment. The check links executable hashes and rejects incomplete or
unrelated comparisons. It requires a transfer signal for both the incremental
and total effects and no stable regression in any arm. This is a conservative
performance check. It does not verify the source-level scope of a change,
semantic equivalence, memory use or tail latency. Check those independently.

#### Native validation

Run `python -B tools/rvbench.py native BINARY` on the release measurement
binary. Repeat with `--validation` to retain alternate slots instead of a
contiguous prefix at a different allocation count. Six independent payload
cases report aggregate times and memory accounting. Use `--layout` with and
without `--validation` for four primary register assignments and one reserved
assignment with a different loop length. Each mode alternates execution order
over two warmups and sixteen measured rounds. Layout timings sum all assignments
in that group. Do not compare totals across different group sizes. Resuming
at every word includes host reentry and budget checks. It does not measure
a plain interpreter with specialization disabled. Layout coverage applies
only to the numeric loop and complements the full dispatch inventory.

#### Dispatcher ablation

Use `python -B tools/rvbench.py build ruvex --unfused` for an isolated
release adapter under `target/unfused/release`. The normal adapter remains
in the default release directory. The diagnostic receipt has a separate
fingerprint and a version suffix. It cannot replace the frozen build.
Use separate isolated sessions with the same references and machine settings.
Run both feature configurations through engine and VM tests.

This compile-time switch disables dispatcher instruction grouping, loop
regions, scalar call and getter shortcuts and literal batching. It retains
normal host entry, budget accounting, compiler lowering and single-operation
value and storage paths. It isolates dispatch fusion rather than proving that
every optimization is disabled. Do not use it alone to authorize specialization.

Run `python -B tools/rvbench.py fusion DIRECTORY --suite combined` after
building both adapters. Use a fresh ignored output directory for each run.
The tool checks both build fingerprints against the current sources and
rotates the two executables over 16 pairs. A ratio below one favors the
default configuration. This diagnostic cannot produce incremental pass
credits or substitute for a full external comparison.

Repeat the fusion measurement with `--reverse` in another directory.
Use `python -B tools/rvbench.py fusion-review FIRST SECOND --suite combined`
to check executable identity, workloads and actual rotation in both runs.
The command exits nonzero when the same case exceeds the regression threshold
in both orders. Binary bytes include the full adapter. The RSS ratio uses
process snapshots, not peak memory, heap accounting or latency percentiles.

#### General execution baseline

Build with `python -B tools/rvbench.py build ruvex --disable diagnostic-general`.
Use the adapter under `target/diagnostic-general/release` for both sides of
an optimization comparison. Pin the same disabled feature inventory, source
workloads and measurement settings. Refresh the control when the inventory
changes. Incremental measurements require this configuration by default.
Pass `--default-regression` only to check the shipping configuration separately.
The general adapter records a digest of the registered feature groups and
their forwarding edges in its build identity. Priority selection rejects
default, partially unfused, untagged and stale inventories. Older reports
remain available for historical review. This digest tracks registration,
not whether every guard in the source has been classified. The original
frozen adapter remains an external historical reference.

#### Property access and call costs

The `access` suite holds setup constant across nine loop bodies and three
trip counts (16, 64 and 256). Run `python -B tools/dispatch_probe.py
target/access.json RUNNER --suite access` with a diagnostic dispatch runner.
Use `--reverse` and a fresh output for the second order. The same suite is
available to `tools/op_baseline.py` for verified cross-engine comparisons.

For each trial the report subtracts the shorter script time from the longer
one and divides by the added iterations. It then subtracts the paired control
slope in that trial. Each interval reports the median and median absolute
deviation of both the slope and the contrast. Local addition is the control
for own reads and direct calls. Computed reads, one prototype hop, misses and
getters use own reads. Two hops use one hop, and method calls use direct calls.
The miss includes the explicit undefined check. Controls remove common setup
only approximately. Negative contrasts are retained. Differences can include
bytecode selection, tiering, collection and loop costs. Use whole-script
timings for the scorecard and the contrasts for investigation.

#### Temporary key storage

Use the dispatch runners with `--suite key-growth` to measure ascending,
descending, constant and mixed key lengths at 32, 128 and 512 reads.
Every lookup misses. Mixed lengths include keys above the retention limit.
Keep compilation and execution separate. These scripts include array setup,
iteration and prototype lookup, so measure buffer capacity changes separately.
Repeat with `profile-isolated` and both orders before attributing a difference.

For the four-engine `access` suite, `access_gaps` subtracts each reference
from the candidate within each trial before estimating slopes. Positive
values mean extra candidate time in ns per loop iteration. The `delta_ns`
field also subtracts the matched control slope within the trial. Inspect
both intervals and dispersion. Control effects may be negative, particularly
when a compiler eliminates loop work. These estimates do not count as wins.

Use `--suite parameter-spread` to compare fixed and spread calls with the
same array initialization and per-iteration mutation. Only the operands of
the call change within each pair. Spread includes iterator and list costs.

Use `--suite parameters` with `profile`, `profile-isolated` or the task
phase runner to investigate call regressions. Each script sums the first
and last of two, four or eight arguments over 500 calls. Compare direct
formal reads, a local array, rest parameters and both sloppy and strict
arguments objects. Each script includes construction and invocation.

Use `--suite access` with `profile-isolated` to repeat the same property
access inputs in separate processes. The hot timer includes task creation.
Use the task phase measurements below to separate setup from execution.
Compare the reported peak heap bytes, allocations and instruction counts
for every pair before attributing a timing change to lookup alone.

Use `--suite symbol-suffix` with both `profile` and `profile-isolated` to
compare first and last text hits and misses over 512 reads. The 27 cases
place 0, 16 or 256 symbols on an ordinary object, on a prototype holding
the text properties, or on its receiver. Compare each case to the same
case on the other build. Setup includes symbol creation, so differences
across counts alone cannot establish the cost of a lookup.

Use `--suite symbol-write` to measure construction separately from repeated
text lookup. Each script creates 16, 64 or 256 symbol properties and checks
the final property after insertion, repeated overwrite, deletion or a
rejected change to a fixed descriptor. The size sweep includes key creation.

Use `--suite symbol-position` to detect lookup bias by insertion order.
At each width (16, 64, 256) the script captures one key and reads it 512
times. Compare first, middle, last and absent keys individually. A change
of scan direction can improve the median while slowing earlier keys.

Use `--suite symbol-delete` to check whether short deletion timings survive
batching. Each invocation creates one set of keys and builds 32 receivers.
Compare first, middle, last and missing keys at widths 15, 16, 17 and 64.
The control reads the last field without deleting it. Report whole scripts
separately since their differences include lookup and result checks.

Use `--suite table-width` to reproduce named and mixed record construction
at 16, 47, 48, 128 and 512 fields. Late-hit and miss cases include the same
named construction followed by 256 reads. Keep the construction control
alongside each result. Record the directory and membership filter switches
on both builds before comparing lookup costs.

Use `--suite table-mutation` for repeated deletion and reinsertion on a
mixed object. Check numeric order, insertion order within strings and
symbols, and the visibility of other fields. Run with both dispatch drivers.
A faster large-table lookup alone does not establish an improvement in
construction, mutation, memory or ordinary small-object access.

For a scheduling control, repeat `profile-isolated` with `--cpu N` on
platforms supporting process affinity through psutil. The driver restricts
its own eligible CPU set before starting children, verifies its mask and
records `driver_cpu`. Child inheritance depends on the platform. Keep the
unrestricted run, compare both orders, and report any discrepancy.
A pinned result alone cannot clear a default-scheduler regression.

#### Task lifecycle measurements

Run `python -B tools/rvbench.py phases OUTPUT BEFORE AFTER --suite access`
with two matched dispatch binaries. Repeat with `--reverse` and a fresh
output path. The other repeatable suites are `table-width`,
`table-mutation`, `symbol-read`, `symbol-position`, `symbol-delete` and `symbol-write`. Both executions must return the expected number. Each
trial uses a new process per binary, rotates case order, and alternates
binary order across 16 pairs. Each case compiles once per process and
discards three of twelve task pairs before computing trial medians.

The first four columns are nanoseconds for task construction, first resume,
restart, and second resume. Each fresh task is restarted once. Lazy realm
work belongs to execution. Reuse includes retained state and may include
collection. Compilation and destruction are excluded. Timer resolution
can produce zeros for short stages. Compare paired totals rather than
adding separate medians. Fuel is per invocation and heap peaks are
cumulative within a task. Neither heap peak measures process RSS.
The access suite also reports first and second execution slopes for each
loop interval, in reference and candidate order. Use uninterrupted timing
to confirm any change before accepting it.

Use `--suite symbol-read` with both dispatch drivers to measure 256 symbol
reads at prototype depths 0, 2 and 8. Cases include a data property, a miss,
a receiver-sensitive getter, a proxy trap and a shadowed proxy.

Use `--suite key-kind` for reads and writes using primitive property keys.
Each case compares the converted key with its expected spelling or symbol
identity. Include the negative zero, lone surrogate and multi-limb BigInt
cases when changing value conversion.

#### Dynamic code measurements

Run `python -B tools/rvbench.py profile target/dynamic.json BEFORE AFTER --suite dynamic`
with two diagnostic dispatch runners built with the same feature inventory.
Run the second order with `--reverse` and a new output file. This suite covers
direct and indirect eval, Function constructors, multiple installed units,
closures, handlers, derived constructors, templates and separate constant pools.

Use `python -B tools/rvbench.py profile-isolated target/isolated-dynamic.json BEFORE AFTER --suite dynamic`
to start each script in a separate process. The timers exclude process
startup. Compare both orders independently of the shared-process results.

Each timed execution creates a fresh task. Compilation of the outer script is
reported separately. Compilation and linking triggered by the script itself
are included in execution. Stepped profiling reads the opcode at the task
address, including installed units. Check its total against uninterrupted
fuel consumption. Compare per-op counts, heap peaks and allocation counts
separately from elapsed time. A persistent task keeps its dynamic code quota
across restarts. Report quota exhaustion separately and never retry a failed
persistent sample as a fresh task under the same measurement label.

#### Heap lifetime measurements

Build the diagnostic runner with
`cargo build --release --locked --offline --manifest-path tools/dispatch/Cargo.toml --features ruvex-engine/diagnostic-general`.
Run `ruvex-dispatch --heap` with one expected finite number, a tab and one
single-line script per input line. The runner checks the result before reporting
fuel, cumulative arena allocations, peak bytes, collections, reclaimed entries
and live entries and bytes. The retained counts and traced visits come from
one additional collection after execution. This collection is excluded from
the execution counters. Compare matching inputs and switch inventories.
Arena charges exclude allocator overhead and process RSS. Use separate
processes for timings.

Run `python -B tools/heap_probe.py target/heap.json REFERENCE CANDIDATE` with two
diagnostic runner paths. The probe checks the fixed callback and array workloads
against Node, records the runner and corpus hashes, and reports candidate minus
reference for every changed counter. Use a new file for each comparison.

To track successful snapshot buffer growth, include `snapshot-profile` in the
feature list of both dispatch builds. The optional `snapshot_growths` field
counts reservations that require more capacity, including initial allocation.
It does not count allocator internals or arena handle publication. Retired
buffers have zero initialized values. One allocation of up to 255 value slots
can remain outside live arena charges per heap. Omit profiling from timing runs.

## Mirrored engine comparisons

For local optimization experiments, pass `--mirror-pairs` to
`tools/engine_matrix.py`. Within the 16 trials, rotate the engine list once
per pair and reverse it on the second trial. Every pair of engines runs in
each relative order eight times, including across split trial ranges. Keep
the initial engine order and workload list identical across shards. The
runner records the plan in `order.json`. The report checks the actual row
order and rejects incomplete plans or mixed schedules.

The original rotation remains the default for historical comparisons and
the existing score pipelines. Keep mirrored experiments separate from
those receipts. Balancing relative order does not remove thermal drift,
background load or differences in binary layout.
