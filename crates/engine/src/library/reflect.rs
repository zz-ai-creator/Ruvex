//! Ordinary reflection observes own descriptors, without invoking accessors.
use super::*;
mod operations;
use alloc::vec::Vec;
pub(super) use operations::operation;
use ruvex_heap::{Attributes, Data, Handle, LENGTH, Member, PayloadKey};

fn checked(c: &Invocation<'_>, target: Slot) -> Result<(), Failure> {
    match target {
        Value::Undefined | Value::Null => Err(TYPE),
        Value::Object(h) if c.protected_global(h) => Err(UNKNOWN),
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
    {
        return Ok(Some(Value::Boolean(c.global_own(name)?.is_some_and(|d| {
            method == Method::HasOwnProperty || d.attributes.enumerable
        }))));
    }
    checked(c, c.receiver)?;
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
        Member::Accessor { get, set } => {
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

pub(super) fn reflect(c: &mut Invocation<'_>, mut d: Data<Member>) -> Result<Slot, Failure> {
    if d.value == Member::Restricted {
        let method = Some(c.heap.realm().ok_or(UNKNOWN)?.thrower);
        d.value = Member::Accessor {
            get: method,
            set: method,
        };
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
        if c.protected_global(h) {
            let PropertyKey::Text(name) = &key else {
                return Err(UNKNOWN);
            };
            c.global_own(name)?.map(|d| Data {
                value: Member::Value(d.value),
                attributes: d.attributes,
            })
        } else {
            c.heap.observed_key(h, &key)?
        }
    } else if let PropertyKey::Text(name) = key {
        text_field(c, target, &name)?
    } else {
        None
    };
    Ok(Some(match field {
        None => Value::Undefined,
        Some(d) => reflect(c, d)?,
    }))
}

pub(super) fn all(c: &mut Invocation<'_>, target: Slot) -> Step {
    checked(c, target)?;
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
    let value = reflect(c, d)?;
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
            checked(c, target)?;
            Ok(Some(match target {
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
                _ => return Err(UNKNOWN),
            }))
        }
        Method::SetParent | Method::SetPrototypeOf => {
            let legacy = method == Method::SetParent;
            let (target, proto) = if legacy {
                (c.receiver, first)
            } else {
                (first, c.argument(1)?)
            };
            checked(c, target)?;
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
            checked(c, c.receiver)?;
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
                Namespace::Math => "[object Math]",
                Namespace::Reflect => "[object Reflect]",
                Namespace::Json => "[object JSON]",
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
    if !matches!(c.receiver, Value::Null | Value::Undefined)
        && let Some(key) = observable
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
