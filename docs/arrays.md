# Array execution and register calls with variable arity

The interpreter supports array literals, elisions, indexed properties, mutable length, a subset of iterable expansion, rest bindings and variable-arity calls. The [independent test guide](../tools/README.md) keeps the array inventory separate from calls and ordinary properties.

## Boundaries and build scopes

| Layer | Work | First local check |
| --- | --- | --- |
| Object | Canonical indices, non-configurable length and deletion in descending order | `cargo objects` |
| Heap | Sparse elements, identity, charge changes and collection | `cargo mem` |
| Syntax and compiler | Empty elements, trailing comma, effect order, spreads and rest binding | `cargo front`, `cargo lower` |
| Bytecode and image | Explicit register effects, validation, feature checks and round trip | `cargo code`, `cargo image` |
| VM | Iteration, variable call inputs and suspension without replay | `cargo vm-all` |
| Engine and CLI | Script behavior and source-free execution | `cargo arrays`, `cargo verify` |

Keep index and descriptor rules in the independent property package. It needs no parser, interpreter, allocation policy or embedding dependency. The heap owns tracing and publication. The VM owns conversions, guest effects, step accounting and abrupt completions.

## Sparse storage and observable length

An [array exotic object](https://tc39.es/ecma262/2026/#sec-array-exotic-objects) uses the same ordered property table as an ordinary object. Each array has a u32 length and a writable bit. Its length descriptor is virtual, non-enumerable and non-configurable. Own-key order places length after present indices and before other strings. Only actual fields enter the collector's edge walk. Neither an elision nor length growth allocates a field. An explicit undefined value does allocate one. A hole remains absent for membership and ordinary lookup can reach an inherited value.

A successful definition can extend length only after checking descriptor transitions, extensibility, writability and allocation. The largest canonical index is 4,294,967,294. A larger key is an ordinary name. Removing an indexed field releases its charge without shrinking the logical length.

The [length algorithm](https://tc39.es/ecma262/2026/#sec-arraysetlength) performs two conversions on an object-valued input. Generated callbacks can mutate the array between conversions. Getter results, method results and the first converted number survive pauses. Primitive inputs permit reusing one conversion. Invalid lengths throw RangeError and BigInt input throws TypeError. The current implementation supports explicit valueOf and toString methods and getters. Realm-dependent primitive conversion outside the subset can return an unsupported result.

Truncation inspects the highest populated index first. Each removed entry costs a step. The final completion check costs another step. The caller keeps exclusive access to the target throughout the shrink. A non-configurable field stops truncation, retaining higher deletions and restoring length to the failed index plus one. The property tests exercise final read-only transitions separately. [Descriptor operations](intrinsics.md#defining-multiple-properties) also exercise observable array length conversion. This accounting bounds element visits. It does not bound vector shifts, key conversion or collection latency.

## Literals, iterable expansion and calls

[Array literals](https://tc39.es/ecma262/2026/#sec-array-initializer) preserve left-to-right evaluation. An array spread uses iteration, including explicit undefined for missing entries. Object spread visits enumerable own fields and skips holes. String iteration combines UTF-16 surrogate pairs and preserves unpaired units. Object spread of a string still visits individual UTF-16 units. Array and argument spread accept built-in iterators and observable `Symbol.iterator` methods. An iterator record keeps both the iterator and its original `next` method live. The VM checks length again for each new element. A getter that shortens the input can still supply its current value. A custom `next` result is checked before reading `done` and then, only if needed, `value`. General iterator closing remains open.

[Variable-arity calls](https://tc39.es/ecma262/2026/#sec-runtime-semantics-argumentlistevaluation) use an explicit list register alongside the saved callee and receiver. The compiler builds a fresh dense list before invoking the target. The VM checks list identity, density and the kind of every consumed entry. The suspended call site roots all inputs. Its callee reads only the required prefix into formal input registers. Rest receives a new array. Arguments creation reads from the original actuals and never aliases rest. A rest formal counts toward the input window but ends the function length and disables mapped arguments. The tests exercise 301 actuals without widening an operand or introducing an operand stack. Fixed calls retain their existing contiguous input windows.

## Array string conversion

[Array.prototype.join](https://tc39.es/ecma262/2026/#sec-array.prototype.join) first boxes the receiver. It captures [the array-like length](https://tc39.es/ecma262/2026/#sec-lengthofarraylike) before converting the separator. Changes during separator conversion or property access can affect later reads without changing the number of positions. A missing element can inherit a value. A null or undefined element contributes no text but still occupies its position.

[Array.prototype.toString](https://tc39.es/ecma262/2026/#sec-array.prototype.tostring) reads the current join property, including inherited methods and getters. It calls a callable value with the boxed receiver and no arguments. The result passes through unchanged. A non-callable join uses the intrinsic object tag operation even after replacing the visible Object.prototype.toString property.

A private UTF-16 buffer stores the separator, accumulated text and a 64-bit cursor. Its heap entry keeps the receiver reachable. Each read and conversion can suspend separately. Growth reserves space before committing the segment or advancing the cursor. Completing the operation turns the same handle into immutable text and releases the receiver edge. An interrupted native callback retains the enclosing operation through the [call protocol](calls.md#callback-arguments-and-results).

A recursive traversal of the same receiver contributes an empty string. This cycle guard inspects suspended calls only. Returning or throwing removes the guard, so repeated references to a shared subarray work independently. Getter execution and conversion of each element are metered. A single large segment can still require a synchronous copy. The heap limit accounts for logical text bytes and private state. It excludes spare allocator capacity.

Run `cargo array-text` for direct and implicit conversions, bound and replaced methods, repeated collection, large lengths, nested native callbacks and error recovery. For example, `BigInt.asIntN([0], 1n)` and `BigInt.asIntN('0', 1n)` both yield zero through ordinary conversions.

## Visiting array elements

[forEach](https://tc39.es/ecma262/2026/#sec-array.prototype.foreach), [every](https://tc39.es/ecma262/2026/#sec-array.prototype.every) and some skip indices missing from both the receiver and its prototypes. [FindViaPredicate](https://tc39.es/ecma262/2026/#sec-findviapredicate) drives find, findIndex, findLast and findLastIndex. These searches visit each index, passing undefined when the read misses. The last two traverse in reverse. The find operations retain the original value through the callback even if the callback deletes or replaces it.

The receiver is boxed and the length is read and converted before checking callability. The length fixes the range. Reads within that range remain live. Each callback receives the element, its numeric index and the receiver. A pending call keeps the receiver, saved element and result visible to the collector. A throw aborts the search. The first decisive predicate result stops it before another getter can run.

[reduce](https://tc39.es/ecma262/2026/#sec-array.prototype.reduce) and [reduceRight](https://tc39.es/ecma262/2026/#sec-array.prototype.reduceright) skip absent indices and pass four arguments to the callback. The accumulator comes first, followed by the element, index and boxed receiver. An explicit undefined is an initial value. With no initial value, the first present element in traversal order becomes the accumulator. If none exists, the method throws a TypeError. Getter results, callback replies and the accumulator remain rooted across suspension. The traversal observes subsequent mutations without re-reading the length.

When an index is absent, a skipping traversal can advance to the nearest indexed key in the current direction. It examines the sorted index prefix and virtual string and byte indices on the receiver and up to fifteen further objects. An unresolved prototype, a deeper chain or a protected global forces the next sequential step. The shortcut ends before 4294967295 and cannot apply to observable proxy traps. It retains no index information across callback execution.

Run `cargo visits` to test full execution and repeated suspension with collection. The [reduction suite](../tools/README.md#array-reduction-conformance) separately checks both directions against an independent result and a reference engine. The sparse tests cover inherited indices, changing elements and very large gaps.

## Array search and relative indexing

[Array.prototype.at](https://tc39.es/ecma262/2026/multipage/indexed-collections.html#sec-array.prototype.at) converts its index even for a receiver of length zero. The search methods first capture length and skip the optional offset conversion when the length is zero. [lastIndexOf](https://tc39.es/ecma262/2026/multipage/indexed-collections.html#sec-array.prototype.lastindexof) distinguishes an omitted offset from explicit undefined.

Both index searches skip absent properties and compare values using strict equality. [includes](https://tc39.es/ecma262/2026/multipage/indexed-collections.html#sec-array.prototype.includes) treats a hole as undefined and allows NaN to match NaN. All three observe inherited elements and modifications made by getters during traversal. Sparse traversal skips a gap only when the preceding lookup and a bounded prototype walk establish that it cannot affect the answer.

The saved distance uses an exact integer in the JavaScript safe range. Property keys above the array-index range still participate in searches on array-like objects. Each observable read resumes through the register call protocol.

## Creating and transforming arrays

[Array.from](https://tc39.es/ecma262/2026/multipage/indexed-collections.html#sec-array.from) validates the optional mapper before reading the input. It captures the iterator method once, constructs the output with no arguments and then opens the iterator. For an array-like input it reads the length once and passes that length to the constructor. A mapper receives a value and its numeric index. Failure in the mapper or element definition closes an active iterator while preserving the original error. A failing iterator step propagates directly. [Array.of](https://tc39.es/ecma262/2026/multipage/indexed-collections.html#sec-array.of) passes the argument count to the constructor and treats every argument as an item, including a single number.

Both factories use an ordinary array when the receiver lacks constructor capability. Elements are own data properties. The final length assignment is observable and can enter a setter or incrementally truncate an existing array returned by the constructor.

The [map](https://tc39.es/ecma262/2026/multipage/indexed-collections.html#sec-array.prototype.map) and [filter](https://tc39.es/ecma262/2026/multipage/indexed-collections.html#sec-array.prototype.filter) methods use the shared traversal described above. They capture the input length before validating the callback. A true array can select a result constructor through [Symbol.species](https://tc39.es/ecma262/2026/multipage/ordinary-and-exotic-objects-behaviours.html#sec-arrayspeciescreate). Map requests the original length and preserves holes. Filter starts with length zero and writes selected values consecutively. Its callback can replace or delete the source entry without changing the value already visited. For both methods the constructor may return a non-array object. The traversal defines individual properties and leaves that object's length management to its own semantics.

A service continuation traces the source, destination, callback inputs and any pending conversion through the same heap as the caller. The next step resumes after the last observable read or call. The conversion of a value for a typed destination can itself call guest code.

## Copying and splicing

Use `cargo array-copy` to check each operation both uninterrupted and with collection between single steps.

- [slice](https://tc39.es/ecma262/2026/#sec-array.prototype.slice) captures the length before converting the bounds. It copies present properties into a new result, including inherited elements. Missing properties advance the destination index without writing an element.
- [splice](https://tc39.es/ecma262/2026/#sec-array.prototype.splice) copies the removed range before changing the receiver. An omitted delete count differs from explicit `undefined`. When the tail shifts left, it moves in ascending order. When it shifts right, it moves in descending order. A missing source deletes the corresponding destination. If a later write or deletion fails, the completed changes remain visible.
- [concat](https://tc39.es/ecma262/2026/#sec-array.prototype.concat) checks `Symbol.isConcatSpreadable` for each object in order. With no override, arrays spread and other objects contribute a single element. An operand can change the spreadability of a later operand.

These operations share the species constructor path with map and filter. Copied elements are own data properties on the result. A final strict length assignment can invoke a setter, including when no elements are copied. The receiver, constructor, result and pending conversion values stay reachable across suspended calls.

The implementation uses safe integer indices for array-like objects and a separate length limit for actual arrays. Sparse moves skip only gaps that have neither a readable source along the prototype chain nor an own destination that needs deletion. Each new lookup sees changes made by preceding accessors.

```js
let items = [1, , 20, 22];
let removed = items.splice(1, 2, 3);
let output = removed.slice(1).concat(items.slice(-1));
output[0] + output[1]
```

## Moving elements in place

The generic methods below box the receiver once and capture its length before any index conversion. They use strict writes and deletions, so a failed operation can leave a changed prefix or suffix.

- `shift` reads the first value before moving the tail. `unshift` checks the safe-integer length limit before accessing elements. Both assign the final length even when there are no elements to move.
- `fill` writes the supplied value to each selected index. On a byte array, an object value can trigger a new numeric conversion on every write.
- `copyWithin` copies backwards only for an overlapping destination starting inside the source range. Disjoint ranges run forward, which matters for getters. Missing source elements delete corresponding targets.
- `reverse` checks each lower position before reading its upper counterpart. It carries the presence of both properties separately from their values, including explicit `undefined`.

Run `cargo array-movement` for interrupted, sparse, overlapping and abrupt completion cases.

```js
let xs = [20, 22, 0];
xs.copyWithin(1, 0, 2);
xs.shift();
xs.reverse();
xs[0] + xs[1]
```

## Remaining work

The [standard library call protocol](intrinsics.md) also covers Array.isArray, Array.prototype.push and pop, Object.defineProperty and Object.freeze for the tested subset. Remaining work includes generic push and pop on primitive receivers, cross-realm species handling, additional [proxy interactions](proxy.md) and the remaining Array methods. Retain the entire independent inventory and the existing resource and portability checks.

## Binary storage

Fixed and growable buffers share storage across typed arrays and DataView. Growth preserves the prefix and zeroes new bytes. A slice has independent storage and checks the species result. Transfer, ordinary resize, and host detachment reject shared receivers. By default the backing allocation remains local to the task.

On targets supporting 64-bit and pointer atomics, the host-memory feature exposes `SharedBlock::new(len, maximum, limit)` and `Task::with_shared_memory`. Clone a block handle into independent tasks to make it available as the configured namespace's `shared` property. Each task has its own wrapper and prototypes. The backing store reserves the maximum size in advance and each importing heap budgets the full allocation. Naturally aligned integers share sequentially consistent 64-bit words. Updates retry on conflicting changes to neighboring lanes. An unaligned DataView operation spanning two words or a bulk copy can be observed in parts.

Atomics integer operations capture the initial view length before index conversion and revalidate storage after guest conversions. The final read and update are one non-suspending interpreter step. Local and cross-agent waitAsync queues use the backing buffer and byte offset, so overlapping views can notify one another in FIFO order. Without a host scheduler, synchronous waits return immediately on a mismatch or zero timeout and report an unsupported host binding if they would block. A configured [agent host](native-modules.md#agent-host) controls blocking permission, monotonic time, sleep and cancellation. When blocking is forbidden, synchronous wait throws TypeError after observable argument conversions.

Hosts can opt in to finite deadlines with `Task::set_wait_for_timers(true)`. After `Progress::Paused`, check `waiting_ms()`. If a deadline is present, supply elapsed time through `advance_waits(Duration)` before resuming. The host controls the clock. No OS timer or thread is created. An exported block has 32 pending waiter slots. Additional subscriptions fail with a resource limit. The shared queue serializes registration, cancellation, and notification with a short spin lock. No guest or host callbacks run under that lock. With timer polling enabled, an infinite peer wait reports positive infinity. The host must poll with `advance_waits` on the waiting task to deliver notifications, even when elapsed time is zero. A local infinite wait alone does not keep a task alive. Terminal tasks cancel outstanding subscriptions. Completed tasks cannot be restarted by advancing time.


`ruvex-buffer` implements the storage operations below the JavaScript object layer. Run `cargo buffer` to exercise the library on its own. It uses `no_std` and `alloc`, without VM, heap, parser or I/O dependencies.

- A block owns its bytes. It distinguishes attached empty storage from a detached block. A maximum permits resizing. Shrinking can retain capacity, and regrowth zeroes the exposed bytes. Size zero releases the reservation.
- The caller supplies the available backing capacity, including the current reservation. Growth beyond capacity checks space for both buffers before allocating a replacement. Allocation or limit failure leaves the source unchanged. Transfer detaches the source only on success. The limit excludes allocator overhead.
- A view holds a byte offset, an element width and a fixed or tracking extent. It contains no pointer. Explicit zero length remains fixed. Tracking lengths include only complete elements. Bounds are recomputed against the supplied block. Regrowth can restore a previously invalid fixed view.
- An element write checks the index and the input width before copying any bytes. Numeric conversion and endianness belong to the operation requesting the bytes.

### ArrayBuffer and DataView

A buffer object keeps its backing block alive. Each DataView traces that original buffer through a heap handle, even after transfer detaches it. Views share the existing reservation. A transfer creates a new buffer and leaves existing views on the detached source. Shrinking and regrowing a block can restore a fixed view without restoring discarded bytes.

The Script entry point exposes [ArrayBuffer](https://tc39.es/ecma262/2026/#sec-arraybuffer-objects) construction, size and attachment queries, resizing, slicing with an observable `constructor` and `Symbol.species`, transfer, transfer to fixed length and view detection. A byte request or declared maximum beyond the host's single-block limit raises `RangeError`. Running out of the live heap budget remains a host failure. Copying, zeroing and allocating a large range still take time inside one operation.

The [DataView](https://tc39.es/ecma262/2026/#sec-dataview-objects) getters and setters cover signed and unsigned 8, 16 and 32-bit integers, 64-bit BigInt and 16, 32 and 64-bit floats. Multibyte operations default to big endian. Conversion can run guest code that changes the block. The final access checks the current view bounds after any such conversions. For example, a value conversion can grow a tracking view before a write. An invalid view raises `TypeError`, while an access outside a valid view raises `RangeError`. The [byteLength](https://tc39.es/ecma262/2026/#sec-get-dataview.prototype.bytelength) and [byteOffset](https://tc39.es/ecma262/2026/#sec-get-dataview.prototype.byteoffset) getters follow the 17th edition when the view is out of bounds.

Use `cargo mem` to test attachment, capacity and reachability, and `cargo binary` to run Scripts with suspension and collection. The [integer-indexed object rules](https://tc39.es/ecma262/2026/#sec-typedarray-exotic-objects) apply to typed arrays. DataView uses explicit byte accessors.

### Typed arrays

The [typed array constructors](https://tc39.es/ecma262/2026/#sec-typedarray-objects) share a common prototype and use little-endian storage for multibyte elements. Byte offsets must be aligned to the element width.

| Bytes | Number elements | BigInt elements |
|---:|---|---|
| 1 | Int8, Uint8, Uint8Clamped | |
| 2 | Int16, Uint16, Float16 | |
| 4 | Int32, Uint32, Float32 | |
| 8 | Float64 | BigInt64, BigUint64 |

Construct a view from a length, an ArrayBuffer or SharedArrayBuffer, another typed array, an iterable or an array-like object. A buffer argument shares storage. A typed array argument copies the values and rejects a change of numeric domain. Iterable construction collects the values before conversion. Array-like construction interleaves reads and conversions. The inherited `from` and `of` methods check the result of a custom constructor before writing elements.

```js
let samples = Uint16Array.of(4, 12, 21);
let tail = samples.subarray(1);
tail[0] = 20;
samples.map(x => x * 2).at(-1) // 42
```

Integer writes wrap to the element width. Uint8Clamped saturates and rounds ties to even. BigInt views preserve all 64 bits across reads, calls and garbage collection. An inline magnitude holds the two words independently of the backing buffer.

- An indexed element has no stored property record. Reads, own descriptors, deletion and key enumeration consult the current buffer. Positive in-range indices precede ordinary properties. A canonical numeric key outside the valid range stops lookup, including through the prototype chain. For example, `"01"` can name an ordinary property, `"-0"` cannot, and a numeric expression evaluating to negative zero selects element zero.
- Element assignment converts the right-hand side before checking the current bounds. A conversion can grow, shrink or detach a buffer. Descriptor definition checks the index and attributes before converting the requested value. An invalidated typed view reports zero length and offset while retaining its buffer.
- `subarray` shares storage with the original view. Omitting the end preserves length tracking on a tracking source. Search with `indexOf` or `lastIndexOf` visits individual indices under the instruction budget. The initial implementation limits an indexed view to at most 2³² − 1 elements, subject to the smaller live heap and address-space limits.
- [set](https://tc39.es/ecma262/2026/#sec-%typedarray%.prototype.set) converts the offset before observing the target range. An array-like source supplies its length once. Each element read and conversion can run guest code. A later failure preserves earlier writes. Typed sources bypass property access and use their live byte ranges.
- [copyWithin](https://tc39.es/ecma262/2026/#sec-%typedarray%.prototype.copywithin) resolves the arguments against the initial length. A positive copy checks the current range again and respects a shortened tracking view. A zero-length request returns the receiver without a second check.
- [fill](https://tc39.es/ecma262/2026/#sec-%typedarray%.prototype.fill) converts the value before either boundary. It rechecks the view after those conversions, including for an empty interval. A shortened tracking view limits writes and growth cannot extend the original interval. Each step writes up to 4,096 bytes.
- The two copy operations move up to 4,096 bytes per charged step. The VM keeps a rooted source view and relative positions between steps. Copy direction accounts for absolute byte offsets, including overlapping subarrays. Same-type copies preserve the original bits. Overlapping copies between different types can require a temporary snapshot charged to the heap. See the [movement checks](../tools/README.md#bounded-byte-movement).
- `map`, `filter`, `slice` and `subarray` observe species constructors. `with`, `toReversed` and `toSorted` allocate a result of the original element type. Callbacks observe the current element at each visit after the traversal takes its initial length.
- `sort` and `toSorted` use a stable merge with two private work areas. Comparisons can interrupt execution, run conversions or throw. The algorithm writes the sorted values only after comparisons finish. Effects performed directly by a comparator remain observable.
- `toLocaleString` invokes each non-nullish element's method using the original receiver. The default uses a comma separator and the engine's decimal formatting. Locale selection and Intl remain out of scope.
- [Uint8Array codecs](https://tc39.es/ecma262/2026/#sec-uint8array) include `fromHex`, `fromBase64`, `setFromHex`, `setFromBase64`, `toHex` and `toBase64`. Decoders observe the available destination length. A malformed chunk can raise a syntax error after previous chunks have been written. Encoding and decoding use fallible storage and can take time proportional to the input inside one operation.

### Indexed access and copying

Numeric register keys and constant indices can read an element without constructing a decimal property name. A nonnegative integral Number in the index range selects the same slot as its canonical numeric string. Numeric negative zero selects element zero. A missing typed element returns undefined without consulting the prototype. Ordinary properties on ArrayBuffer and DataView still use property lookup.

For a direct store the input must already be a Number for a numeric view or a BigInt for a BigInt view. The interpreter reduces the latter to its low 64 bits. A pending conversion, proxy, string input or mismatched numeric domain takes the general path. In particular a store outside the view still performs observable conversion before ignoring a value.

Each transfer step validates the complete source and destination intervals before borrowing storage. Copies of the same type preserve NaN payloads. The two BigInt formats also preserve the same bits. Other conversions use disjoint slices or a snapshot. A single overlapping element can be staged in eight bytes. No borrowed range survives an interrupt or guest call.

Run `cargo view-access` for the guest scripts and `cargo mem` for the element-pair matrix and backing store checks.

An embedder can opt into [buffer detachment and collection](native-modules.md#task-scoped-memory-operations) during a getter or conversion. The same alias and range checks apply when a call resumes. See the [DataView checks](../tools/README.md#memory-hook-conformance).

Run `cargo value` for canonical numeric spellings, `cargo mem` for aliasing and virtual properties, `cargo builtins` for the codecs and `cargo binary` for the full guest paths. Run `cargo elements` for element conversions and method behavior across suspension and collection. SharedArrayBuffer, Atomics and cross-realm behavior remain open.
