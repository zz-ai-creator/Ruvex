//! Observe descriptors in the required order. Snapshot each completed
//! read in a private null-prototype record before another callback can run.
use super::*;
pub(super) mod accessors;
mod map;
pub(super) use map::many;
use ruvex_heap::{Attributes, Data, Handle, LENGTH, Member, Prototype};

pub(super) fn field(
    c: &Invocation<'_>,
    mut h: Handle,
    name: &str,
) -> Result<Option<Slot>, Failure> {
    let mut units = [0u16; 12];
    for (unit, b) in units.iter_mut().zip(name.bytes()) {
        *unit = u16::from(b)
    }
    loop {
        if c.protected_global(h) {
            return Err(UNKNOWN);
        }
        if let Some(d) = c.heap.member(h, &units[..name.len()])? {
            return match d.value {
                Member::Value(v) => Ok(Some(v)),
                Member::Accessor(pair) if pair.get().is_none() => Ok(Some(Value::Undefined)),
                Member::Restricted => Err(TYPE),
                _ => Err(UNKNOWN),
            };
        }
        match c.heap.prototype(h)? {
            Prototype::Link(next) => h = next,
            _ => return Ok(None),
        }
    }
}

fn method(c: &Invocation<'_>, item: Option<Slot>) -> Result<Option<Option<Handle>>, Failure> {
    Ok(match item {
        None => None,
        Some(Value::Undefined) => Some(None),
        Some(Value::Object(h)) if c.heap.is_callable(h)? => Some(Some(h)),
        _ => return Err(TYPE),
    })
}

const READ: u8 = 8;
pub(super) const FIELDS: [&str; 6] = [
    "enumerable",
    "configurable",
    "value",
    "writable",
    "get",
    "set",
];
// Phases 0..6 are reserved by each independent primitive conversion.
const FIRST: u8 = 20;
const SECOND: u8 = 26;
const RESIZE: u8 = 32;
const RESIZE_WRITABLE: u8 = 33;

// Rejection by [[DefineOwnProperty]] is distinct from an abrupt
// completion during descriptor conversion or validation.
fn finish(c: &Invocation<'_>, h: Handle, accepted: bool) -> Step {
    if matches!(
        Method::resolve(c.code),
        Some(Method::ReflectDefineProperty | Method::ReflectSet)
    ) {
        Ok(Some(Value::Boolean(accepted)))
    } else if accepted {
        Ok(Some(Value::Object(h)))
    } else {
        Err(TYPE)
    }
}

pub(super) fn assign_length(c: &mut Invocation<'_>, h: Handle, v: Slot) -> Step {
    if c.phase < RESIZE {
        let Some(n) = size(c, v)? else {
            return Ok(None);
        };
        c.length = u64::from(n);
        c.phase = RESIZE_WRITABLE;
    }
    resize(c, h)
}

fn resize(c: &mut Invocation<'_>, h: Handle) -> Step {
    match c
        .heap
        .resize_step(h, c.length as u32, c.phase == RESIZE_WRITABLE)?
    {
        Resize::More => Ok(None),
        Resize::Complete(ok) => finish(c, h, ok),
    }
}

fn size(c: &mut Invocation<'_>, v: Slot) -> Result<Option<u32>, Failure> {
    if !matches!(v, Value::Object(_)) {
        let n = c.number(v)?;
        if n as u32 as f64 == n {
            return Ok(Some(n as u32));
        }
        return Err(Failure::Thrown(Exception::RangeError));
    }
    // ArraySetLength performs two observable conversions. A callback can
    // alter the target and its writability before we check the descriptor.
    if c.phase < SECOND {
        c.phase = c.phase.saturating_sub(FIRST);
        if let Some(n) = c.uint32_step(v)? {
            c.length = u64::from(n);
            c.phase = SECOND;
        } else {
            c.phase += FIRST;
        }
        return Ok(None);
    }
    c.phase -= SECOND;
    let Some(n) = c.number_step(v)? else {
        c.phase += SECOND;
        return Ok(None);
    };
    if n != c.length as f64 {
        return Err(Failure::Thrown(Exception::RangeError));
    }
    Ok(Some(c.length as u32))
}

pub(super) fn capture(
    c: &mut Invocation<'_>,
    source: Handle,
    desc: Handle,
    name: &str,
) -> Result<bool, Failure> {
    let Some(value) = c.attribute_field(source, name)? else {
        return Ok(false);
    };
    if let Some(v) = value {
        if matches!(name, "get" | "set") {
            method(c, Some(v))?;
        }
        let mut key = alloc::vec::Vec::new();
        key.try_reserve_exact(name.len())
            .map_err(|_| StorageError::Allocation)?;
        key.extend(name.encode_utf16());
        c.heap.define_initial(desc, key, Data::ordinary(v))?;
    }
    Ok(true)
}

pub(super) fn validate(c: &Invocation<'_>, desc: Handle) -> Result<(), Failure> {
    let has = |k| field(c, desc, k).map(|v| v.is_some());
    if (has("get")? || has("set")?) && (has("value")? || has("writable")?) {
        return Err(TYPE);
    }
    Ok(())
}

pub(super) fn define(c: &mut Invocation<'_>, target: Slot) -> Step {
    let Value::Object(h) = target else {
        return Err(TYPE);
    };
    if c.phase >= RESIZE {
        return resize(c, h);
    }
    if c.phase < READ {
        let Some(key) = c.name_step(c.argument(1)?)? else {
            return Ok(None);
        };
        if !matches!(c.argument(2)?, Value::Object(_)) {
            return Err(TYPE);
        }
        let snapshot = c.heap.object()?;
        c.heap.set_prototype(snapshot, Prototype::Null)?;
        c.saved = Some(match key {
            PropertyKey::Text(text) => {
                Value::String(ruvex_heap::PayloadKey::Dynamic(c.heap.insert(text)?))
            }
            PropertyKey::Symbol(id) => Value::Symbol(id),
        });
        c.output = Some(snapshot);
        c.phase = READ;
        return Ok(None);
    }
    let desc = c.output.ok_or(StorageError::Kind)?;
    if let Some(&name) = FIELDS.get(c.cursor) {
        let Value::Object(source) = c.argument(2)? else {
            return Err(TYPE);
        };
        if capture(c, source, desc, name)? {
            c.cursor += 1;
        }
        return Ok(None);
    }
    validate(c, desc)?;
    let key = match c.saved.map(ruvex_heap::payloads) {
        Some(Value::Symbol(id)) => PropertyKey::Symbol(id),
        Some(Value::String(ruvex_heap::PayloadKind::Dynamic(id))) => {
            let units = c.heap.get(id).ok_or(StorageError::InvalidHandle)?;
            let mut key = alloc::vec::Vec::new();
            key.try_reserve_exact(units.len())
                .map_err(|_| StorageError::Allocation)?;
            key.extend_from_slice(units);
            PropertyKey::Text(key)
        }
        _ => return Err(StorageError::Kind.into()),
    };
    apply(c, h, desc, key)
}

fn apply(c: &mut Invocation<'_>, h: Handle, desc: Handle, key: PropertyKey) -> Step {
    let enumerable = field(c, desc, "enumerable")?.map(|v| c.truthy(v));
    let configurable = field(c, desc, "configurable")?.map(|v| c.truthy(v));
    let value = field(c, desc, "value")?;
    let writable = field(c, desc, "writable")?.map(|v| c.truthy(v));
    let get = method(c, field(c, desc, "get")?)?;
    let set = method(c, field(c, desc, "set")?)?;
    let accessor = get.is_some() || set.is_some();
    let data = value.is_some() || writable.is_some();
    if c.protected_global(h)
        && let PropertyKey::Text(name) = &key
        && c.heap.member(h, name)?.is_none()
        && let Some(old) = c.global_own(h, name)?
    {
        if !old.attributes.configurable {
            if accessor
                || configurable == Some(true)
                || enumerable.is_some_and(|v| v != old.attributes.enumerable)
            {
                return finish(c, h, false);
            }
            if !old.attributes.writable {
                return finish(
                    c,
                    h,
                    writable != Some(true) && value.is_none_or(|v| c.same(v, old.value)),
                );
            }
            if writable == Some(false) {
                let ok = c.lock_global_data(h, name, value)?;
                return finish(c, h, ok);
            }
        }
        if !accessor
            && writable.is_none_or(|v| v == old.attributes.writable)
            && configurable.is_none_or(|v| v == old.attributes.configurable)
            && enumerable.is_none_or(|v| v == old.attributes.enumerable)
        {
            let ok = match value {
                Some(v) => c.update_global_data(h, name, Some(v))?.ok_or(UNKNOWN)?,
                None => true,
            };
            return finish(c, h, ok);
        }
        c.materialize_global(h, name)?;
    }
    let kind = match &key {
        PropertyKey::Text(name) => c.heap.numeric_key(h, name)?,
        _ => ruvex_heap::NumericKey::Ordinary,
    };
    match kind {
        ruvex_heap::NumericKey::Ordinary => {}
        ruvex_heap::NumericKey::Invalid => return finish(c, h, false),
        ruvex_heap::NumericKey::Element(i) => {
            if c.heap.immutable_view(h)? {
                let accepted = !accessor
                    && configurable != Some(true)
                    && writable != Some(true)
                    && enumerable != Some(false)
                    && c.heap
                        .indexed_value(h, i)?
                        .is_some_and(|old| value.is_none_or(|v| c.same(v, old)));
                return finish(c, h, accepted);
            }
            if c.phase < FIRST
                && (c.heap.indexed_value(h, i)?.is_none()
                    || accessor
                    || [writable, enumerable, configurable].contains(&Some(false)))
            {
                return finish(c, h, false);
            }
            if let Some(v) = value {
                c.phase = c.phase.saturating_sub(FIRST);
                let Some(n) = c.element_step(c.heap.element(h)?.ok_or(TYPE)?, v)? else {
                    c.phase += FIRST;
                    return Ok(None);
                };
                c.heap.write_indexed(h, i, n)?;
            }
            return finish(c, h, true);
        }
    }
    let length = if matches!(&key,PropertyKey::Text(k) if k==LENGTH) && c.heap.length(h)?.is_some()
    {
        if let Some(v) = value {
            let Some(n) = size(c, v)? else {
                return Ok(None);
            };
            Some(n)
        } else {
            Some(c.heap.length(h)?.ok_or(StorageError::Kind)?.value)
        }
    } else {
        None
    };
    let current = c.heap.observed_key(h, &key)?;
    let existing = current.map(|d| d.attributes);
    let mut attrs = Attributes {
        enumerable: enumerable.unwrap_or(existing.is_some_and(|a| a.enumerable)),
        configurable: configurable.unwrap_or(existing.is_some_and(|a| a.configurable)),
        writable: writable.unwrap_or(existing.is_some_and(|a| a.writable)),
    };
    let old = match current.map(|d| d.value) {
        Some(Member::Restricted) => {
            let method = Some(c.heap.realm_of(h)?.ok_or(UNKNOWN)?.thrower);
            Some(Member::accessor(method, method)?)
        }
        other => other,
    };
    if let Some(n) = length {
        if attrs.configurable || attrs.enumerable || accessor {
            return finish(c, h, false);
        }
        c.phase = if attrs.writable {
            RESIZE_WRITABLE
        } else {
            RESIZE
        };
        c.length = u64::from(n);
        return resize(c, h);
    }
    let ok = if accessor || (!data && matches!(old, Some(Member::Accessor(_)))) {
        let (g, s) = match old {
            Some(Member::Accessor(pair)) => pair.methods(),
            _ => (None, None),
        };
        attrs.writable = false;
        let (get, set) = (get.unwrap_or(g), set.unwrap_or(s));
        match key {
            PropertyKey::Text(name) => c.heap.define_accessor(h, name, get, set, attrs)?,
            PropertyKey::Symbol(id) => c.heap.define_symbol(
                h,
                id,
                Data {
                    value: Member::accessor(get, set)?,
                    attributes: attrs,
                },
                false,
            )?,
        }
    } else {
        let previous = match old {
            Some(Member::Value(v)) => v,
            Some(Member::Restricted) => return Err(UNKNOWN),
            _ => Value::Undefined,
        };
        let actual = value.unwrap_or(previous);
        let same = c.same(previous, actual);
        c.heap.define_key(
            h,
            key,
            Data {
                value: actual,
                attributes: attrs,
            },
            same,
        )?
    };
    finish(c, h, ok)
}
