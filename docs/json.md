# JSON parsing and serialization

The engine reads and writes UTF-16 and uses the same register callback protocol for JSON, property access and array methods. Both directions keep explicit traversal frames reachable from the active invocation. Run `cargo nested-proxy` for examples that suspend and collect between steps.

```js
const text = '{"count":9007199254740993,"active":true}';
const data = JSON.parse(text, function (key, value, context) {
    if (key === "count") return JSON.rawJSON(context.source);
    return value;
});
JSON.stringify(data);
```

The numeric token survives this round trip because the reviver preserves its spelling. Ordinary numeric conversion can lose precision.

## Parsing

[JSON.parse](https://tc39.es/ecma262/2026/multipage/structured-data.html#sec-json.parse) converts the input to a string before tokenization. It does not invoke the JavaScript source compiler. The parser accepts only JSON whitespace, enforces delimiters, decodes escapes as UTF-16 units and checks the number grammar before numeric conversion. A property named `__proto__` is an ordinary own data property. The last occurrence of a repeated name supplies both its value and its source.

The parser completes the input before calling any reviver. A callable reviver enables capture of the original values and token spellings. On the return walk each property is read again. A primitive gets a source field only when it still matches the saved value under SameValue. Replacing an object invalidates its descendant records. Arrays use a length snapshot and objects use an enumerable key snapshot. A child can change the next sibling before it is read.

Reviver calls receive the holder as their receiver, the name, the current value and a fresh context. Returning undefined deletes a child. Other results request creation of a data property. A rejected change leaves the holder as the internal method left it, while an exception propagates.

## Serialization

[JSON.stringify](https://tc39.es/ecma262/2026/multipage/structured-data.html#sec-json.stringify) builds an ordered, deduplicated property list when the replacer is an array. Indentation is converted after this list and limited to ten code units. A function replacer instead runs after the value's toJSON hook, including for the empty root name. Raw JSON values preserve validated source text.

A container checks its ancestors one step at a time. Encountering the same object on the active path throws TypeError. Reusing it in a sibling is allowed. Enumeration captures the keys before the property reads. Arrays read every index without a presence trap. Unrepresentable object fields are omitted, while unrepresentable array elements produce null. A single heap sequence holds the output across callbacks. The final string takes ownership of its storage.

## Limits

Every token, container, key and callback requires work. Parsing a single long token, quoting a long string or writing indentation can still process many units in one step. Heap limits can interrupt deeply nested or very large inputs. Reviver snapshots increase peak memory. Cross-realm behavior and the remaining host object cases are unverified. See also [nested proxies](proxy.md#nested-targets).
