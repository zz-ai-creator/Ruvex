# Proxy operations

Ruvex implements a subset of the [Proxy internal methods](https://tc39.es/ecma262/2026/multipage/ordinary-and-exotic-objects-behaviours.html#sec-proxy-object-internal-methods-and-internal-slots). Run `cargo proxy` for focused integration tests.

```js
const pair = Proxy.revocable({ value: 21 }, {
    get(target, key, receiver) {
        return Reflect.get(target, key, receiver) * 2;
    }
});
const answer = pair.proxy.value;
pair.revoke();
answer;
```

The result is 42. Another property read after revocation throws a TypeError.

## Dispatch and lifetime

The heap stores the target and handler together. Revocation removes the proxy's link to that record and makes further calls to the revoker harmless. A suspended operation roots the pair it observed before reading the trap. Revoking inside the trap getter therefore leaves that operation's captured pair intact. Callable and constructible identities are determined when the proxy is created.

Hidden intrinsic entries let the interpreter request operations without resolving guest bindings for Reflect or Proxy. Each callback resumes in the original register instruction or library continuation. Trap lookup, forwarding, argument lists and descriptor reads can all execute guest code. A missing trap delegates to the target with the original receiver or construction target where required.

| Operation | Observable behavior in the tested subset |
|---|---|
| get, set, has, deleteProperty | Preserve the receiver, check protected properties and propagate rejected strict operations |
| getOwnPropertyDescriptor, defineProperty | Read descriptors in order and validate changes against the target |
| ownKeys | Check key types, duplicates, non-configurable properties and the exact key set of a non-extensible target |
| getPrototypeOf, setPrototypeOf | Validate prototype identities for non-extensible targets |
| isExtensible, preventExtensions | Recheck the target after the trap |
| apply, construct | Supply fresh argument lists and require an object construction result |

## Consumers and limits

Enumeration keeps a stable key list and checks current descriptors when visiting keys. Object spread, rest exclusions, integrity checks and class field definitions use separate continuations. Object.defineProperties collects descriptors before the first definition and preserves the order of a proxy's key list.

Array operations distinguish a direct read from a presence check followed by a read. For example, map skips holes while find visits them. A proxy can observe each index, so ordinary sparse-range shortcuts cannot skip its traps. Species creation can return a proxy with observable element definitions and length assignments.

## Nested targets

When the target is itself a proxy, the outer trap result may require further calls to the inner proxy. For example, a successful setPrototypeOf first queries extensibility and only reads the current prototype on a non-extensible target. A rejected setPrototypeOf skips both queries. The getOwnPropertyDescriptor operation saves the prior descriptor before looking up extensibility and reading the outer result's fields.

For ownKeys, duplicate keys fail before target inspection. An outer trap that omits a required key still visits later target descriptors before the final membership check. This preserves any abrupt completion from those later calls. Property descriptors supplied as proxies also receive a presence check before each attribute read. See [JSON serialization](json.md) for an additional consumer of proxied arrays and objects.

Support is incomplete. Host globals, cross-realm constructors and interactions with other exotic objects remain open. Very large key lists can exhaust work or storage limits. A successful ordinary property test does not establish support for all library consumers.
