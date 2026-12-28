//! Proxy operations are paid continuations. Capturing both slots before
//! GetMethod keeps a revocation during trap lookup from changing the call.
use super::*;
use Method::*;
use core::num::NonZeroU16;
use ruvex_heap::{Data, Handle, PayloadKey};

fn object(value: Slot) -> Result<Handle, Failure> {
    match value {
        Value::Object(h) => Ok(h),
        _ => Err(TYPE),
    }
}
pub(super) fn put(c: &mut Invocation<'_>, h: Handle, k: &str, v: Slot) -> Result<(), Failure> {
    let mut name = c.heap.buffer(k.len())?;
    name.extend(k.encode_utf16());
    c.heap.define_initial(h, name, Data::ordinary(v))?;
    Ok(())
}

pub(super) fn create(c: &mut Invocation<'_>, method: Method, first: Slot) -> Step {
    if method == Revoke {
        c.heap.revoke(c.callee)?;
        return Ok(Some(Value::Undefined));
    }
    if method == Proxy && !c.construct {
        return Err(TYPE);
    }
    let target = object(first)?;
    let handler = object(c.argument(1)?)?;
    let code = if c.heap.is_callable(target)? {
        NonZeroU16::new(if c.is_constructor(target)? {
            ProxyConstructor
        } else {
            ProxyCallable
        } as u16)
    } else {
        None
    };
    // A proxy can observe implicit @@hasInstance, @@iterator and
    // @@toStringTag lookups without spelling Symbol in the script.
    let function = c.heap.realm().ok_or(StorageError::Kind)?.function;
    standard::expose_symbols(c.heap, function)?;
    let p = c.heap.proxy(target, handler, code)?;
    if method == Proxy {
        return Ok(Some(Value::Object(p)));
    }
    let revoker = standard::proxy_revoker(c.heap, p)?;
    let pair = c.heap.object()?;
    put(c, pair, "proxy", Value::Object(p))?;
    put(c, pair, "revoke", Value::Object(revoker))?;
    Ok(Some(Value::Object(pair)))
}

pub(super) fn is_array(c: &mut Invocation<'_>, value: Slot) -> Step {
    let v = c.saved.unwrap_or(value);
    if let Value::Object(h) = v
        && c.heap.is_proxy(h)?
    {
        let record = c.heap.proxy_record(h)?.ok_or(TYPE)?;
        c.saved = Some(Value::Object(c.heap.proxy_parts(record)?.0));
        return Ok(None);
    }
    Ok(Some(Value::Boolean(standard::is_array(c.heap, v)?)))
}

fn parts(c: &mut Invocation<'_>, proxy: Handle) -> Result<(Handle, Handle), Failure> {
    let record = match c.prototype {
        Some(r) => r,
        None => {
            let r = c.heap.proxy_record(proxy)?.ok_or(TYPE)?;
            c.prototype = Some(r);
            r
        }
    };
    Ok(c.heap.proxy_parts(record)?)
}

fn trap(
    c: &mut Invocation<'_>,
    handler: Handle,
    name: &str,
) -> Result<Option<Option<Handle>>, Failure> {
    let Some(v) = c.descriptor_field(handler, name)? else {
        return Ok(None);
    };
    match v {
        None | Some(Value::Undefined | Value::Null) => Ok(Some(None)),
        Some(Value::Object(h)) if c.heap.is_callable(h)? => Ok(Some(Some(h))),
        _ => Err(TYPE),
    }
}

pub(super) fn invoke_proxy(c: &mut Invocation<'_>) -> Step {
    let (target, handler) = parts(c, c.callee)?;
    let new_target = c
        .construct
        .then_some(c.alternate_target.unwrap_or(c.callee));
    if c.phase == 0 {
        let name = if c.construct { "construct" } else { "apply" };
        let Some(method) = trap(c, handler, name)? else {
            return Ok(None);
        };
        let Some(method) = method else {
            c.forward_input(target, new_target);
            return Ok(None);
        };
        c.saved = Some(Value::Object(method));
        c.output = Some(c.heap.array()?);
        c.phase = 1;
    }
    if c.phase == 1 {
        let list = c.output.ok_or(StorageError::Kind)?;
        if c.cursor < c.count as usize {
            let v = c.argument(c.cursor as u32)?;
            standard::append(c.heap, list, v)?;
            c.cursor += 1;
            return Ok(None);
        }
        let args = match new_target {
            Some(n) => [Value::Object(target), Value::Object(list), Value::Object(n)],
            None => [Value::Object(target), c.receiver, Value::Object(list)],
        };
        c.call_three(
            object(c.saved.ok_or(StorageError::Kind)?)?,
            Value::Object(handler),
            args,
        );
        c.phase = 2;
        return Ok(None);
    }
    let result = c.callback_result()?;
    if c.construct {
        object(result)?;
    }
    Ok(Some(result))
}
mod collection;
pub(super) use collection::collection;
mod descriptors;
mod keys;
mod nested;
pub(super) use keys::next_key;

// A direct Object operation has the same underlying internal method as its
// Reflect counterpart, but may throw rather than return a false completion.
pub(super) fn operation(op: Method) -> Option<Method> {
    Some(match op {
        ReflectGet
        | ReflectSet
        | ReflectHas
        | ReflectDeleteProperty
        | ReflectGetOwnPropertyDescriptor
        | ReflectDefineProperty
        | ReflectOwnKeys
        | ReflectGetPrototypeOf
        | ReflectSetPrototypeOf
        | ReflectIsExtensible
        | ReflectPreventExtensions => op,
        GetPrototypeOf => ReflectGetPrototypeOf,
        SetPrototypeOf => ReflectSetPrototypeOf,
        PreventExtensions => ReflectPreventExtensions,
        IsExtensible => ReflectIsExtensible,
        DefineProperty => ReflectDefineProperty,
        Descriptor | HasOwn => ReflectGetOwnPropertyDescriptor,
        OwnNames | OwnSymbols | Keys => ReflectOwnKeys,
        _ => return None,
    })
}

pub(super) fn receiver(c: &mut Invocation<'_>, op: Method, key: Slot) -> Step {
    if c.phase == 0 {
        let method = match op {
            GetParent => ReflectGetPrototypeOf,
            SetParent if matches!(key, Value::Object(_) | Value::Null) => ReflectSetPrototypeOf,
            SetParent => return Ok(Some(Value::Undefined)),
            _ => ReflectGetOwnPropertyDescriptor,
        };
        let f = standard::internal_method(c.heap, method)?;
        c.call_two(f, Value::Undefined, [c.receiver, key]);
        c.phase = 1;
        return Ok(None);
    }
    let v = c.callback_result()?;
    Ok(Some(match op {
        GetParent => v,
        SetParent if v == Value::Boolean(true) => Value::Undefined,
        SetParent => return Err(TYPE),
        HasOwnProperty => Value::Boolean(!matches!(v, Value::Undefined)),
        _ => Value::Boolean(match v {
            Value::Object(d) => {
                descriptor::field(c, d, "enumerable")? == Some(Value::Boolean(true))
            }
            _ => false,
        }),
    }))
}

fn name(op: Method) -> &'static str {
    match op {
        ReflectGet => "get",
        ReflectSet => "set",
        ReflectHas => "has",
        ReflectDeleteProperty => "deleteProperty",
        ReflectGetOwnPropertyDescriptor => "getOwnPropertyDescriptor",
        ReflectDefineProperty => "defineProperty",
        ReflectOwnKeys => "ownKeys",
        ReflectGetPrototypeOf => "getPrototypeOf",
        ReflectSetPrototypeOf => "setPrototypeOf",
        ReflectIsExtensible => "isExtensible",
        ReflectPreventExtensions => "preventExtensions",
        _ => unreachable!(),
    }
}

pub(super) fn key_value(c: &mut Invocation<'_>, key: PropertyKey) -> Result<Slot, Failure> {
    Ok(match key {
        PropertyKey::Text(k) => Value::String(PayloadKey::Dynamic(c.heap.insert(k)?)),
        PropertyKey::Symbol(id) => Value::Symbol(id),
    })
}
pub(super) fn key(c: &mut Invocation<'_>, v: Slot) -> Result<PropertyKey, Failure> {
    Ok(match v {
        Value::Symbol(id) => PropertyKey::Symbol(id),
        _ => PropertyKey::Text(c.property_key(v)?),
    })
}
fn own(
    c: &mut Invocation<'_>,
    target: Handle,
) -> Result<Option<Data<ruvex_heap::Member>>, Failure> {
    if c.heap.is_proxy(target)? {
        return Err(UNKNOWN);
    }
    let input = c.saved.ok_or(StorageError::Kind)?;
    if let Value::String(ruvex_heap::PayloadKind::Literal(id)) = ruvex_heap::payloads(input)
        && !c.protected_global(target)
    {
        return c.observed_literal(target, id);
    }
    let name = key(c, input)?;
    super::reflect::observed(c, target, &name)
}

const LOOKUP: u8 = 1;
const TRAPPED: u8 = 2;
const DELEGATED: u8 = 3;
const DESCRIPTOR: u8 = 4;
const LIST: u8 = 5;
const FILTER: u8 = 6;
const READ: u8 = 7;
const CHECK: u8 = 8;
const AUDIT: u8 = 9;
const TARGET_DESC: u8 = 10;
const TARGET_EXTENSIBLE: u8 = 11;
const TARGET_PARENT: u8 = 12;
const KEYS_EXTENSIBLE: u8 = 13;
const TARGET_KEYS: u8 = 14;
const KEY_DESCRIPTOR: u8 = 15;

pub(super) fn intercept(
    c: &mut Invocation<'_>,
    proxy: Handle,
    op: Method,
    original: Method,
) -> Step {
    if c.phase == 0 {
        match op {
            ReflectSetPrototypeOf if !matches!(c.argument(1)?, Value::Null | Value::Object(_)) => {
                return Err(TYPE);
            }
            ReflectGet
            | ReflectSet
            | ReflectHas
            | ReflectDeleteProperty
            | ReflectGetOwnPropertyDescriptor
            | ReflectDefineProperty => {
                if c.saved.is_none() {
                    // A property key already in the argument window can stay
                    // rooted in the continuation without another heap string.
                    let input = c.argument(1)?;
                    c.saved = Some(match input {
                        Value::String(_) | Value::Symbol(_) => input,
                        _ => {
                            let Some(k) = c.name_step(input)? else {
                                return Ok(None);
                            };
                            key_value(c, k)?
                        }
                    });
                }
                if op == ReflectDefineProperty {
                    let desc = object(c.argument(2)?)?;
                    if !descriptors::capture(c, desc)? {
                        return Ok(None);
                    }
                }
            }
            _ => (),
        }
        c.phase = LOOKUP;
    }
    let (target, handler) = parts(c, proxy)?;
    let result = match c.phase {
        LOOKUP => {
            let Some(trap) = trap(c, handler, name(op))? else {
                return Ok(None);
            };
            let (method, this) = match trap {
                Some(f) => (f, Value::Object(handler)),
                None => (standard::internal_method(c.heap, op)?, Value::Undefined),
            };
            let t = Value::Object(target);
            let k = c.saved.unwrap_or(Value::Undefined);
            match op {
                ReflectGet => {
                    let receiver = if c.count > 2 {
                        c.argument(2)?
                    } else {
                        Value::Object(proxy)
                    };
                    c.call_three(method, this, [t, k, receiver])
                }
                ReflectSet => {
                    let receiver = if c.count > 3 {
                        c.argument(3)?
                    } else {
                        Value::Object(proxy)
                    };
                    c.call_four(method, this, [t, k, c.argument(2)?, receiver])
                }
                ReflectDefineProperty => {
                    let snapshot = c.output.ok_or(StorageError::Kind)?;
                    let d = if trap.is_some() {
                        descriptors::public(c, snapshot, false)?
                    } else {
                        snapshot
                    };
                    c.call_three(method, this, [t, k, Value::Object(d)])
                }
                ReflectHas | ReflectDeleteProperty | ReflectGetOwnPropertyDescriptor => {
                    c.call_two(method, this, [t, k])
                }
                ReflectSetPrototypeOf => c.call_two(method, this, [t, c.argument(1)?]),
                _ => c.call_one(method, this, t),
            }
            c.phase = if trap.is_some() { TRAPPED } else { DELEGATED };
            return Ok(None);
        }
        DELEGATED => c.callback_result()?,
        TRAPPED => {
            let v = c.callback_result()?;
            if let Some(value) = short_circuit(c, op, v) {
                return finish(proxy, original, value);
            }
            if op != ReflectOwnKeys && c.heap.is_proxy(target)? {
                return nested::start(c, target, op, v);
            }
            match op {
                ReflectGetOwnPropertyDescriptor => {
                    return descriptors::begin(c, target, v, original);
                }
                ReflectOwnKeys => return keys::begin(c, v),
                _ => validate(c, target, op, v)?,
            }
        }
        DESCRIPTOR => return descriptors::resume(c, original),
        TARGET_DESC | TARGET_EXTENSIBLE | TARGET_PARENT => {
            return nested::resume(c, target, proxy, op, original);
        }
        KEYS_EXTENSIBLE | TARGET_KEYS | KEY_DESCRIPTOR => {
            return keys::nested(c, target, proxy, original);
        }
        LIST | READ | CHECK | AUDIT => return keys::resume(c, target, proxy, original),
        FILTER => return keys::filter(c, proxy, original),
        _ => return Err(StorageError::Kind.into()),
    };
    if op == ReflectOwnKeys && original != op {
        return keys::select(c, proxy, result, original);
    }
    finish(proxy, original, result)
}

fn finish(proxy: Handle, original: Method, result: Slot) -> Step {
    match original {
        DefineProperty | SetPrototypeOf | PreventExtensions => {
            if result != Value::Boolean(true) {
                return Err(TYPE);
            }
            Ok(Some(Value::Object(proxy)))
        }
        HasOwn => Ok(Some(Value::Boolean(!matches!(result, Value::Undefined)))),
        _ => Ok(Some(result)),
    }
}

// These outcomes must not touch the target, even when it was revoked
// by the outer trap. A descriptor or prototype still needs a type check.
fn short_circuit(c: &Invocation<'_>, op: Method, result: Slot) -> Option<Slot> {
    match op {
        ReflectHas if c.truthy(result) => Some(Value::Boolean(true)),
        ReflectSet
        | ReflectSetPrototypeOf
        | ReflectDefineProperty
        | ReflectDeleteProperty
        | ReflectPreventExtensions
            if !c.truthy(result) =>
        {
            Some(Value::Boolean(false))
        }
        _ => None,
    }
}

fn validate(c: &mut Invocation<'_>, t: Handle, op: Method, result: Slot) -> Result<Slot, Failure> {
    use ruvex_heap::{Member, Prototype};
    let yes = c.truthy(result);
    let extensible = c.heap.extensible(t)?;
    match op {
        ReflectGet | ReflectSet => {
            if let Some(d) = own(c, t)?
                && !d.attributes.configurable
            {
                let input = if op == ReflectGet {
                    result
                } else {
                    c.argument(2)?
                };
                match d.value {
                    Member::Value(v) if !d.attributes.writable && !c.same(v, input) => {
                        return Err(TYPE);
                    }
                    Member::Accessor(pair)
                        if pair.get().is_none()
                            && op == ReflectGet
                            && !matches!(input, Value::Undefined) =>
                    {
                        return Err(TYPE);
                    }
                    Member::Accessor(pair) if pair.set().is_none() && op == ReflectSet => {
                        return Err(TYPE);
                    }
                    _ => (),
                }
            }
            if op == ReflectGet {
                return Ok(result);
            }
        }
        ReflectHas | ReflectDeleteProperty => {
            if let Some(d) = own(c, t)?
                && (!d.attributes.configurable || !extensible)
            {
                return Err(TYPE);
            }
        }
        ReflectIsExtensible if yes != extensible => return Err(TYPE),
        ReflectPreventExtensions if extensible => return Err(TYPE),
        ReflectGetPrototypeOf | ReflectSetPrototypeOf => {
            let value = if op == ReflectGetPrototypeOf {
                result
            } else {
                c.argument(1)?
            };
            let next = match value {
                Value::Object(h) => Prototype::Link(h),
                Value::Null => Prototype::Null,
                _ => return Err(TYPE),
            };
            if !extensible && c.heap.prototype(t)? != next {
                return Err(TYPE);
            }
            if op == ReflectGetPrototypeOf {
                return Ok(result);
            }
        }
        ReflectDefineProperty => {
            let current = own(c, t)?;
            let desc = c.output.ok_or(StorageError::Kind)?;
            descriptors::compatible(c, current, desc, extensible)?;
        }
        _ => (),
    }
    Ok(Value::Boolean(yes))
}

// Global environment resolution must observe HasProperty before reading a
// value. A trap may change the chain, so restart at the original global.
pub(super) fn global_reference(c: &mut Invocation<'_>, op: Method, global: Slot) -> Step {
    let name = c.argument(1)?;
    let write = matches!(op, GlobalWrite | GlobalStrictWrite);
    // An unresolvable non-strict reference sets the global directly.
    if c.phase == 0 && op == GlobalWrite && c.argument(3)? == Value::Boolean(true) {
        let f = standard::internal_method(c.heap, ReflectSet)?;
        c.call_three(f, Value::Undefined, [global, name, c.argument(2)?]);
        c.phase = 3;
        return Ok(None);
    }
    match c.phase {
        0 => {
            let f = standard::internal_method(c.heap, ReflectHas)?;
            c.call_two(f, Value::Undefined, [global, name]);
            c.phase = 1;
        }
        1 | 2 => {
            let found = c.callback_result()?;
            let present = c.truthy(found);
            if op == GlobalMissing {
                return Ok(Some(Value::Boolean(!present)));
            }
            if present && c.phase == 1 && !write {
                let f = standard::internal_method(c.heap, ReflectHas)?;
                c.call_two(f, Value::Undefined, [global, name]);
                c.phase = 2;
                return Ok(None);
            }
            if !present && c.phase == 2 && !write {
                if c.argument(2)? == Value::Boolean(true) {
                    return Err(Failure::Thrown(Exception::ReferenceError));
                }
                return Ok(Some(Value::Undefined));
            }
            if !present {
                match op {
                    GlobalProbe => return Ok(Some(Value::Undefined)),
                    GlobalWrite => {}
                    _ => return Err(Failure::Thrown(Exception::ReferenceError)),
                }
            }
            if write {
                let f = standard::internal_method(c.heap, ReflectSet)?;
                c.call_three(f, Value::Undefined, [global, name, c.argument(2)?]);
            } else {
                let f = standard::internal_method(c.heap, ReflectGet)?;
                c.call_two(f, Value::Undefined, [global, name]);
            }
            c.phase = 3;
        }
        _ => {
            let result = c.callback_result()?;
            if op == GlobalStrictWrite && !c.truthy(result) {
                return Err(TYPE);
            }
            return Ok(Some(if write { c.argument(2)? } else { result }));
        }
    }
    Ok(None)
}
