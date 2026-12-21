# Enumerable properties and joint iteration

## Object methods

`Object.values` and `Object.entries` capture the order of own keys, skip symbols and check each descriptor immediately before reading the corresponding value. For example, a getter can delete a later property or make it non-enumerable. The new state takes effect on that visit. Each pair in the entries result is a fresh array.

`Object.assign` processes sources from left to right. It skips null and undefined sources, includes enumerable symbol keys and uses assignment on the target. Setters and proxy traps run before the next descriptor check. A rejected write throws without undoing earlier writes.

`Object.fromEntries` reads each key and value before converting the key. It defines data properties, including a literal `__proto__`, on a fresh ordinary object. `Object.groupBy` calls the classifier with the value and index and groups by the converted string or symbol key. Its output has a null prototype. Both operations close an active iterator on a consumer failure. An exception from the iterator's own step propagates directly.

## Joint iteration

The synchronous helpers implement the [TC39 joint iteration proposal](https://tc39.es/proposal-joint-iteration/) as an extension. They share the [iterator helper protocol](intrinsics.md#iterator-consumption-boundary). The versioned [ECMAScript 2026 iterator constructor](https://tc39.es/ecma262/2026/multipage/control-abstraction-objects.html#sec-iterator-constructor) provides the edition baseline.

```js
let rows = Iterator.zipKeyed(
    { x: [3, 5], y: [7] },
    { mode: "longest", padding: { y: 11 } }
);
rows.map(row => row.x * row.y).toArray(); // [21, 55]
```

`Iterator.zip` consumes an iterable of sources and returns fresh arrays. `Iterator.zipKeyed` visits enumerable own properties, including symbols. It skips undefined values and returns fresh null-prototype objects. Both helpers capture each iterator and its next method during construction. Each request for a row advances the inputs in order.

| Mode | End condition |
|---|---|
| `shortest` (default) | Stop at the first exhausted input. |
| `longest` | Stop when all inputs are exhausted. Fill missing cells from the captured padding, defaulting to undefined. |
| `strict` | Require simultaneous exhaustion. If the first column ends, check the remaining done flags without reading their values. |

Padding is read only in longest mode. Positional padding is an iterable and keyed padding is read by property. An open padding iterator is closed when enough values have been read.

A traced record holds each position separately. On early termination, live inputs close in reverse order. If a step fails, its source is excluded from cleanup. An earlier exception takes precedence over a later cleanup failure. During a return before the first row, the helper appears exhausted to a recursive call. A return after a yield rejects recursive advancement until cleanup ends.

Private state survives suspension, garbage collection and storage retries. Source acquisition and row production consume the execution budget incrementally. Infinite inputs can exhaust the budget or heap while acquiring a list of sources. Host limits bypass guest handlers. The helpers do not provide asynchronous iteration.

Run `cargo joint-iteration` to test property changes, proxies, symbols, interruption at every step, cleanup and heap pressure.
