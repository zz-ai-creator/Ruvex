//! Ordinary reflection observes own descriptors, without invoking accessors.
use super::*;
mod operations;
use alloc::vec::Vec;
pub(super) use operations::operation;
use ruvex_heap::{Attributes, Data, Handle, LENGTH, Member, PayloadKey};

// Collect one key per step. The ordinary snapshot supplies index ordering
// and deduplication without invoking getters or exposing lexical bindings.
pub(super) fn global_keys(c: &mut Invocation<'_>, global: Handle, hidden: bool) -> Step {
    let Some(snapshot) = c.prototype else {
        let h = c.heap.object()?;
        c.heap.set_prototype(h, ruvex_heap::Prototype::Null)?;
        c.prototype = Some(h);
        return Ok(None);
    };
    let Some(out) = c.output else {
        if !snapshot_global_key(c, global, snapshot, hidden, false)? {
            c.output = Some(c.heap.array()?);
            c.cursor = 0;
        }
        return Ok(None);
    };
    if !standard::copy_key(c.heap, Value::Object(snapshot), None, c.cursor, out, true)? {
        return Ok(Some(Value::Object(out)));
    }
    c.cursor += 1;
    Ok(None)
}

// Query only visibility during copying and for-in. Hidden lazy globals must
// shadow inherited names without allocating constructors or calling getters.
pub(super) fn global_visibility(
    c: &Invocation<'_>,
    global: Handle,
    name: &[u16],
) -> Result<Option<bool>, Failure> {
    if let Some(d) = c.heap.member(global, name)? {
        return Ok(Some(d.attributes.enumerable));
    }
    if c.script_property(global, name)?.is_some() {
        return Ok(Some(true));
    }
    if ruvex_compiler::REALM_NAMES
        .iter()
        .any(|s| s.len() == name.len() && s.encode_utf16().eq(name.iter().copied()))
        && !c.realm_name_deleted(global, name)?
    {
        return Ok(Some(false));
    }
    Ok(None)
}

pub(super) fn snapshot_global_key(
    c: &mut Invocation<'_>,
    global: Handle,
    snapshot: Handle,
    hidden: bool,
    symbols: bool,
) -> Result<bool, Failure> {
    let key = match c.length {
        0 if c.cursor < ruvex_compiler::REALM_NAMES.len() => {
            let intrinsic = ruvex_compiler::REALM_NAMES[c.cursor];
            // A reconfigured intrinsic retains its original position until
            // deletion. Inspect its attributes without invoking a getter.
            const MAX_NAME: usize = {
                let names = ruvex_compiler::REALM_NAMES;
                let (mut i, mut max) = (0, 0);
                while i < names.len() {
                    assert!(names[i].is_ascii());
                    if names[i].len() > max {
                        max = names[i].len();
                    }
                    i += 1;
                }
                max
            };
            let mut units = [0u16; MAX_NAME];
            let name = units.get_mut(..intrinsic.len()).ok_or(StorageError::Kind)?;
            for (unit, byte) in name.iter_mut().zip(intrinsic.bytes()) {
                *unit = byte.into();
            }
            if (hidden
                || c.heap
                    .member(global, name)?
                    .is_some_and(|d| d.attributes.enumerable))
                && !c.realm_name_deleted(global, name)?
            {
                let mut key = Vec::new();
                key.try_reserve_exact(name.len())
                    .map_err(|_| StorageError::Allocation)?;
                key.extend_from_slice(name);
                Some(PropertyKey::Text(key))
            } else {
                None
            }
        }
        0 => {
            c.length = 1;
            c.cursor = 0;
            return Ok(true);
        }
        1 => {
            if c.copy_script_key(global, snapshot, c.cursor)? {
                c.cursor += 1;
            } else {
                c.length = 2;
                c.cursor = 0;
            }
            return Ok(true);
        }
        _ => {
            let Some((key, data)) = c.heap.own_key_at(global, c.cursor)? else {
                return Ok(false);
            };
            ((hidden || data.attributes.enumerable)
                && (symbols || matches!(key, PropertyKey::Text(_))))
            .then_some(key)
        }
    };
    if let Some(key) = key {
        c.heap
            .define_key(snapshot, key, Data::ordinary(Value::Undefined), false)?;
    }
    c.cursor += 1;
    Ok(true)
}

fn checked(target: Slot) -> Result<(), Failure> {
    match target {
        Value::Undefined | Value::Null => Err(TYPE),
        _ => Ok(()),
    }
}

pub(super) fn test(c: &mut Invocation<'_>, key: Slot, method: Method) -> Step {
    // These two prototype methods convert the key before checking this.
    let Some(key) = c.name_step(key)? else {
        return Ok(None);
    };
    if let (Value::Object(h), PropertyKey::Text(name)) = (c.receiver, &key)
        && c.protected_global(h)
        && c.heap.member(h, name)?.is_none()
    {
        return Ok(Some(Value::Boolean(c.global_own(h, name)?.is_some_and(
            |d| method == Method::HasOwnProperty || d.attributes.enumerable,
        ))));
    }
    if matches!(c.receiver, Value::Undefined | Value::Null) {
        return Err(TYPE);
    }
    let yes = match (c.receiver, key) {
        (Value::Object(h), PropertyKey::Symbol(id)) => c
            .heap
            .symbol_member(h, id)?
            .is_some_and(|d| method == Method::HasOwnProperty || d.attributes.enumerable),
        (Value::Object(h), PropertyKey::Text(name)) => c
            .heap
            .member(h, &name)?
            .is_some_and(|d| method == Method::HasOwnProperty || d.attributes.enumerable),
        (_, PropertyKey::Text(name)) => {
            standard::has_own(c.heap, c.receiver, c.string_length(c.receiver), &name)?
                && (name != LENGTH || method == Method::HasOwnProperty)
        }
        _ => false,
    };
    Ok(Some(Value::Boolean(yes)))
}

fn text_field(
    c: &mut Invocation<'_>,
    target: Slot,
    key: &[u16],
) -> Result<Option<Data<Member>>, Failure> {
    let Some(s) = c.string_units(target) else {
        return Ok(None);
    };
    let (value, enumerable) = if key == LENGTH {
        (Value::Number(s.len() as f64), false)
    } else if let Some(i) = standard::string_index(key, s.len()) {
        let unit = s[i];
        let mut units = c.heap.buffer(1)?;
        units.push(unit);
        (
            Value::String(PayloadKey::Dynamic(c.heap.insert(units)?)),
            true,
        )
    } else {
        return Ok(None);
    };
    Ok(Some(Data {
        value: Member::Value(value),
        attributes: Attributes {
            writable: false,
            enumerable,
            configurable: false,
        },
    }))
}

fn put(c: &mut Invocation<'_>, out: Handle, key: Vec<u16>, val: Slot) -> Result<(), Failure> {
    if !c.heap.define(out, key, Data::ordinary(val), |_, _| false)? {
        return Err(StorageError::Kind.into());
    }
    Ok(())
}

fn record(c: &mut Invocation<'_>, d: Data<Member>) -> Result<Slot, Failure> {
    let out = c.heap.object()?;
    let mut add = |name: &str, v: Slot| {
        let mut key = c.heap.buffer(name.len())?;
        key.extend(name.encode_utf16());
        put(c, out, key, v)
    };
    let attr = d.attributes;
    match d.value {
        Member::Value(value) => {
            add("value", value)?;
            add("writable", Value::Boolean(attr.writable))?;
        }
        Member::Accessor(pair) => {
            let (get, set) = pair.methods();
            add("get", get.map_or(Value::Undefined, Value::Object))?;
            add("set", set.map_or(Value::Undefined, Value::Object))?;
        }
        Member::Deferred { .. } | Member::Restricted | Member::Mapped { .. } => {
            return Err(StorageError::Kind.into());
        }
    }
    add("enumerable", Value::Boolean(attr.enumerable))?;
    add("configurable", Value::Boolean(attr.configurable))?;
    Ok(Value::Object(out))
}

pub(super) fn reflect(
    c: &mut Invocation<'_>,
    target: Slot,
    mut d: Data<Member>,
) -> Result<Slot, Failure> {
    if d.value == Member::Restricted {
        let realm = match target {
            Value::Object(h) => c.heap.realm_of(h)?,
            _ => c.heap.realm(),
        };
        let method = Some(realm.ok_or(UNKNOWN)?.thrower);
        d.value = Member::accessor(method, method)?;
    }
    record(c, d)
}

pub(super) fn one(c: &mut Invocation<'_>, target: Slot) -> Step {
    if matches!(target, Value::Null | Value::Undefined) {
        return Err(TYPE);
    }
    let Some(key) = c.name_step(c.argument(1)?)? else {
        return Ok(None);
    };
    let field = if let Value::Object(h) = target {
        observed(c, h, &key)?
    } else if let PropertyKey::Text(name) = key {
        text_field(c, target, &name)?
    } else {
        None
    };
    Ok(Some(match field {
        None => Value::Undefined,
        Some(d) => reflect(c, target, d)?,
    }))
}

/// Observe virtual and physical own descriptors after any guest side effects.
pub(super) fn observed(
    c: &mut Invocation<'_>,
    h: Handle,
    key: &PropertyKey,
) -> Result<Option<Data<Member>>, Failure> {
    if c.protected_global(h)
        && let PropertyKey::Text(name) = key
        && c.heap.member(h, name)?.is_none()
    {
        return Ok(c.global_own(h, name)?.map(|d| Data {
            value: Member::Value(d.value),
            attributes: d.attributes,
        }));
    }
    Ok(c.heap.observed_key(h, key)?)
}

pub(super) fn all(c: &mut Invocation<'_>, target: Slot) -> Step {
    checked(target)?;
    if matches!(target,Value::Object(h) if c.protected_global(h)) {
        return super::proxy::collection(c, Method::Descriptors, target);
    }
    let Some(out) = c.output else {
        if let Value::Object(h) = target {
            standard::expose_symbols(c.heap, h)?;
        }
        c.output = Some(c.heap.object()?);
        return Ok(None);
    };
    let (key, d) = if let Value::Object(h) = target {
        let Some((key, d)) = c.heap.own_key_at(h, c.cursor)? else {
            return Ok(Some(Value::Object(out)));
        };
        let d = if matches!(d.value, Member::Deferred { .. }) {
            c.heap.observed_key(h, &key)?.ok_or(StorageError::Kind)?
        } else {
            d
        };
        (key, d)
    } else {
        let Some(n) = c.string_length(target) else {
            return Ok(Some(Value::Object(out)));
        };
        let key = if c.cursor < n {
            standard::decimal(c.cursor)?
        } else if c.cursor == n {
            let mut v = c.heap.buffer(LENGTH.len())?;
            v.extend_from_slice(LENGTH);
            v
        } else {
            return Ok(Some(Value::Object(out)));
        };
        let d = text_field(c, target, &key)?.ok_or(StorageError::Kind)?;
        (PropertyKey::Text(key), d)
    };
    let value = reflect(c, target, d)?;
    if !c.heap.define_key(out, key, Data::ordinary(value), false)? {
        return Err(StorageError::Kind.into());
    }
    c.cursor += 1;
    Ok(None)
}

fn parent(v: Slot) -> Result<ruvex_heap::Prototype, Failure> {
    match v {
        Value::Null => Ok(ruvex_heap::Prototype::Null),
        Value::Object(h) => Ok(ruvex_heap::Prototype::Link(h)),
        _ => Err(TYPE),
    }
}

pub(super) fn prototype(c: &mut Invocation<'_>, first: Slot, method: Method) -> Step {
    use ruvex_heap::Prototype;
    match method {
        Method::Create => {
            let proto = parent(first)?;
            let target = if let Some(target) = c.saved {
                target
            } else {
                let h = c.heap.object()?;
                if !c.heap.set_prototype(h, proto)? {
                    return Err(TYPE);
                }
                Value::Object(h)
            };
            if matches!(c.argument(1)?, Value::Undefined) {
                Ok(Some(target))
            } else {
                super::descriptor::many(c, target)
            }
        }
        Method::GetParent | Method::GetPrototypeOf => {
            let target = if method == Method::GetParent {
                c.receiver
            } else {
                first
            };
            // Prototype reads do not enumerate or mutate virtual global bindings.
            Ok(Some(match target {
                Value::Null | Value::Undefined => return Err(TYPE),
                Value::Object(h) => match c.heap.prototype(h)? {
                    Prototype::Null => Value::Null,
                    Prototype::Link(parent) => Value::Object(parent),
                    Prototype::Intrinsic => return Err(UNKNOWN),
                },
                Value::String(_) => Value::Object(c.heap.realm().ok_or(StorageError::Kind)?.string),
                Value::Number(_) | Value::Boolean(_) | Value::BigInt { .. } | Value::Symbol(_) => {
                    Value::Object(standard::scalar_prototype(
                        c.heap,
                        ruvex_heap::Scalar::from_value(target).ok_or(StorageError::Kind)?,
                    )?)
                }
            }))
        }
        Method::SetParent | Method::SetPrototypeOf => {
            let legacy = method == Method::SetParent;
            let (target, proto) = if legacy {
                (c.receiver, first)
            } else {
                (first, c.argument(1)?)
            };
            checked(target)?;
            if legacy && !matches!(proto, Value::Null | Value::Object(_)) {
                return Ok(Some(Value::Undefined));
            }
            let next = parent(proto)?;
            if let Value::Object(h) = target {
                if !c.heap.set_prototype(h, next)? {
                    return Err(TYPE);
                }
            }
            Ok(Some(if legacy { Value::Undefined } else { target }))
        }
        Method::IsPrototypeOf => {
            let Value::Object(mut h) = first else {
                return Ok(Some(Value::Boolean(false)));
            };
            if matches!(c.receiver, Value::Null | Value::Undefined) {
                return Err(TYPE);
            }
            while let Prototype::Link(next) = c.heap.prototype(h)? {
                if c.receiver == Value::Object(next) {
                    return Ok(Some(Value::Boolean(true)));
                }
                h = next;
            }
            Ok(Some(Value::Boolean(false)))
        }
        _ => Err(UNKNOWN),
    }
}

// Before any observable symbol operation the pristine tags follow the
// intrinsic prototypes, independently of global rebinding.
fn inherited_tag(c: &Invocation<'_>, mut h: Handle) -> Result<Option<&'static str>, Failure> {
    use ruvex_heap::Namespace;
    let receiver = h;
    let bigint = c.heap.scalar_prototype(ruvex_heap::Scalar::BIGINT_ZERO);
    loop {
        if Some(h) == bigint {
            return Ok(Some("[object BigInt]"));
        }
        if let Some(kind) = c.heap.namespace_kind(h)? {
            return Ok(Some(match kind {
                Namespace::Atomics => "[object Atomics]",
                Namespace::Math => "[object Math]",
                Namespace::Reflect => "[object Reflect]",
                Namespace::Json => "[object JSON]",
                Namespace::SharedArrayBuffer => "[object SharedArrayBuffer]",
                Namespace::ArrayBuffer => "[object ArrayBuffer]",
                Namespace::DataView => "[object DataView]",
                Namespace::TypedArray if c.heap.is_indexed(receiver)? => {
                    c.heap.element(receiver)?.ok_or(TYPE)?.tag()
                }
                Namespace::TypedArray => return Ok(None),
            }));
        }
        let ruvex_heap::Prototype::Link(parent) = c.heap.prototype(h)? else {
            return Ok(None);
        };
        h = parent;
    }
}

pub(super) fn tag(c: &mut Invocation<'_>) -> Step {
    if c.phase == 0
        && let Value::Object(h) = c.receiver
        && c.heap.is_proxy(h)?
    {
        let Some(Value::Boolean(array)) = proxy::is_array(c, c.receiver)? else {
            return Ok(None);
        };
        c.saved = Some(Value::Boolean(array));
        c.phase = 1;
    }
    let observable = c.heap.well_known(&b"toStringTag".map(u16::from))?;
    // Some intrinsic prototypes acquire their tag before the global
    // Symbol constructor is materialized. Reuse the realm's private key.
    let tag_key = if observable.is_none()
        && let Some(realm) = c.heap.realm()
        && let Some(Data {
            value: Value::Symbol(key),
            ..
        }) = c
            .heap
            .own(realm.registry, &b"Symbol.toStringTag".map(u16::from))?
    {
        Some(key)
    } else {
        observable
    };
    if !matches!(c.receiver, Value::Null | Value::Undefined)
        && let Some(key) = tag_key
    {
        let base = array_text::receiver(c)?;
        let Some(tag) = c.symbol_field(base, Value::Object(base), key)? else {
            return Ok(None);
        };
        if let Some(units) = tag.and_then(|v| c.string_units(v)) {
            let mut out = c
                .heap
                .buffer(units.len().checked_add(9).ok_or(StorageError::Limit)?)?;
            out.extend("[object ".encode_utf16());
            out.extend_from_slice(units);
            out.push(93);
            return Ok(Some(Value::String(PayloadKey::Dynamic(
                c.heap.insert(out)?,
            ))));
        }
    }
    let label = if observable.is_none()
        && let Value::Object(h) = c.receiver
    {
        inherited_tag(c, h)?
    } else {
        None
    };
    let label = if let Some(label) = label {
        label
    } else {
        match c.receiver {
            Value::Undefined => "[object Undefined]",
            Value::Null => "[object Null]",
            Value::String(_) => "[object String]",
            Value::Boolean(_) => "[object Boolean]",
            Value::Number(_) => "[object Number]",
            Value::BigInt { .. } if observable.is_none() => "[object BigInt]",
            Value::BigInt { .. } => "[object Object]",
            Value::Symbol(_) => "[object Object]",
            Value::Object(h) if c.heap.date_value(h)?.is_some() => "[object Date]",
            Value::Object(h) if c.heap.regexp_source(h)?.is_some() => "[object RegExp]",
            Value::Object(h) if c.heap.is_arguments(h)? => "[object Arguments]",
            Value::Object(h) if c.heap.is_callable(h)? => "[object Function]",
            Value::Object(_) if c.saved == Some(Value::Boolean(true)) => "[object Array]",
            Value::Object(h) if c.heap.length(h)?.is_some() => "[object Array]",
            Value::Object(h) if c.heap.error_code(h)?.is_some() => "[object Error]",
            Value::Object(h) if c.heap.string_data(h)?.is_some() => "[object String]",
            Value::Object(h) => match c.heap.scalar_data(h)? {
                Some(ruvex_heap::Scalar::Number(_)) => "[object Number]",
                Some(ruvex_heap::Scalar::Boolean(_)) => "[object Boolean]",
                Some(ruvex_heap::Scalar::BigInt { .. } | ruvex_heap::Scalar::Symbol(_)) | None => {
                    "[object Object]"
                }
            },
        }
    };
    let mut key = c.heap.buffer(label.len())?;
    key.extend(label.encode_utf16());
    Ok(Some(Value::String(PayloadKey::Dynamic(
        c.heap.insert(key)?,
    ))))
}
