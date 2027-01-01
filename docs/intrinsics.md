# Intrinsic calls and task-local state

## Build scopes

The register interpreter can still be compiled and tested without a compiler, standard library or embedding layer. The library uses value and heap operations. The engine binds an installation procedure and a step procedure to a new task. No built-in requires a parser hook at the call site. A standalone VM with no provider reports an unsupported operation when it needs the service. A trusted provider is an internal Rust extension point. The interface makes no untrusted native code or general host call guarantees.

| Edit | Narrow check | Integration check |
| --- | --- | --- |
| Property storage and identities | `cargo mem` | `cargo intrinsics` |
| Descriptors installed on the realm | `cargo builtins` | `cargo intrinsics` |
| Interpreter service protocol | `cargo vm-all` | `cargo intrinsics` |
| Name resolution | `cargo lower` | `cargo bindings` and `cargo intrinsics` |
| Portable encoding | `cargo image` | Produce once and execute the same images on both targets |

## Name resolution and identity

The compiler checks parameters, lexical bindings, captured cells and named function identity before selecting a global instruction. A global load or store names a UTF-16 constant. No table index, heap handle, native function pointer or ABI data is serialized. The same register call handles direct property access, computed names, detached values, function arguments and replacements. A library method can be shadowed, replaced or deleted.

An isolated task creates a private binding record and the Object, Array, Function, String and supported Error prototypes on first demand. Number and Boolean each have a separate installation step. Number supports `toFixed`, `toPrecision` and `toExponential` with decimal rounding, including halfway values and subnormals. Constructor bindings are writable. The original prototypes survive reassignment through independent realm roots. Allocation failure during installation never publishes partial bindings. Objects made before installation resolve their implicit prototype against the installed roots. A null prototype remains distinct. Cycle checks follow the resolved links. The roots participate in collection throughout the life of the task.

### Method installation

The [method tables](../crates/intrinsics/src/realm/tables.rs) store immutable UTF-16 names, arities and library identifiers. Construction checks for duplicates and excludes numeric names and array length. The heap checks the owner and reserves the whole list before inserting its fields in declaration order. Every realm owns its descriptors. Deleting a member, replacing a method or freezing its owner affects only that instance.

First observation of a deferred method creates a callable and stores its identity in the original field. The callable’s length and name use ordinary descriptors, as do eagerly installed constructors. Managed byte counts include the fields and dynamic labels. They exclude the shared read-only tables, allocator slack and runtime code. A declaration alone does not imply support for calling the method.

The ArrayBuffer, DataView and typed array method tables use the same checked layout. Native function objects reuse constant spellings for `name` and `length` while keeping values and attributes local to the realm. The private registry retains the original array iterator and [array stringifier](https://tc39.es/ecma262/2026/multipage/indexed-collections.html#sec-%typedarray%.prototype.tostring). In particular, replacing `Array.prototype.toString` before the first typed array is created cannot change the initial value on the shared typed array prototype.

## Global object and URI functions

In a Script, the initial value of `globalThis` is the global receiver. Replacing
that property leaves the receiver unchanged. Own data property checks see
shared Script variables and supported global built-ins. Lexical declarations
stay private. Deleting a configurable lazy binding releases its value and
prevents reinstallation. A later assignment can create an enumerable
property on the global receiver. Reconfiguring an intrinsic as enumerable
preserves its original key position. Deleting and recreating it gives it a new
position. Global spread and rest snapshot own keys, then check current
enumerability before reading each included value. A for-in cursor also tracks
non-enumerable names that shadow inherited properties.

`encodeURI` preserves reserved delimiters and `#`. `encodeURIComponent`
escapes them. `decodeURI` preserves the original spelling of their percent
escapes, including hex digit case. Invalid UTF-8 escapes and unpaired
surrogates during encoding raise `URIError`. The legacy `escape` and
`unescape` functions operate on UTF-16 code units. The implementation
coerces the input once and measures output length before allocation.

## Numeric prefixes

The global `parseInt` and `parseFloat` functions initially share identities
with their respective properties on `Number`. Replacing or deleting one
property leaves the other intact, even if the other owner is installed later.

`parseInt` converts its first argument to a string before converting the
radix. It accepts bases 2 through 36, infers hexadecimal from a leading
`0x` or `0X` when appropriate, and stops at the first invalid digit.
A bounded unsigned accumulator retains up to 1024 bits. The integer
conversion rounds once to binary64, then applies the sign to preserve
negative zero. `parseFloat` consumes the longest decimal prefix or
`Infinity`. An exponent marker without digits is left outside the prefix.

## Supported calls

- `Function.prototype.call`, `apply` and [bind](calls.md#bound-functions) use the same register call boundary.
- Object construction for nullish arguments, existing objects, numbers, booleans and strings. Array construction accepts a length or items. [Array.from, Array.of, map and filter](arrays.md#creating-and-transforming-arrays) also support user-supplied result constructors within the active realm.
- Reflect.get and Reflect.set accept a separate receiver. Reflect.has follows the prototype chain without invoking accessors. Reflect.ownKeys includes non-enumerable names and symbols. The descriptor, deletion, prototype and extensibility methods operate on supported objects. A rejected operation can return false while exceptions from conversions and accessors propagate. [Proxy operations](proxy.md) can suspend during trap lookup, trap execution and validation. Cross-realm construction remains open.
- [Reflect.apply and Reflect.construct](calls.md#reflective-calls) forward array-like inputs through the same register call paths as ordinary functions and constructors.
- [Array.prototype.shift, unshift, fill, copyWithin and reverse](arrays.md#moving-elements-in-place) use strict writes and deletions on boxed receivers.
- [Array.prototype.slice, splice and concat](arrays.md#copying-and-splicing) preserve holes and use the current realm's species constructors.
- [Array.prototype.at, includes, indexOf and lastIndexOf](arrays.md#array-search-and-relative-indexing) support generic array-like receivers and sparse arrays.
- [Array.isArray](https://tc39.es/ecma262/2026/#sec-array.isarray) checks the storage kind. Inheriting Array.prototype alone does not turn an object into an array.
- [Object.hasOwn](https://tc39.es/ecma262/2026/#sec-object.hasown) checks the receiver before converting a key. Ordinary string-hint key conversion can invoke user getters and methods. [Object.keys](https://tc39.es/ecma262/2026/#sec-object.keys) enumerates own enumerable string names without invoking the corresponding getters. String indices use UTF-16 units.
- [Object.defineProperty](https://tc39.es/ecma262/2026/#sec-object.defineproperty) collects the six descriptor fields in order into a private null-prototype record. Getter effects can alter later fields. Data and accessor definitions distinguish absent fields from explicit undefined. Sparse length reduction uses the same descending deletion steps as assignment. [Object.freeze](https://tc39.es/ecma262/2026/#sec-object.freeze) prevents extension and visits each own field, preserving accessor identity and severing mapped parameter aliases.
- [Push](https://tc39.es/ecma262/2026/#sec-array.prototype.push) and [pop](https://tc39.es/ecma262/2026/#sec-array.prototype.pop) operate on the received object, including borrowed methods and supported accessors. They use ordinary strict assignment and deletion.
- The typeof instruction distinguishes functions and other objects. Missing identifiers yield the undefined type string. A binding in the temporal dead zone still throws.

## Suspension and limits

A service step borrows the caller window, the verified program and the current heap. A pending getter resumes the same read with its reply. An accepted setter advances its cursor before guest entry. Intermediate arrays, descriptor snapshots, converted keys and saved results remain roots. Explicit register inputs and the return destination survive variable arity calls. Each extra visit to the call instruction pays another unit. An unsupported operation exits explicitly. A JavaScript error, a storage fault and exhausted fuel are separate outcomes.

A [linked Script group](scripts.md) shares this service inside one verified program. Loading further independent programs into a live realm remains open. Other open work includes callable built-ins used as implicit getter or setter callbacks, boxing for the remaining primitive types, full coercion of object lengths, full Function and Object prototype behavior, remaining static methods and interactions with host objects. Some known methods have callable identities but lack algorithms. Calling them reports an unsupported result. No Test262 harness is injected by these services. Initialization currently creates a bounded group of objects in one step. Allocation cost and worst-case work per step still require measurement.

## String receivers and UTF-16 operations

Default `toUpperCase` and `toLowerCase` use Rust scalar mappings and preserve
unpaired surrogates. For the final sigma rule, the scan skips case-ignorable
characters using the same Unicode ranges as regular expressions. A mapping
can expand to several scalars. Conversion measures the result before allocation
and retains the original string when no units change. For `toLocaleLowerCase` and `toLocaleUpperCase`, the core validates
all supplied locale identifiers and selects the first language. Turkish,
Azerbaijani and Lithuanian use contextual Unicode mappings. The core
recognizes their common language aliases and does not install an Intl
namespace. With a provider, locale canonicalization uses its full data.
Locale list access follows receiver conversion and can suspend at each
getter or string conversion.


Calling String returns text. Constructing it or boxing a primitive string through Object produces a [String exotic object](https://tc39.es/ecma262/2026/#sec-string-exotic-objects). String.prototype carries the empty string. String.prototype.valueOf and toString require a primitive string or a branded receiver. Inheriting from that prototype alone does not grant the brand.

Each box has a fixed, non-enumerable length. Its [indexed properties](https://tc39.es/ecma262/2026/#sec-stringgetownproperty) are enumerable, read-only and non-configurable. Each denotes one UTF-16 unit. A surrogate pair occupies two indices. Own keys include the virtual indices in ascending order before other integer keys and ordinary names. A dynamic string can be shared with the box. Keeping one extracted unit alive can retain the backing text after the box is collected.

| Operation | Behavior in the current interpreter |
| --- | --- |
| fromCharCode, fromCodePoint, charAt, charCodeAt, codePointAt, at | Preserve the distinct index ranges and code point rules. |
| slice, substring, substr | Apply each method's negative-index, length and endpoint rules. |
| indexOf, lastIndexOf, includes, startsWith, endsWith | Match UTF-16 units. Short searches use windows. Longer searches check scratch space before constructing a prefix table. |
| trim, trimStart, trimEnd | Use the ECMAScript whitespace and line terminator set. The legacy aliases reference the same functions. |
| [isWellFormed](https://tc39.es/ecma262/2026/#sec-string.prototype.iswellformed), toWellFormed | Detect isolated surrogates or replace each with U+FFFD. |
| concat, repeat, padStart, padEnd | Convert arguments in order, check output size and preserve partial padding units. |
| [split](https://tc39.es/ecma262/2026/#sec-string.prototype.split) | Handle a string separator or undefined. Even a zero limit observes separator conversion. Emit at most one piece per continuation. |
| [String.raw](https://tc39.es/ecma262/2026/#sec-string.raw) | Read the raw collection, its length, indexed segments and substitutions in order. Call the function directly with a template-like object. |

Calls into guest getters and conversion methods can suspend. Completed operands remain traced across interruption. A scan or buffer copy within one step can still take time proportional to the input or requested result. Split checks the `Symbol.split` method on an object separator before receiver conversion. Regular expressions, other string protocol hooks, Unicode normalization and case mapping remain open.

Run `cargo builtins` for data algorithms and `cargo strings` for receiver behavior, observable conversions, interruption and collection. Use `cargo intrinsics` for the surrounding library boundary.

### Search and replacement

String search and replacement consult the corresponding well-known symbol
before coercing the receiver. For a regular expression, `replaceAll`
first checks for the global flag. Empty string searches advance one UTF-16
unit. Global regular expressions advance by code point in Unicode modes.

The default regular expression search restores the previous `lastIndex`
after normal execution, before reading the result index. An exception from
`exec` skips restoration. Replacement collects all match objects before
calling a replacement function. Capture reads and conversions can suspend.
The template scanner supports numbered and named captures, the matched text,
prefix, suffix and literal dollar signs. Returned callback strings are
inserted verbatim. The final allocation is bounded by the task heap.

### Regular expression splitting and iteration

The default `Symbol.split` and `Symbol.matchAll` methods select a constructor
through `Symbol.species`. Splitting adds the sticky flag, checks the result
limit after every substring and capture, and advances after an empty match.
The match iterator copies the original last index to its matcher. Each
`next` observes the current `exec` and can suspend during an accessor,
call or conversion. Empty matches advance by code point in Unicode modes.
Exhaustion releases the private matcher record while preserving the iterator
brand. String `matchAll` requires a global regular expression. Calling the
symbol method directly also supports a single match.

In non-Unicode patterns, decimal escape interpretation depends on the
total capture count, including forward references. Escaped parentheses
and parentheses in character classes do not introduce captures. Legacy
octal interpretation is confined to non-Unicode patterns.

## Strings, JSON and callable prototypes

[JSON.stringify](json.md) escapes control characters and unpaired surrogates. [JSON.rawJSON](https://tc39.es/ecma262/2026/#sec-json.rawjson) validates a single primitive without rounding its digits or normalizing escapes. A branded null-prototype object retains the original text as a frozen, enumerable field. Copying a field does not copy the brand. The parser and serializer retain explicit traversal state across revivers, hooks and replacers.

Function.prototype is callable and linked to Object.prototype. Ordinary callables inherit restricted access to caller and arguments. This implementation does not expose active frames through legacy non-strict introspection. Dynamic Function construction uses the runtime compiler and is subject to dynamic code limits. [Error.isError](https://tc39.es/ecma262/2026/#sec-error.iserror) checks internal error identity independently of prototype changes. Object.is, getPrototypeOf and own-name enumeration operate within the represented value set. Reflection over incomplete intrinsic surfaces still needs coverage.

## Ordinary reflection and built-in identities

The supported subset includes [Object.getOwnPropertyDescriptor](https://tc39.es/ecma262/2026/#sec-object.getownpropertydescriptor), Object.getOwnPropertyDescriptors, hasOwnProperty and propertyIsEnumerable. The first two return fresh descriptor records. A data record exposes the current value, including a mapped argument. An accessor record exposes the getter and setter without calling either. String indices and length have separate attributes. A field named __proto__ in a result is an own data field. The plural operation includes symbol keys on objects, arguments and the represented intrinsic prototypes.

[Object.create](https://tc39.es/ecma262/2026/#sec-object.create) accepts an object or null prototype. An omitted or undefined second argument leaves the object empty. An explicit descriptor map uses the same algorithm as [Object.defineProperties](https://tc39.es/ecma262/2026/#sec-object.defineproperties). Object.setPrototypeOf, isPrototypeOf and the inherited __proto__ getter and setter use actual prototype links. Frozen objects and cyclic prototype attempts have separate tests. Deleting the accessor removes its effect. Function.prototype.call and apply use [the interpreter's forwarding protocol](calls.md#forwarding-a-call).

Register built-in properties in enumeration order during realm installation. Where identity need not be shared with an alias, keep the method code and arity in a deferred data slot. A value read materializes the function, name and length once. Publish only after every allocation succeeds. Attribute queries and key enumeration do not require function objects. Redefinition, deletion, freezing and first observation must all respect the same descriptor. Aliases and restricted accessors share the original object. Use `cargo mem` for allocation failure and retry tests and `cargo forwarding` for observable identity.

A function-valued descriptor only establishes identity and shape. Invocation of methods without an algorithm, including many array and string methods, remains unsupported. Other gaps include dynamic generator construction and interactions between proxies and unimplemented built-ins.

## Defining multiple properties

[ObjectDefineProperties](https://tc39.es/ecma262/2026/#sec-objectdefineproperties) has two observable stages.

1. Snapshot the source's own string keys, including currently non-enumerable ones. Recheck each descriptor's enumerability at its turn. Read the value once and collect its [descriptor fields](https://tc39.es/ecma262/2026/#sec-topropertydescriptor) in order, including inherited attributes. A failing conversion stops before any requested definition. Effects of user getters remain visible.
2. Apply the collected descriptors in key order. A failed definition leaves previous writes in place. For an object-valued array length, [ArraySetLength](https://tc39.es/ecma262/2026/#sec-arraysetlength) performs two observable conversions before checking writability. A failed shrink can remove higher indices before it encounters a non-configurable element.

The task traces private snapshots across getter calls, budget pauses and collection. These records consume managed storage. Work per instruction still depends on key length and property lookup cost. Proxies and operations on a protected global record are outside this path. Run `cargo descriptors` to compare uninterrupted execution with collection and a pause after each step.

## Operator conversions

Arithmetic, bitwise and relational operations on supported ordinary objects use [OrdinaryToPrimitive](https://tc39.es/ecma262/2026/#sec-ordinarytoprimitive) with the numeric preference. Both expressions are evaluated before the first conversion. The left result stays live across conversion of the right operand. A repeated receiver such as `o+o` can consequently supply two different values. [Addition](https://tc39.es/ecma262/2026/#sec-applystringornumericbinaryoperator) selects string concatenation or numeric addition after conversion. A mixed BigInt and Number operation can still throw.

A getter can provide a callable method. If the method returns an object, lookup continues with the next method. An exception stops the sequence. The original register operands and the completed left value remain traced during calls. Returning from a getter or method resumes the operator at its own instruction. Strict equality, two object identities and comparisons with null or undefined bypass user conversion. The [loose equality](https://tc39.es/ecma262/2026/#sec-islooselyequal) path can convert an object compared with a primitive number, boolean, string or BigInt.

The `Symbol.toPrimitive` hook receives the operation hint and must return a primitive. The Date implementation uses UTC for local operations and supports ISO timestamps and its own UTC and local output forms. Locale-specific formatting remains incomplete. The CLI supplies Unix milliseconds for current-time operations. Embedders can opt in via `Task::set_wall_clock` or `execute_with_clock`. Without a clock, current-time requests report an unsupported host binding. Explicit dates require no clock.

`Date.prototype.toTemporalInstant()` converts a valid timestamp to an exact nanosecond instant. `Temporal.Now` reads the task clock at millisecond precision, defaults to UTC, and accepts fixed offsets for ISO projections. Without a host clock, reading the time reports an unsupported host binding. The partial `Temporal.Instant` API supports construction, epoch factories and accessors, ISO parsing with explicit offsets, comparison, equality, rounding and ISO serialization. Formatting accepts fractional digits, smallest time units down to nanoseconds, rounding modes, UTC and fixed minute offsets. When a date-time supplies the zone, its bracketed identifier takes precedence over the numeric offset. The parser validates annotation syntax without consulting a time-zone database. Other Temporal families currently have configurable placeholder getters reporting an unsupported feature. Their descriptors are provisional. Instant addition and subtraction accept ISO duration strings and duration-like objects. Nonzero calendar units and mixed signs are rejected. Instant differences return Duration objects with signed, balanced fields. Duration supports construction, ISO parsing and serialization, field replacement, sign changes, fixed-length addition, subtraction and comparison. Duration comparison, rounding and totals accept ISO date strings, branded date and date-time values, and UTC or fixed-offset zoned anchors. The relativeTo option also accepts date field objects with optional time, offset and timeZone fields. Without a time zone, the calendar date anchors the operation. String conversion accepts fractional precision and rounding options. Temporal date and time `toLocaleString` methods validate the receiver, locale list and formatting options before producing ISO text in the standalone core. Plain values check time zone syntax and retain their wall-clock fields without a regional lookup. Instant applies a supported fixed offset. A supplied `timeZone` is forbidden on ZonedDateTime. Date and time styles cannot be mixed with individual components. Explicit `hourCycle` selects h11, h12, h23 or h24 in the standalone display. After both options are validated, `hour12` overrides the cycle with h12 or h23. Twelve-hour output uses AM and PM. Hour 24 preserves the same local date. Locale-specific patterns and day period names require a provider. ZonedDateTime supports UTC, UTC links, the fixed IANA names from Etc/GMT+12 through Etc/GMT-14, and numeric minute offsets. The IANA names follow POSIX signs, so Etc/GMT+1 is one hour west of UTC. A named zone retains its identifier for display. UTC links compare equal to UTC, while a numeric offset remains a distinct zone. Regional time zone rules require a provider. Annotated ISO strings support offset conflict policies. Comparison uses the instant, while equality also checks the zone. Fixed-offset arithmetic preserves local calendar semantics. Differences in hours or smaller units use elapsed time across zones. Calendar differences require matching zones. Day rounding validates both midnight boundaries. String formatting rounds the instant before applying its offset and supports independent calendar, offset and time zone annotations. Object input and field replacement support explicit offsets, overflow policies and ordered property conversion. PlainDate and PlainDateTime can be projected into UTC or a fixed offset. Transition queries validate direction and return null for those zones. Regional transitions remain pending. PlainYearMonth and PlainMonthDay retain ISO reference dates and support string parsing, field access, comparison for equality and conversion to a date. Both types accept field objects and partial updates. Month-day overflow uses the supplied ISO year before normalization to the reference year. ISO year-month arithmetic supports year and month shifts and rounded differences. PlainDateTime combines ISO dates and wall times with nanosecond precision. It supports construction, ISO strings, comparison and conversion to and from date and time values. Addition and subtraction balance nanoseconds across midnight and apply calendar overflow rules. Rounding supports days through nanoseconds. Property bags and partial field replacement share ordered field conversion and overflow checks with PlainDate. String formatting supports calendar annotations, fractional precision and rounding across date boundaries. Date-time differences balance clock and calendar units, with signed rounding and nanosecond precision. Day and week durations can round beyond the supported date endpoints. PlainTime supports nanosecond fields, ISO parsing, comparisons, wrapping addition and subtraction, rounded differences and string formatting with explicit precision. Object conversion and partial field replacement support overflow policies. Standalone rounding wraps at midnight. ISO PlainDate supports construction, property bags, partial field replacement with overflow handling, calendar fields, date arithmetic, relative differences with calendar-aware rounding and calendar annotations. Calendar conversion accepts ISO identifiers, ISO date and time forms, and branded PlainDate values. Non-ISO calendar arithmetic is pending. Calendar-relative calculations, localized formatting and named regional time zones remain incomplete.

 Run `cargo conversions` for operators, callback order, collection and exception recovery.

## Object integrity

`Object.preventExtensions` prohibits adding own properties. It leaves existing descriptors alone. `Object.seal` also clears configurability. `Object.freeze` further clears writability for data properties, including array length. Accessors retain their getter and setter identities. Sealing a writable mapped argument keeps its parameter link. Freezing takes a snapshot of the current value and breaks that link.

`Object.isExtensible` reads the storage flag. `Object.isSealed` and `Object.isFrozen` reject extensible objects before testing their own attributes. The tests never invoke guest getters. Each visit to an own key consumes fuel. A sealed empty array still has a writable length and therefore fails the frozen test. Primitive inputs are non-extensible, sealed and frozen. The three mutating operations return a primitive input unchanged. Mutating a protected global remains unsupported.

Run `cargo intrinsics` for sparse arrays, accessors and mapped arguments, and `cargo bound` for the independence of a bound function and its target.

## Numeric and Boolean wrappers

The engine installs each constructor and its original prototype on first use. Loading the global, boxing a primitive or resolving an inherited method can request the family. A failed installation leaves no binding or prototype root. Replacing the global never replaces the intrinsic prototype. An absent numeric index or length on the pristine chain requires no allocation.

| Package | Responsibility | Independent checks |
| --- | --- | --- |
| Heap | Distinguish numeric and Boolean payloads from call targets, root the two prototypes per task and preserve payloads across prototype mutation | Object identity, non-callability, signed zero, collection and header size |
| Integer | Reuse `Ref::as_number` for explicit BigInt conversion and verify rounding and sticky remainders | Ties in both directions, carry, overflow and both signs |
| Intrinsics | Constructor descriptors, prototype links, constants and method identities | No guest compilation required |
| VM | Route ordinary property access, call receivers and primitive conversion through the active realm | Getters that pause or throw, no duplicated effects and independent call frames |
| Engine | Implement the two constructors, `Object` conversion, prototype methods and type checks | Direct, forwarded, bound and constructed calls |
| Compiler | Resolve global names through ordinary bindings after registration | Shadowing, rebinding and linked Scripts |

[Number](https://tc39.es/ecma262/2026/#sec-number-constructor-number-value) distinguishes an omitted argument from explicit undefined and accepts BigInt through explicit numeric conversion. Implicit conversion must retain its own error semantics. [Boolean](https://tc39.es/ecma262/2026/#sec-boolean-constructor-boolean-value) tests truthiness without invoking conversion hooks. Both return primitives as functions and distinct objects as constructors. A Boolean wrapper containing false is truthy. Prototype walks alone cannot establish the receiver's [number](https://tc39.es/ecma262/2026/#sec-thisnumbervalue) or [Boolean](https://tc39.es/ecma262/2026/#sec-thisbooleanvalue) brand.

[ToObject](https://tc39.es/ecma262/2026/#sec-toobject) and [non-strict receiver binding](https://tc39.es/ecma262/2026/#sec-ordinarycallbindthis) are separate operations. Multiple reads of a non-strict function's numeric or Boolean receiver observe the same box within a call. Strict functions keep the primitive. A stored wrapper remains a task-local object, so this work requires no new RVBC pointer or native method identifier.

The integer conversion used for numeric literals already supports single-rounding binary64 conversion. Run `python -B tools/workspace.py test crates/integer/tests/rounding.rs` to exercise 15,862 bit comparisons covering both signs, canonical zero, exact small values, even and odd midpoint ties, sticky bits, significand carry and overflow. This checks the numerical primitive independently of the constructor and its guest conversions.

`Number.isFinite`, `Number.isNaN`, `Number.isInteger` and `Number.isSafeInteger` reject non-number inputs without coercion. Decimal formatting uses the shared number conversion. For other radices, integer conversion divides a bounded 1024-bit magnitude. Fractional inputs are supported for power-of-two radices. Other nondecimal fractions, locale formatting, fixed and precision formatting, exponential formatting and the two parsing methods still lack complete algorithms.

Run `cargo wrappers` for direct and bound calls, constructor conversion, strict accessors, prototype mutation and collection between individual fuel units. The payload lives only in the heap. The portable image stores no private object layout.

## BigInt conversions and wrappers

[BigInt](https://tc39.es/ecma262/2026/#sec-bigint-objects) is callable and has no construct operation. The explicit call accepts an integral finite Number, including both zeros, through [NumberToBigInt](https://tc39.es/ecma262/2026/#sec-numbertobigint). It decodes the actual binary64 significand and exponent, including values wider than a machine word. Fractions and non-finite numbers throw RangeError. [ToBigInt](https://tc39.es/ecma262/2026/#sec-tobigint) rejects Number inputs. String parsing preserves the distinction between invalid syntax and exhausted host resources.

[asIntN](https://tc39.es/ecma262/2026/#sec-bigint.asintn) and [asUintN](https://tc39.es/ecma262/2026/#sec-bigint.asuintn) convert the width first. A zero width still requires conversion of the value. Values already known to fit can retain their payload. A result that requires more limbs than the task allows stops before allocating that buffer. The sign bit is evaluated at the requested width even if the last limb is partial.

The [receiver check](https://tc39.es/ecma262/2026/#sec-thisbigintvalue) accepts a primitive or a branded box. BigInt.prototype is an ordinary object. It lacks the boxed payload, as does an ordinary object inheriting from it. Tag lookup follows the prototype chain and observes changes to `Symbol.toStringTag`. Decimal output supplies the non-Intl locale fallback. Other radices from 2 through 36 use bit extraction or division in groups.

For a root BigInt or object, [JSON serialization](https://tc39.es/ecma262/2026/#sec-serializejsonproperty) reads toJSON and calls a callable result with the original receiver and the empty property name. A getter and the method can suspend independently. A returned BigInt still throws TypeError. The result is saved across subsequent wrapper conversion. [Nested traversal and replacers](json.md) use the same hook order for members and array elements.

Run `cargo bigints` for ordinary execution and single-unit resumption with forced collection. The [integer implementation](memory.md#integer-implementation) describes the separate work budget.

## Math operations

The first unresolved access to Math installs a task-owned namespace with eight fixed values and 37 methods. The binding becomes visible after installation succeeds. Assignment, local shadowing and detached function calls use ordinary lookup and call instructions. The global isFinite and isNaN perform numeric conversion. The corresponding Number predicates inspect the input type.

The reductions for [max](https://tc39.es/ecma262/2026/#sec-math.max), [min](https://tc39.es/ecma262/2026/#sec-math.min) and hypot consume arguments in order. Each conversion can suspend. A later exception takes precedence over a partial result, even after NaN or infinity. The extrema distinguish signed zeros. Hypot rescales terms to reduce overflow and underflow.

The pure Rust kernels run without a host math library. Square root uses integer arithmetic on a normalized significand. [f16round](https://tc39.es/ecma262/2026/#sec-math.f16round) rounds directly from binary64 to avoid double rounding. Angle reduction uses 1,344 fractional bits of 2/π for large inputs. Tests compare selected powers, transcendental functions and angular cases with independent references. These samples give no universal accuracy bound for the approximations.

[Math.sumPrecise](https://tc39.es/ecma262/2026/#sec-math.sumprecise) accepts synchronous iterables and rejects non-numbers without coercion. Each finite value is a signed integer multiple of 2⁻¹⁰⁷⁴. A traced accumulator holds 34 words, covering the largest finite significand at its exponent plus 53 carry bits and the sign. Only the final result rounds to binary64. Empty input and a stream consisting wholly of negative zeros yield negative zero. See the [iterator consumption boundary](#iterator-consumption-boundary) for closing behavior.

[Math.random](https://tc39.es/ecma262/2026/#sec-math.random) uses a per-realm counter and a [SplitMix64 permutation](https://gee.cs.oswego.edu/dl/papers/oopsla14.pdf). The high 53 bits yield a number in [0, 1). The sequence is predictable, can repeat between processes and uses no operating system entropy. It is unsuitable for security decisions.

Use `cargo builtins` for the kernels and installation tests, `cargo value` for exact accumulation and `cargo math` for Script execution, callback ordering, collection and resumption.

## Symbols and iteration

[Symbol](https://tc39.es/ecma262/2026/#sec-symbol-objects) creates a fresh identity. A missing description and the empty string are distinct. The current single-realm task owns the registry behind `Symbol.for` and `Symbol.keyFor`. A well-known identity is separate from a registered symbol with the same description. Reassigning a global binding leaves intrinsic identities intact.

Indexed keys precede other strings, followed by symbols in creation order. A delete followed by a new definition moves a symbol to the end of that group. `Object.getOwnPropertySymbols` and descriptor maps expose keys without stringifying them. Object spread copies enumerable symbols. Ordinary string enumeration and for-in omit them. The collector traces a symbol key separately from its data value or accessor pair.

[Primitive conversion](https://tc39.es/ecma262/2026/#sec-toprimitive) first observes the symbol hook. A getter or call can pause with a pending reply. Numeric operators reject a left symbol before converting the right operand. Addition and relational operators first obtain both primitives. A checked [reference key](instructions.md#computed-reference-keys) keeps the same converted name for a read followed by a write.

Arrays and byte views expose keys, values and entries. The string iterator preserves surrogate pairs. Arguments carry their own iterator method. Array and call spread retain the original next method and resume observable reads of done and value. Language-level iterator closing and multi-realm registry sharing remain open.

Run `cargo symbols` for comparisons of continuous execution with single-unit budgets and collection at each pause.

### Iterator consumption boundary

See [template literals](templates.md) for the interaction between tagged calls, raw strings and interpolation.

See [joint iteration and object methods](iteration.md) for multi-source cleanup, property enumeration, record construction and grouping.

[Iterator.prototype.toArray](https://tc39.es/ecma262/2026/multipage/control-abstraction-objects.html#sec-iterator.prototype.toarray), `reduce`, `forEach`, `every`, `some` and `find` read the iterator's next method directly. [Math.sumPrecise](https://tc39.es/ecma262/2026/multipage/numbers-and-dates.html#sec-math.sumprecise) first calls the iterable's symbol method. Until well-known symbols are observable an ordinary array of own numeric data can be summed directly. A hole or accessor causes the unobservable numeric prefix to be discarded and the protocol to run from the start. A getter can install or replace a return method during iteration.

The iterator and original next method survive guest calls. A result's done property is read before value. On exhaustion the value getter is skipped. A failure in next, done or value propagates directly. A rejected input, a failing consumer callback or an early match can require [IteratorClose](https://tc39.es/ecma262/2026/multipage/abstract-operations.html#sec-iteratorclose). A pending throw takes precedence over failures looking up or calling return. On normal early completion a present return method must return an object. A task limit or unsupported feature cannot be intercepted as a JavaScript exception.

[Iterator.from](https://tc39.es/ecma262/2026/multipage/control-abstraction-objects.html#sec-iterator.from) preserves matching iterator identities and otherwise wraps the captured pair. [Iterator.concat](https://tc39.es/ecma262/2026/multipage/control-abstraction-objects.html#sec-iterator.concat) acquires open methods before any source is advanced. Map, filter, take, drop and flatMap use a private traced cursor. Returning before the first advance completes the helper before cleanup. A suspended yield resumes with the helper marked as executing, rejecting recursive entry until the next yield or completion. An active flatMap closes its inner iterator before the outer iterator. Drop skips discarded values without invoking their value getters.

The optional `chunks(size)` and `windows(size, undersized)` helpers extend
the edition 17 surface. Both require a numeric integer from 1 through
4,294,967,295 and validate it before reading `next`. They allocate only for
values actually consumed. Chunks transfer each group to its caller, including
a final incomplete group. Windows retain a private circular buffer and copy
one element per paid step to a fresh array. The default `"only-full"` skips
short input. With `"allow-partial"`, a nonempty input shorter than the window
produces one array. Exhaustion after a full window produces no trailing suffix.

Run `cargo iterators` to compare continuous execution with one-unit budgets and collection at every pause. The helper implementation is specific to synchronous iterators. [Synchronous for-of loops](control.md#synchronous-value-iteration) use the same guest-visible methods. Class-based subclassing and complete asynchronous iterator support remain open.

## Weak references and cleanup

A successful WeakRef construction or dereference keeps the target alive through the current task's microtask checkpoint. A suspended task retains its kept objects. A stale handle cannot resolve to a replacement in a reused arena slot.

FinalizationRegistry traces its callback, holdings, and reserved jobs. Targets and unregister tokens remain weak. Collection queues cleanup only after tracing succeeds. Unregistering a token also cancels pending deliveries. Cleanup timing depends on collection and code must not rely on a particular delivery time.

Promise.try follows ECMA-262 edition 17. It creates a capability before calling the callback, including when the callback returns an existing promise. The two avoids-wrap tests in the pinned inventory exercise later semantics and remain visible in the comparison.
