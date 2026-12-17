# Ruvex

An independent Rust JavaScript engine project targeting [ECMAScript 2026](https://262.ecma-international.org/17.0/). The design uses explicit virtual registers. Standard conformance and runtime performance are goals under evaluation.

Ruvex retains a portable pure Rust interpreter. The core uses `no_std` with optional use of `alloc`. Host adapters supply system services. The CLI uses `std`. [Experimental .rvbc files](docs/bytecode-files.md) use fixed-width little-endian fields and can travel unchanged between implementations that support their format, features and required host services.

The [standalone parser package](release/ruvex/README.md) exposes a smaller expression grammar through `ruvex::parse`. The execution examples below use the workspace CLI and [`ruvex_engine`](docs/scripts.md).

## Working on the engine

Use Rust 1.88.0 with Cargo. The shipping graph currently contains 16 local packages and no third-party dependencies. After the toolchain is installed, common commands work offline.

```text
cargo check --locked --offline
cargo vm
cargo front
cargo rv "false ? 4 : 8+7*2"  # 22
cargo verify
```

The first command checks only bytecode, VM and their dependencies. The next two commands test individual libraries. The example evaluates to 22. Use the final command to test the whole shipping workspace. See [build scopes](docs/build.md) for file selection, invalidation checks and release builds.

For a local edit, select a package alias or a file path. For example,
`python -B tools/workspace.py test crates/vm/src/operations.rs --unit` runs only the VM library tests.

- Add `--affected` to include the packages that depend on the edited code.
- Add `--plan` to inspect the commands without starting a build.
- Pass an integration test path to select its binary. See [editing a method table](docs/build.md#selecting-a-method-table-edit) for a focused check with consumers.

```text
cargo mem
cargo buffer
cargo binary
cargo integer
cargo image
cargo bindings
cargo properties
cargo descriptors
cargo conversions
cargo projections
cargo objects
cargo object-scripts
cargo calls
cargo forwarding
cargo bound
cargo wrappers
cargo bigints
cargo strings
cargo tails
cargo flow
cargo registers
cargo control
cargo scripts
cargo arrays
cargo array-text
cargo visits
cargo math
cargo enumeration
cargo symbols
cargo iterators
python -B tools/workspace.py impact crates/compiler/src/control.rs
python -B tools/workspace.py build crates/vm/src/lib.rs
python -B tools/workspace.py test crates/vm/src/lib.rs --affected --plan
python -B tools/workspace.py test crates/vm/tests/text_lifetime.rs
python -B tools/workspace.py test research/layout --affected
python -B tools/workspace.py check tools/conformance/host
python -B tools/workspace.py check release/ruvex
```

The CLI and `evaluate_script` accept a bounded Script subset including comments, empty statements, lexical blocks, simple `var`, `let` and `const` declarations, identifier assignments and expression statements. The `evaluate` entry accepts one expression. Implemented operations include Number and BigInt literals, UTF-16 strings, booleans, null, sign and negation, arithmetic, bitwise and shift operations, string concatenation, primitive equality and relational comparisons, and conditional expressions. A single entry runs in isolation. The [Script group API](docs/scripts.md) runs an ordered group in one fresh task. Names currently use unescaped ASCII. String length and indexed reads operate on UTF-16 code units. Ordinary object literals support data fields, computed keys, shorthand, prototype links and spread. Scripts can read, update, test and delete properties. Logical short circuit, prefix and postfix updates, compound arithmetic assignment and exponentiation work in the same register interpreter.

For example, `cargo rv "let a={x:40n}; let b={...a}; b.x++; ++b.x"` returns `42n`. The one-shot embedding entry returns primitive values. A task keeps a final object alive and reports `Progress::Object` without exporting its identity. The interpreter runs ordinary function declarations and expressions, simple arrows, closures, recursive calls, methods, accessors, [bound functions](docs/calls.md#bound-functions) and basic constructors. The [call contract](docs/calls.md) describes parameter defaults, inferred function names, closures created during initialization, mapped arguments and current gaps. For example, `cargo rv "function add(x){return y=>x+y} add(40)(2)"` returns `42`.

[Arrays](docs/arrays.md) support holes, sparse indices, length changes, rest parameters and spread in literals and calls. For example, `cargo rv "function f(x,...r){return x+r.length}f(...[40,1,2])"` returns `42`.

[Symbol keys and iteration](docs/intrinsics.md#symbols-and-iteration) cover identity, registry lookup, computed properties, symbol descriptors, conversion hooks and iterable spread. For example, `cargo rv "let k=Symbol('x');let o={[k]:41};o[k]++;o[k]"` returns `42`. Run `cargo symbols` to test resumption and collection between steps. [Synchronous iterator methods](docs/intrinsics.md#iterator-consumption-boundary) support lazy transformations and early cleanup. For example, `cargo rv "Iterator.from([20,21]).map((v,i)=>v+i).reduce((a,b)=>a+b)"` returns `42`.

[Task-local built-ins](docs/intrinsics.md) include [Number and Boolean constructors and wrappers](docs/intrinsics.md#numeric-and-boolean-wrappers), [BigInt conversion, widths and radix output](docs/intrinsics.md#bigint-conversions-and-wrappers), Object.keys, Object.hasOwn, Object.defineProperty, [Object.defineProperties and Object.create](docs/intrinsics.md#defining-multiple-properties), [sealing and freezing objects](docs/intrinsics.md#object-integrity), Array.isArray, array push and pop, [array join and toString](docs/arrays.md#array-string-conversion), [String wrappers and UTF-16 operations](docs/intrinsics.md#string-receivers-and-utf-16-operations), Error.isError and JSON primitives. Methods use ordinary lookup. For example, `cargo rv "let a={x:42};a[Object.keys(a).pop()]"` returns `42`. Run `cargo builtins` to test the library alone and `cargo intrinsics` to test the service boundary.

[Register control flow](docs/control.md) includes conditional statements, switch selection and fallthrough, while, do-while, classic for, [ordinary for-in loops](docs/control.md#property-enumeration), unlabelled break and continue, throws, simple catch bindings and finally. An ordinary `instanceof` test follows prototype links and can resume a getter. For example, `cargo rv "try{null.x}catch(e){if(e instanceof TypeError)42}"` returns `42`.

[Numeric operations](docs/intrinsics.md#math-operations) include the Math namespace, exact summation over supported inputs and coercing global numeric tests. [Array callbacks](docs/arrays.md#visiting-array-elements) include forward and reverse searches, predicates, forEach, reduce and reduceRight. Custom iterators remain outside the summation subset.

Dynamically extending a realm, labelled control, full iterator support, destructuring, modules and most built-ins remain open. A working subset of the language does not establish compatibility with general JavaScript programs.

A [strict tail call](docs/calls.md) can replace a register window when the continuation only returns its result. For example, `cargo rv "'use strict';function f(n){return n?f(n-1):42}f(10000)"` returns `42`.

[Ordinary object conversion](docs/intrinsics.md#operator-conversions) can run guest getters and methods during arithmetic and comparison. For example, `cargo rv "let a={valueOf(){return 40}};a+2"` returns `42`.

[ArrayBuffer and DataView](docs/arrays.md#binary-storage) support unshared storage, resizing, transfer, and integer and floating-point access. [Uint8Array](docs/arrays.md#integer-indexed-byte-arrays) adds byte indexing, shared subranges, search, overlapping copies with `set` and `copyWithin`, Base64 and hexadecimal conversion. Run `cargo binary` for guest-level tests or `cargo buffer` for the storage layer alone.

Embedders can grant [buffer detachment and collection](docs/native-modules.md#task-scoped-memory-operations) to a task with the optional `host-memory` feature. Ordinary CLI programs run without these grants.

The VM meters verified instructions and has separate limits on register payloads and managed storage. Live register maps cover active and suspended callers. A task can collect unreachable strings, BigInt results, captured bindings and cyclic object graphs. Spread charges a step per visited field or string unit and a final completion step. Large integer computations also have a separate work limit. Overwritten, unaliased flat strings can supply the next output buffer. Whole-process memory, compilation and time spent within one instruction are outside these limits. Do not use this implementation as an isolation boundary.

## Running a compiled file

After building the CLI, place its directory on your command path. Use a new destination file. The last two commands run without source files.

```text
ruvex compile main.js -o main.rvbc
ruvex disasm main.rvbc
ruvex run main.rvbc
```

The same language subset and execution budgets apply to both entry points. File I/O belongs to the CLI only. The first format is experimental and does not carry a cross-version compatibility guarantee.

## Design records

- [Implementation status](docs/roadmap.md)
- [Architecture and implementation sequence](docs/architecture.md)
- [Register calls, closures and verification](docs/calls.md)
- [Built-ins, ordinary reflection and method identity](docs/intrinsics.md)
- [Arrays and variable-arity calls](docs/arrays.md)
- [Instruction format, validation and recovery](docs/instructions.md)
- [Values, heap and host boundary](docs/memory.md)
- [Compilation and incremental development](docs/build.md)
- [Evaluation protocol](docs/evaluation.md) and [evaluation tools](tools/README.md)
- [Optional native execution candidate](docs/native-tier.md)
- [Native modules for Ruvex](docs/native-modules.md)
- [Architecture experiments](research/README.md)

The research workspace is self-contained and excluded from the engine build. It contains synthetic benchmarks. It cannot execute JavaScript.
