# Ruvex Foundations

This independent Cargo workspace measures representation and operator costs directly.
Its 16 libraries use safe Rust with `no_std` and `alloc`. The executable probes use
`std`. No member links a JavaScript runtime, parser, bytecode executor or JIT.
The workspace has its own dependency lock. An external QuickJS-NG 0.18.0 C driver
provides differential inputs and comparisons.

Start with the [module guide](docs/MODULES.md) for independent builds and
replacement checks. The [build and execution comparison](docs/MODULES.md#split-workspace-measurements)
covers warm and clean builds, throughput and peak memory. See [runtime storage](docs/RUNTIME.md) and
[component measurements](docs/REUSE.md) for ownership, budgets and timing.
[Plain Object](docs/PLAIN_OBJECT.md) measures the cost of adding mutable own data to a checked read.
[Access site selection](docs/ACCESS_SITES.md) compares ordinary and guarded native lookups.
[Direct Object](docs/DIRECT_ORDER.md) compares shared names and ordered slot reuse.
[Original Direct Object](docs/DIRECT_OBJECT.md) records the private pair design.
[Dynamic containers](docs/LIFECYCLE.md) covers lifecycle costs and growth tails.
[Capacity profiles](docs/PROFILES.md) compares Throughput, Balanced and Compact.
[Earlier capacity measurements](docs/CAPACITY.md) cover growth, slot reuse and peak costs.

[Frozen Runtime and validation](docs/FROZEN.md) describes the storage boundary and verification protocol.
[Sequence contracts and comparisons](docs/SEQUENCES.md) covers owner selection and migration.
[Runtime collections](docs/COLLECTIONS.md) describes bounded vectors, scratch storage and measured replacement choices.
[Runtime consumer migration](docs/CONSUMERS.md) covers the shared implementations,
measurements and remaining regressions.
[Consumer evaluation](docs/KERNELS.md) compares borrowed text, scratch reuse,
registry lookups and independent integer results against the frozen Runtime.
[Borrowed object views](docs/BORROWED_FIELDS.md) covers repeated traversal, name binding and structural limits.
[Small-object scans](docs/SMALL_SCANS.md) compares borrowed fields with contiguous tokens and encoded cells.
[First edits and repeated scans](docs/FIRST_EDIT.md) separates cold edits, binding and traversal costs.
[Direct access](docs/DIRECT_ACCESS.md) compares one pass with repeated traversal and two atom lifetimes.
[Borrowed receivers](docs/RECEIVER_LAYOUT.md) measures the cost of saving and replaying checked views.
[Direct field reads](docs/FIELD_REFS.md) compares checked slot projections with full scalar reads.
[Borrowed slots](docs/SLOT_ACCESS.md) covers receiver order, atom lifetimes and projection costs.
[Direct receiver access](docs/DIRECT_SLOTS.md) compares one-pass visits, resolved names and full value decoding.
[Direct and retained field access](docs/FIELD_ACCESS.md) compares short visits with borrowed value addresses.

[Object layout and scan locality](docs/FIELD_LOCALITY.md) compares shared keys, inline values and mutation costs.

[Ordered field traversal](docs/ORDERED_VISIT.md) covers read-only scans, atom ownership and native comparisons.
[Adaptive object storage](docs/ADAPTIVE.md) compares named property construction,
layout sharing, editing and enumeration across four storage choices.

The [signed integer library](types/bigint/README.md) compares
[u64 and u32 words](types/bigint/WORD-OPERATIONS.md) using the same
two's complement algorithms. Mixed operators retain their sign-and-magnitude
implementation.

## Components

| Package | Responsibility |
| --- | --- |
| [ruvex-memory](runtime/memory/src/lib.rs) | Charged pages, independent blocks and bounded spare capacity |
| [ruvex-identity](runtime/identity/src/lib.rs) | Domain-scoped handles and paged storage |
| [ruvex-table](runtime/table/src/lib.rs) | Prehashed ordered index over owner-provided data |
| [ruvex-sequence](runtime/sequence/src/lib.rs) | Bounded vectors, reusable scratch, paged storage, exact joins, direct and compact overflow |
| [ruvex-storage](runtime/storage/src/lib.rs) | Inline cells and reusable projections |
| [ruvex-value](types/value/src/lib.rs) | Value layouts, columns and tagged storage |
| [ruvex-number](types/number/src/lib.rs) | Numeric operations and primitive conversions |
| [ruvex-array](types/array/src/lib.rs) | Dense and sparse elements |
| [ruvex-typed](types/typed/src/lib.rs) | Typed byte views |
| [ruvex-object](types/object/src/lib.rs) | Named fields, shapes and dictionaries |
| [ruvex-collection](types/collection/src/lib.rs) | Ordered maps and sets |
| [ruvex-magnitude](types/magnitude/src/lib.rs) | Sign and magnitude integers |
| [ruvex-bigint](types/bigint/src/lib.rs) | Signed word arithmetic |
| [ruvex-kernel](types/kernel/src/lib.rs) | Optional re-exports for multi-type probes |
| [ruvex-text](types/string/src/lib.rs) | Borrowed, inline, flat and pooled UTF-16 code unit sequences, slices, bounded ropes, weak atoms |
| [ruvex-ops](ops/src/lib.rs) | Value ownership, symbol registry, conversions, primitive and mixed operations, finite operand lists |
| [complement](benchmarks/types/complement/src/main.rs) | Standalone signed integer driver and representation controls |
| [foundation-probe](benchmarks) | Standalone reproducible workloads, reference checksums, storage and timing observations |

Build one package at a time with `-p`. Run these commands from this directory with
an isolated Cargo target outside the source tree and a populated dependency cache.

```sh
cargo test --locked --offline -p ruvex-object --features diagnostic-general
cargo test --locked --offline --workspace --features diagnostic-general
cargo test --locked --offline --workspace --all-features
cargo test --locked --offline --workspace --release --features diagnostic-general
cargo clippy --locked --offline --workspace --all-features --all-targets -- -D warnings
cargo build --locked --offline --release --bins --features diagnostic-general
```

Use a separate target for `--features diagnostic-general,telemetry`. Counter updates
change execution costs. An all-features build must never supply performance samples.

## Exponentiation and host conversion

Use `Binary::Pow` for `**`. The [Number path](types/number/src/primitive/power.rs)
handles signed zero, non-finite operands and exponent parity. The half
power uses the safe `libm::sqrt` API (including hardware sqrt where
available). Offline builds need `libm` 0.2.16 in the dependency cache.
Cubes in the normal fast range round their full significand once.
Small positive integer powers use exact products or extra significand
bits with a midpoint check. General powers use [compile-time reduction
tables](types/number/src/primitive/power/tables.rs) and carry low parts through
rounding near a midpoint or a range boundary. Only the reciprocal case
uses a runtime division in the kernel. General results can differ in the
last bit across math implementations.

The [BigInt path](types/magnitude/src/power.rs) uses binary powering or direct
bit placement and shares one work budget across the entire operation.
A conservative upper bound allows products of up to 128 bits to use
machine arithmetic. Tight budgets keep the per-product checks. A single
set bit at an index from 64 through 4095 can use an immutable suffix
of a static 16 KiB table. This storage does not count toward per-value
heap capacity. Logical word and work limits still apply.

Binary powering alternates between two scratch buffers across both squares
and multiplies. Each buffer holds up to 32 words inline and borrows spare
capacity from the caller's pool for larger intermediates. The last step
can write into a reusable destination or take ownership of a spare buffer.
When a carry could exceed the word limit, the operation resolves it before
replacing the destination. Ordinary multiplication and powering use the
same slice arithmetic for multiword products.

For independently owned powers, `BigInt::power_with::<Host>(&exponent, limits)`
returns an ordinary `BigInt`. A host implements [`BlockStorage`](runtime/memory/src/compact.rs)
and can use [the thread-local example](benchmarks/types/powers.rs) with `Blocks`.
A live integer owns its allocation. Dropping it offers the block to the
host on the dropping thread. A result can outlive the creating thread.
A full cache, thread teardown or reentry can discard a block without
affecting other results. Callbacks must never panic during destruction.

The four bins hold magnitudes of up to 8, 16, 32 and 64 words. Each
allocation includes its length and a release callback. On x86-64, at most
4,080 bytes of idle allocations plus 408 bytes of fixed bookkeeping are
retained per cache. Live blocks are separate. `Blocks::clear()` frees idle
storage. A host with a known maximum number of live results can instead
choose `BlockCache<A, B, C, D>`. Each parameter sets the number of idle
blocks kept for 8, 16, 32 or 64 limbs, respectively. Zero disables retention
for that class. On x86-64 the upper bound for idle bytes is
`48A + 80B + 144C + 272D`, plus `32 + 8(A + B + C + D)` fixed bytes.
`BigInt::retained_bytes()` includes the active block header and
unused capacity. Inline integers and shared powers bypass the cache.
Larger results use ordinary vectors. `BigInt::binary`, explicit `Buffers`
and `Destination` keep their original allocation policies.

The same policy also covers arithmetic, bitwise operations and shifts.
Use `value.unary_with::<Host>(op, limits)`,
`value.binary_with::<Host>(op, &rhs, limits)` or
`value.div_rem_with::<Host>(&rhs, limits)`. The quotient and remainder
can be released in either order. Each result has its own lifetime.
The [integer probe](benchmarks/types/integers.rs) shows both default and
larger caches. The kernel requires no thread-local storage of its own.

The allocation size follows the space needed while computing the result.
A carry may require a larger block or a vector. A result that shrinks to
two words or fewer is stored inline. A larger result can retain its original
allocation after normalization. Use explicit `Buffers` when the caller
controls recycling. Choose the host cache for independently dropped values
after checking [allocation counts and overlapping lifetimes](docs/MEASUREMENTS.md#independent-integer-results).

A negative BigInt exponent returns `bigint::Error::NegativeExponent`
(RangeError in a JS host). A mixed Number and BigInt pair returns
`Fault::Type`. A failing operation leaves `Destination::current()` intact.

Use [Values](ops/src/lib.rs) for mixed inputs. `to_primitive_with` validates
the input and calls the host only for an object. The host implements method
lookup and invocation, including any observable effects. `unary_with`,
`binary_with`, `relation_with` and `loose_equal_with` accept the same callback.
Addition and loose equality use `Hint::Default`. Numeric operations and
relations use `Hint::Number`. Explicit conversions may request `Hint::String`.
The methods without callbacks return `Fault::ConversionRequired` when host
code is needed. Keep all live references rooted across callbacks.

The [comparison](ops/tests/interop.rs) and [overlapping copy](types/typed/tests/typed.rs)
regressions follow ECMAScript where QuickJS-NG 0.18.0 disagrees. They cover
negative BigInt versus negative fraction, flat and rope string equality,
BigInt ordering against a fractional rope, and typed views sharing a buffer.

## Storage contracts

- [Identities](runtime/identity/src/identity.rs) have a generative lifetime. A local key
  carries 12 owner bits, 16 generation bits and 20 position bits. The full word
  participates in the checked access. A host ticket additionally pins the
  exporting namespace. A reused label alone cannot validate a ticket. Large
  page sets require enough owners in their domain. Exhausted generations retire
  their positions. A fresh owner is required to reclaim those positions.
- [Spill ownership](runtime/sequence/src/lib.rs) is move-only. A builder accepts an
  unknown number of elements and ignores size hints. It copies a finished short
  prefix into the inline cell or hands off an owned overflow block. A Direct
  block stores a slice pointer and length in the cell. Compact stores a single
  pointer to a separate reusable descriptor. While a block is staged, the
  pool keeps only the descriptor required by Compact. Direct needs no
  detached descriptor. Recycling a published block transfers its existing
  byte charge. An intermediate block displaced during growth must fit the
  budget alongside the new allocation before it can be cached. Dropping a finished block without recycling frees its
  memory but conservatively keeps the reservation until the pool scope ends.
  An abandoned unfinished builder is cancelled by its lease. Peak transient
  bytes can include both buffers during growth. Limits bound retained payload,
  with descriptor and handle capacities accounted separately. When the budget
  can cover every concurrent spill at maximum capacity, the size-class policy
  admits the previous class throughout a group of overlapping leases. Only
  finished spill lengths refresh it. A tight budget keeps per-lease decay.
- [Value columns](types/value/src/column.rs) select one static layout.
  Wide uses 16-byte cells and registers, Packed uses eight for both, and Mixed
  pairs eight-byte cells with 16-byte registers. Packed references carry the
  checked local identity. No pointer truncation or host address serialization
  occurs. Seven negative NaN prefixes are reserved. Conflicting numeric bit
  patterns round-trip through bounded, reference-counted rows. A packed copy
  can alias such a row. Storing a decoded register can require another row.
  Register arithmetic reads Number operands before committing the result.
  A type mismatch leaves both operands available for the caller.
  Quota failure preserves the previous destination. Empty-table reclamation
  and live alias refresh are explicit operations at an exclusive safe point.
- [Text](types/string/src/store.rs) is indexed by UTF-16 code unit. Lone surrogates
  survive storage, slicing and concatenation. Latin-1 stores one byte per unit.
  Tiny flat text stores up to 22 Latin-1 or 11 UTF-16 units inline. Short or
  disproportionate slices copy instead of retaining a large parent. Rope depth
  is capped at 24. The owner traces all retained edges before collecting.
  The symbol registry is strong within a single namespace. Atom chains are weak.
- [Own indexed elements](types/array/src/lib.rs) keep logical length separate
  from the initialized dense range, live count and reserved capacity.
  A vacant cell uses a spare representation at either cell width. A stored
  `undefined` is present. Overwriting an occupied dense cell changes neither
  length nor count. Contiguous growth reserves space before encoding the
  value. The initial reservation for contiguous appends is six 8-byte
  cells or four 16-byte cells, capped by the dense limit. The two extra
  compact cells cost 16 bytes for small arrays with sufficient budget.
  They do not create live elements or change the initialized range.
  A sparse tail stores sorted indices separately from the encoded
  values to avoid padding each entry. Binary search touches just the indices.
  Insertion or removal can move a suffix. Growing the dense range moves the
  affected prefix without decoding its numbers or duplicating their roots.
  A separate allocation holds sparse metadata and optional numeric escape
  storage. Rotation repairs aliases in both regions. Shrinking length clears
  removed roots and retains capacity for reuse. Hole filling here assumes
  the caller has already authorized an own data write.
- [Properties](types/object/src/lib.rs) separate canonical non-index names and
  symbols from [array elements](types/array/src/lib.rs). A layout can share a
  backing path with longer descendants. Each receiver exposes only its prefix.
  Each record stores its first four slot identifiers inline on 64-bit targets
  or two on 32-bit targets. The values themselves remain in the shared column.
  A key is one eight-byte word. `Key::atom` and `Key::symbol` use distinct
  families and preserve all 48 local identity bits. `handle()` recovers the
  original local identity, whose liveness is checked by its owner.
  A fork copies the relevant keys. After a deletion it leaves one position
  available for a future append. If both bucket count and index width
  stay constant at the path tip, deletion renumbers the copied index and
  repairs the affected probe cluster. A prefix or width change rebuilds it.
  The high-bit shift used to select a bucket is stored beside the position
  width. Historical layouts retain their own direct lookup paths.
  The layout created by an append remembers its predecessor, so removing
  the last key can reuse it. One more outgoing transition fits beside it.
  Further transitions spill into a sorted table, keeping both prior edges.
  The insertion-order digest changes only for the adjacent key pairs
  touched by an edit. A matching digest prompts exact comparison and
  never establishes identity by itself. Logical shape quotas count the
  full length of each shape even when storage is shared. Ordered
  iteration and indexed lookup are separate operations. This layer models
  own data storage. Prototype traversal, accessors and descriptor effects
  require a language layer and are outside the measurement boundary.
- [Flexible receivers](types/object/src/flexible.rs) retain the shared
  name lookup table through edits. An independent order per receiver
  tracks moved and missing fields. The first four distinct edits need no
  order allocation. Larger edit sets use inverse ranks and an order log.
  New names after an interior deletion or after reaching a shared layout
  quota go into a private index. The first three private names and a free
  slot identifier fit in one optional allocation. More names move to an
  ordered table. Growing only the entry buffer preserves the bucket
  indices. The receiver keeps its existing value buffer across these
  transitions and can reuse a deleted field's slot.
  Each receiver owns its values. Only names and index metadata are shared
  across receivers. The const parameter `N` controls actual inline cells.
  A value spill, sparse shrink or receiver arena growth can move cells.
  The storage does not expose stable pointers or historical shape IDs.
  Use `fields` for immediate reads or `linearize` to compact the order log
  for repeated checked scans. The latter borrows the store for reading
  after compaction. See the [measurement protocol](docs/MEASUREMENTS.md#flexible-receivers).
- [Private dictionaries](types/object/src/dictionary.rs) use the same name
  and value contracts for receivers whose edits do not need persistent layout
  identities. A per-receiver open-addressed index maps full keys to internal
  slots. A doubly linked list of slots preserves insertion order through
  rehashing and slot reuse. The first buckets occupy the existing small
  slot representation. Capacity grows at two-thirds load and shrinks with
  hysteresis. Expected lookup and removal are constant time. Collisions
  and resizing can require linear work. A failed resize leaves visible
  properties unchanged. A borrowed editor checks the receiver once and
  prevents concurrent removal. Ordered batch assignment consumes each input
  once and retains the successful prefix on failure. Conditional replacement
  reports a miss without adding a property. The caller chooses between the two stores.
  Private tables can cost more space for many small identical receivers.
  Only live fields contribute roots. Scans cover the prefix through the
  highest allocated link, including holes. After widespread deletion the
  owner can call `compact` between edits to close holes without allocation,
  or `trim` to release surplus link and value capacity. Compaction updates
  only internal positions and preserves receiver identities, raw number
  payloads and enumeration order. Neither operation shrinks the receiver
  heap, bucket arrays or escape heap. Private tables expose no historical
  shapes.
- [Field projections](runtime/storage/src/projection.rs) copy caller-selected
  data for repeated read-only scans. Uniform rows share a width. Ragged
  rows add a length table. The caller sets both item and row limits and
  must rebuild after edits if current data is required.
- [Ordered collections](types/collection/src/lib.rs) store Map and Set values
  separately from bucket heads and order links. One row holds an entry's
  full hash and links plus a bucket head independent of that entry. Row
  reuse retains the head even if its original entry is gone. Bucket selection
  uses a multiply and shift for arbitrary entry limits. The full hash
  filters collisions before consulting the owner for content equality.
  Enumeration walks a known consecutive prefix and follows insertion links
  for the rest. A borrowed iterator excludes mutation during traversal.
- [Operations](ops/src/stream.rs) can materialize a literal in a scratch
  column or pass the same literal directly. Validation occurs before effects.
  Both modes use the same operation callback. A failed write after a callback
  does not license replay. There is no feedback, bytecode mutation or cached
  type assumption. Report direct literals separately from the general baseline.

See [measurement protocol](docs/MEASUREMENTS.md) for workload boundaries and comparison rules.
