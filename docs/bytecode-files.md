# Experimental register program files

The file support gate follows verified in-memory execution. It runs before the wider language and native-code milestones. Keep decoding outside the default VM development graph. The interpreter accepts only verified programs regardless of origin.

## Script input

The CLI accepts UTF-8 by default. For file compilation and standard input,
an initial FF FE or FE FF selects UTF-16 little-endian or big-endian respectively.
The marker is consumed. A trailing partial code unit is rejected. The 65,536-byte
input limit includes the marker. Parser and retained source limits also apply
after conversion. Embedded callers can supply code units directly with
`compile_script_utf16` without a byte order marker.

## Required checks

- Serialize and load an immutable Program with magic, format version, feature bits, explicit byte order, register slots, 32-bit instruction words, numeric and UTF-16 constant pools, checksum and reserved space for optional debug information.
- Check file size, item counts, sections, allocation and verification work before execution. Reject corrupt or truncated images, unsupported versions and features, illegal operands and invalid control flow. Rebuild all derived live maps. A checksum detects accidental corruption and grants no trust.
- Keep the original expression and script entry. Support `ruvex compile main.js -o main.rvbc`, `ruvex run main.rvbc` and `ruvex disasm main.rvbc`.
- Execute `6 * 7` from the image alone after removing the input file and require output `42`. Exercise branching, unpaired UTF-16 units, bit preservation, round trips, readable disassembly, invalid input and resource limits in automated tests.
- The format remains experimental. A future format may require recompiling the source. No cross-version compatibility is promised.

## Wire layout

The header contains exactly 48 bytes. Every multibyte integer, floating-point bit pattern and UTF-16 unit uses little-endian order on every host. Fields are packed with no implicit padding.

| Offset | Representation | Meaning |
| ---: | --- | --- |
| 0 | 4 bytes | ASCII RVBC |
| 4 | u16 | Format version 1 |
| 6 | u8 | Byte order tag 1 |
| 7 | u8 | Header size 48 |
| 8 | u32 | Required feature bits for the integer pool (1), extended operators (2), explicit guest exceptions (4), reads (8), object operations (16), updates (32), spread (64), exponentiation (128), function records and operations (256), accessor definitions (512), arrays and variable argument lists (1024), global name access (2048), typeof (4096), protected regions or thrown values (8192), ordinary instanceof (16384), lexical cell renewal (32768), shared Script bindings (65536), closure names in registers (131072), property enumeration (262144), checked reference keys (524288, also requires object operations), synchronous iteration (1048576), excluded own keys (2097152, also requires spread), parameter patterns (4194304, also requires functions), array prefix checks (8388608, also require arrays and synchronous iteration), immediate index reads (16777216, also require reads), literal name reads (33554432, also require reads), base classes (67108864), class heritage and construction targets (134217728), super properties (268435456, also require object operations), private elements (536870912, also require object operations), suspended register frames (1073741824, also require functions, iteration and objects), template operations (2147483648) |
| 12 | u16 | Maximum body register count from 1 to 256 |
| 14 | u16 | Reserved zero |
| 16 | u32 | Instruction count from 1 to 262,144 |
| 20 | u32 | Number count up to 65,536 |
| 24 | u32 | Text count up to 65,536 |
| 28 | u32 | Total UTF-16 units up to 1,048,576 |
| 32 | u32 | Metadata bytes at the end of the payload, zero when absent |
| 36 | u32 | Exact total file length |
| 40 | u32 | Integer count up to 65,536 |
| 44 | u32 | CRC-32 over header bytes 0 through 43 and the complete payload |

CRC uses reflected polynomial `0xedb88320` with initial and final XOR `0xffffffff`. The checksum field itself is omitted. After the optional function section, the body holds u32 instruction words, binary64 number bit patterns and length-prefixed strings in that order. Each text length is a u32 count of u16 units. There is no terminator. Repeated strings, negative zero and unpaired surrogates are preserved. Opcode numbers follow the declared order of `Op` starting at zero. Any incompatible remapping requires a new format version.

Bit 8 adds the function section immediately after the 48-byte header. Its u32 count is at most 65,536. A zero count has an implicit Script entry and can occur with instructions such as `Receiver`. A nonempty table starts with the Script record, followed by children in increasing start order. Each packed record occupies 14 bytes.

| Offset | Representation | Meaning |
| ---: | --- | --- |
| 0 | u32 | First instruction index within the shared word array |
| 4 | u16 | Register count for this body |
| 6 | u16 | Lexical parent record index |
| 8 | u16 | Environment cell count, at most 256 |
| 10 | u8 | Formal parameter count |
| 11 | u8 | Strict flag, zero or one |
| 12 | u8 | Function length, at most the formal count |
| 13 | u8 | Bit 0 permits construction. Bit 1 indicates a parameter pattern. Bit 2 marks a class constructor and requires bit 0 and strict mode. Bit 3 marks a derived constructor and requires bit 2 and at least three cells. Bit 4 marks a generator. Bit 5 enables async execution. Set both for an async generator. Either excludes bit 0. Other bits must be zero. |

The class capability covers class constructor records and the three non-enumerable member definitions. Member definitions also require the object capability. Class accessors require the accessor capability. A class record alone needs the function and class capabilities. The heritage capability covers derived records, heritage checks, prototype links, super calls, receiver binding and `NewTarget`. Derived functions reserve cells 0 through 2 for the receiver, original target and active constructor. The super property capability covers `HomePrototype`, `GetSuper`, `SetSuper` and `StrictSetSuper`. The verifier checks both registers of the base and receiver pair, including the implicit second register. The private element capability covers `PrivateName`, `PrivateField`, `PrivateMethod`, `PrivateGetter`, `PrivateSetter`, `PrivateGet`, `PrivateSet` and `PrivateHas`. The file records the instructions for creating private names. Their identities are fresh on each evaluation. The loader checks the declared set against the decoded records and words.

Bit 30 enables `GeneratorStart`, `Yield`, `YieldResult` and `ResumeKind`. A synchronous generator or async function contains exactly one start. Async functions use Yield for await. Only generators can contain YieldResult. In async generators it publishes a value to the current request. Its parameter prologue cannot yield, read a resume mode or return. Its resumable body cannot construct an arguments object, map an argument or read rest arguments directly from its original caller. A jump or handler edge cannot cross the boundary in either direction. The loader verifies the split again after decoding. Suspended registers and generator identities belong to the executing task.

Bit 31 enables [template operations](templates.md). `ToText A B` converts register B to a string in A. C is zero. `TemplateObject A BC` also requires object and array capabilities. BC identifies a nonempty even-length entry in the UTF-16 pool. Each pair contains the raw index and the cooked index, both strictly less than BC. Equal indices encode an undefined cooked value. Equal strings with a valid cooked value use distinct indices. The total number of table units visited by all such words cannot exceed the text unit limit. The table index identifies the site within a program. Runtime arrays and the realm cache are absent from the file.

The Script starts at word zero with parent zero, no parameters and zero attribute bits. A parameter pattern requires at least one formal and forbids argument mapping even when the length equals the formal count. Every other record points to an earlier parent, preserves inherited strictness and has room for two reserved inputs and all formals. Body bounds end at the next start or the end of the stream. Every branch and implicit fallthrough stays in its owner. Every closure operand identifies a direct child. Register assignment, entry liveness, cell depths and call ranges are verified again at load. The table contains no live frame state.

If present, the integer table follows the text table. Each entry has a u32 limb count followed by that many little-endian u32 limbs in ascending significance. Zero has no limbs. A zero high limb is invalid. Literals encode magnitudes only. Negation is an operation. The total count of limbs is derived from the remaining payload size after subtracting all table lengths and the metadata length and is capped at 262,144. The loader checks that the remaining units are a multiple of four bytes. It validates the inferred total and consumes exactly that many limbs across all entries.

The object instruction `NewObject A B 0` uses B as a bounded allocation hint. Zero selects ordinary growth. Values 1 through 3 suggest an initial field capacity. Larger values and nonzero C are invalid. The hint does not establish any properties or change logical charges. Readers that reserve B as zero reject nonzero hints.

Bit 0 is present exactly when the integer table is nonempty. Bit 1 is required for bitwise operations, shifts and loose equality. Bit 2 is required exactly when any instruction is `Raise`, even in unreachable code. Its A byte encodes TypeError (0), RangeError (1), ReferenceError (2) or SyntaxError (3). B and C must be zero. Bit 3 denotes `Get` with a destination A and two required source registers B and C. Bit 4 covers `NewObject`, `Define`, `Set`, `StrictSet`, `SetPrototype`, `Has`, `Delete`, `StrictDelete` and `ToKey`. Bit 5 covers `ToNumeric`, `Increment` and `Decrement`. Bit 6 covers `Spread` and bit 7 covers `Power`. Bit 8 is required by a nonempty table or any closure, call, construction, cell, arguments or receiver instruction. Bit 9 is required by `Getter` or `Setter`. Bit 10 is required by `NewArray`, `Elide`, `Append`, `Extend`, `Rest`, `CallList` or `ConstructList`. The final three also require bit 8. Bit 11 marks global loads or stores and bit 12 marks `TypeOf`. Bit 13 is required for `Guard` or `Throw`, bit 14 for `InstanceOf`. Bit 15 covers `FreshCells` and `NextCells`, bit 16 covers shared Script names. Bit 17 is required for `NamedClosure`, `GetterClosure` and `SetterClosure`. These instructions also require bit 8. Each consumes a live string in A before replacing it with the closure for function BC. The function table layout stays fixed. The verifier reconstructs handler ownership from the checked words and discards all derived tables when the program is dropped. No heap object, cursor or runtime pointer enters the file. A stream with unknown, missing or redundant feature bits is rejected. Integer instructions and operator extensions were appended after the original set. A program without these features retains the original representation.

The maximum encoded length is 6,160,436 bytes. The reader validates the envelope and checksum before allocating decoded tables. It subtracts each string length from the declared remaining unit count before reserving and demands exact exhaustion of the unit and file budgets. The bytecode verifier then checks instruction structure, data flow and control flow and reconstructs live maps. The file contains no native addresses, persistent heap handles, verifier results or machine code. Verification uses bounded work and additional scratch memory. The encoded size is not an overall process memory limit.

## Cross-platform gate

Build a native CLI and, on a host with the WASI target installed, a separate WebAssembly CLI. Run the producer once. Copy the resulting directory unchanged to each platform. Verification launches only the run command. Every entry must have the producer's SHA-256 before and after execution and the independently specified output. The WebAssembly test runner passes a directory containing only these test files to the local CLI.

```text
cargo build --offline --locked --release -p ruvex-cli
python -B tools/portable.py produce target/release/ruvex <new-directory>
python -B tools/portable.py verify target/release/ruvex <copied-directory>
cargo build --offline --locked --release --target wasm32-wasip1 -p ruvex-cli
python -B tools/portable.py wasi target/wasm32-wasip1/release/ruvex.wasm <copied-directory>
```

Append the native executable suffix where applicable. CI uses one producer job and distributes a single set of images to desktop runners and a WASI consumer. The core also has an independent bare WebAssembly compile check. Success in one environment gives no execution credit to another. Record the actual architecture from each consumer and leave other architectures pending.

## Function text metadata

The optional trailer starts with the four ASCII bytes `STXT`, `FTXT` or `LTXT`. Each function row, including the Script, has a pair of little-endian u32 byte offsets into the following UTF-8 text. The end is exclusive. The Script requires (0, 0), which also marks synthetic functions without source. At least one nonempty range is required. Ranges may overlap. Ranges must be ordered and on UTF-8 boundaries. The ordinary `FTXT` limit is 65,536 bytes per range. The extended `LTXT` form requires at least one longer range and caps every range at 262,144 bytes. The FTXT and LTXT tags share the same layout and aggregate budget. Decoders must reject unknown or noncanonical tags. The text after the pairs must be nonempty and at most 1,048,576 bytes. No padding or terminator follows it. The file length and checksum include the entire trailer. Unknown tags, incompatible counts and malformed ranges prevent loading.

STXT preserves isolated UTF-16 surrogate code units from dynamically compiled
source. It uses the FTXT range limit. Between the range pairs and UTF-8 text
it stores a nonzero little-endian u32 count followed by that many little-endian
u32 byte offsets into the text. Each offset identifies a synthetic \uXXXX or
uXXXX spelling of a surrogate (D800 through DFFF). Replace only those spans
with their single original code unit when exposing source to JavaScript.
Spans must be sorted, disjoint and never cross a range boundary. The count,
offsets and text together must fit the same 1,048,576-byte budget.


The default compiler preserves the original spelling of functions and classes, including comments inside them. To omit this metadata, run `ruvex compile --strip-source input.js -o output.rvbc` or pass `program.without_function_text()` to the encoder. This changes the result of [function reflection](calls.md#function-source). Constants and names used by executable code remain visible. Stripping provides no confidentiality guarantee.

The loader treats this text as untrusted reflection data. It never compiles it or checks that it corresponds to an executable body. A host that needs trusted provenance must authenticate the entire image separately.
