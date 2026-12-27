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

The conformance host uses a one-million-unit execution slice, an 8 MiB managed heap and a 64 KiB source limit per script by default. Use the same binary input packets with `--resume` to measure up to eight slices on a single task. The first two output fields are status and offset. The four additional fields are the first paused instruction, number of resumptions, maximum sampled depth and consumed fuel.

Use `--fuel-only` to replay up to 64 slices with the primary source, heap and collection limits. It reports peak charged heap bytes and collection count in addition to the resume fields. Keep these diagnostics out of the acceptance ledger.

For exhaustive input sweeps still paused after 64 slices, the host accepts `--long-fuel` for up to 256 slices with the same non-fuel limits. Compare the first paused instruction with the shorter replay. This diagnostic cannot replace a primary result.

For a pinned run, `python -B tools/conformance/resume.py ARCHIVE INVENTORY CANDIDATE HOST OUTPUT --fuel-only` checks the first paused instruction against the primary ledger. It writes `fuel-only.jsonl` and `fuel-only.json` separately from the eight-slice continuation report.

The provider comparison records one coverage path per test mode in `coverage_paths`. A failure shared by the core and bundled hosts still fails verification unless the bundled host demonstrates a match in the corresponding source or fuel replay. Only an explicit locale request with an unavailable host can defer to the separate locale inventory. Deferred modes do not count as matches. The locale job must negotiate every requested tag and verify every tagged mode. Primary results remain unchanged.

Use `--standard-source` to replay with the engine's standard compilation budgets, including helper preflight. This profile keeps the original heap and single execution slice. Report its results separately from the compact reference ledger.

Use the host's `--source-only` option to diagnose scripts and module graphs with units exceeding 64 KiB. It allows 256 KiB per source unit while keeping the 64 KiB limit on each retained function or class source span. Aggregate module graph limits, heap size, collection settings and the single fuel slice stay unchanged. The output has the same eight fields as `--fuel-only`.

Compare with `--source-functions` to additionally allow retained function and class spans up to 256 KiB each. The aggregate retained text limit remains 1 MiB. Both source profiles preserve the primary heap, work and scheduling budgets.

On manual and scheduled runs on `master_dev`, the **Check** workflow automatically replays the full edition limit cohort when the trend gate finds a new edition limit, including a previously passing mode that hit a limit. For other investigations, enable **Replay resource-limited ECMAScript modes after the primary run** on a manual dispatch to diagnose the merged ledger. Eight parallel partitions reuse the same host, input archive and index. The replay runs even if the subsequent trend gate rejects the primary results. The separate `conformance-diagnostics` artifact contains the verified replay ledger and summary. Supplemental matches never replace primary results or clear an acceptance failure.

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

To validate the complete selection, run the same command with a new output directory
and replace the partition option with `--merge PART_0 PART_1 ...`. Supply every
partition, including empty ones. The merger checks the baseline, runner and
executable identities, reconstructs each packet and expected probe sequence, and
recomputes dispositions once per mode. It does not execute JavaScript or combine
results produced by different builds.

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
