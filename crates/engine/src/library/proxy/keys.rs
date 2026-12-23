//! Read the entire array-like result before checking for duplicate keys.
//! Both passes and the target audit charge one entry per VM dispatch.
use super::*;
use ruvex_heap::Prototype;

/// for-in snapshots names at each level, but consults live descriptors
/// between loop bodies. The heap owns the shadowing and duplicate state.
pub(in crate::library) fn next_key(c: &mut Invocation<'_>, input: Slot) -> Step {
    use ruvex_heap::EnumerationStep::*;
    let cursor = object(input)?;
    match c.phase {
        1 => {
            c.output = Some(object(c.callback_result()?)?);
            c.phase = 2;
            c.cursor = 0;
        }
        2 => {
            let list = c.output.ok_or(StorageError::Kind)?;
            if c.cursor < c.heap.length(list)?.ok_or(StorageError::Kind)?.value as usize {
                let units = c.property_key(at(c, list, c.cursor)?)?;
                c.heap.enumerate_proxy_name(cursor, Some(units))?;
                c.cursor += 1;
            } else {
                c.heap.enumerate_proxy_name(cursor, None)?;
                c.output = None;
                c.phase = 0;
            }
        }
        3 => {
            let v = c.callback_result()?;
            let show = match v {
                Value::Object(d) => {
                    descriptor::field(c, d, "enumerable")? == Some(Value::Boolean(true))
                }
                _ => false,
            };
            c.heap
                .enumerate_proxy_field(cursor, matches!(v, Value::Object(_)))?;
            if show {
                return Ok(Some(c.saved.ok_or(StorageError::Kind)?));
            }
            c.phase = 0;
        }
        4 => {
            let v = c.callback_result()?;
            c.heap.enumerate_proxy_parent(
                cursor,
                match v {
                    Value::Object(h) => Some(h),
                    _ => None,
                },
            )?;
            c.phase = 0;
        }
        _ => match c.heap.advance_with_globals(cursor)? {
            Pending => (),
            Done => return Ok(Some(Value::Undefined)),
            Key(k) => return Ok(Some(Value::String(k))),
            ProxyNames(p) => {
                let f = standard::internal_method(c.heap, OwnNames)?;
                c.call_one(f, Value::Undefined, Value::Object(p));
                c.phase = 1;
            }
            ProxyField(p, k) if c.protected_global(p) => {
                let value = Value::String(k);
                let name = c.string_units(value).ok_or(StorageError::Kind)?;
                let visible = reflect::global_visibility(c, p, name)?;
                c.heap.enumerate_proxy_field(cursor, visible.is_some())?;
                if visible == Some(true) {
                    return Ok(Some(value));
                }
            }
            ProxyField(p, k) => {
                let f = standard::internal_method(c.heap, ReflectGetOwnPropertyDescriptor)?;
                c.saved = Some(Value::String(k));
                c.call_two(f, Value::Undefined, [Value::Object(p), Value::String(k)]);
                c.phase = 3;
            }
            ProxyParent(p) => {
                let f = standard::internal_method(c.heap, ReflectGetPrototypeOf)?;
                c.call_one(f, Value::Undefined, Value::Object(p));
                c.phase = 4;
            }
        },
    }
    Ok(None)
}

fn slot(c: &Invocation<'_>, record: Handle, i: u8) -> Result<Handle, Failure> {
    object(c.heap.cell(record, 0, i)?.ok_or(StorageError::Kind)?)
}
fn at(c: &Invocation<'_>, array: Handle, i: usize) -> Result<Slot, Failure> {
    c.heap
        .direct_index(array, i as u32)?
        .ok_or(StorageError::Kind.into())
}

pub(super) fn begin(c: &mut Invocation<'_>, result: Slot) -> Step {
    let source = object(result)?;
    let record = c.heap.environment(None, 3)?;
    let array = c.heap.array()?;
    let seen = c.heap.object()?;
    c.heap.set_prototype(seen, Prototype::Null)?;
    for (i, h) in [source, array, seen].into_iter().enumerate() {
        c.heap
            .set_cell(record, 0, i as u8, Value::Object(h), true)?;
    }
    c.output = Some(record);
    c.saved = None;
    c.phase = LIST;
    Ok(None)
}

pub(super) fn resume(
    c: &mut Invocation<'_>,
    target: Handle,
    proxy: Handle,
    original: Method,
) -> Step {
    let record = c.output.ok_or(StorageError::Kind)?;
    let source = slot(c, record, 0)?;
    let out = slot(c, record, 1)?;
    let seen = slot(c, record, 2)?;
    if c.phase == LIST {
        if c.saved.is_none() {
            let Some(v) = c.read_from(Value::Object(source), None)? else {
                return Ok(None);
            };
            c.saved = Some(v);
        }
        let Some(n) = c.number_step(c.saved.ok_or(StorageError::Kind)?)? else {
            return Ok(None);
        };
        c.length = (n as u64).min((1u64 << 53) - 1);
        c.phase = READ;
        c.saved = None;
        return Ok(None);
    }
    if c.phase == READ {
        if (c.cursor as u64) < c.length {
            if c.cursor >= u32::MAX as usize {
                return Err(StorageError::Limit.into());
            }
            let Some(v) = c.read_from(Value::Object(source), Some(c.cursor as u64))? else {
                return Ok(None);
            };
            if !matches!(v, Value::String(_) | Value::Symbol(_)) {
                return Err(TYPE);
            }
            standard::append(c.heap, out, v)?;
            c.cursor += 1;
            return Ok(None);
        }
        c.phase = CHECK;
        c.cursor = 0;
    }
    if c.phase == CHECK {
        if (c.cursor as u64) < c.length {
            let k = key(c, at(c, out, c.cursor)?)?;
            if c.heap.observed_key(seen, &k)?.is_some() {
                return Err(TYPE);
            }
            if !c
                .heap
                .define_key(seen, k, Data::ordinary(Value::Boolean(true)), false)?
            {
                return Err(StorageError::Kind.into());
            }
            c.cursor += 1;
            return Ok(None);
        }
        // Virtual global keys also require a complete own-key snapshot.
        if c.heap.is_proxy(target)? || c.protected_global(target) {
            let f = standard::internal_method(c.heap, ReflectIsExtensible)?;
            c.call_one(f, Value::Undefined, Value::Object(target));
            c.phase = KEYS_EXTENSIBLE;
            return Ok(None);
        }
        standard::expose_symbols(c.heap, target)?;
        c.phase = AUDIT;
        c.cursor = 0;
    }
    let locked = !c.heap.extensible(target)?;
    if let Some((k, d)) = c.heap.own_key_at(target, c.cursor)? {
        if (locked || !d.attributes.configurable) && c.heap.observed_key(seen, &k)?.is_none() {
            return Err(TYPE);
        }
        c.cursor += 1;
        return Ok(None);
    }
    if locked && c.cursor as u64 != c.length {
        return Err(TYPE);
    }
    select(c, proxy, Value::Object(out), original)
}

// The target may be another proxy. Capture extensibility before asking
// for its keys. Even a missing required key must not mask an exception
// from a later descriptor lookup. Defer the final membership decision.
pub(super) fn nested(
    c: &mut Invocation<'_>,
    target: Handle,
    proxy: Handle,
    original: Method,
) -> Step {
    let record = c.output.ok_or(StorageError::Kind)?;
    let out = slot(c, record, 1)?;
    let seen = slot(c, record, 2)?;
    match c.phase {
        KEYS_EXTENSIBLE => {
            c.saved = Some(c.callback_result()?);
            let f = standard::internal_method(c.heap, ReflectOwnKeys)?;
            c.call_one(f, Value::Undefined, Value::Object(target));
            c.phase = TARGET_KEYS;
            return Ok(None);
        }
        TARGET_KEYS => {
            let list = object(c.callback_result()?)?;
            // The source array-like is no longer needed.
            if !c.heap.set_cell(record, 0, 0, Value::Object(list), false)? {
                return Err(StorageError::Kind.into());
            }
            c.cursor = 0;
        }
        KEY_DESCRIPTOR => {
            let list = slot(c, record, 0)?;
            let d = c.callback_result()?;
            let required = c.saved == Some(Value::Boolean(false))
                || matches!(d,Value::Object(h) if descriptor::field(c,h,"configurable")?==Some(Value::Boolean(false)));
            if required {
                let k = key(c, at(c, list, c.cursor)?)?;
                if c.heap.observed_key(seen, &k)?.is_none() {
                    // None records a violation. Keep collecting descriptors.
                    c.saved = None;
                }
            }
            c.cursor += 1;
        }
        _ => return Err(StorageError::Kind.into()),
    }
    let list = slot(c, record, 0)?;
    if c.cursor < c.heap.length(list)?.ok_or(StorageError::Kind)?.value as usize {
        let f = standard::internal_method(c.heap, ReflectGetOwnPropertyDescriptor)?;
        c.call_two(
            f,
            Value::Undefined,
            [Value::Object(target), at(c, list, c.cursor)?],
        );
        c.phase = KEY_DESCRIPTOR;
        return Ok(None);
    }
    if c.saved.is_none() || (c.saved == Some(Value::Boolean(false)) && c.cursor as u64 != c.length)
    {
        return Err(TYPE);
    }
    select(c, proxy, Value::Object(out), original)
}

pub(super) fn select(
    c: &mut Invocation<'_>,
    _proxy: Handle,
    result: Slot,
    original: Method,
) -> Step {
    if original == ReflectOwnKeys {
        return Ok(Some(result));
    }
    c.saved = Some(result);
    c.output = Some(c.heap.array()?);
    c.cursor = 0;
    c.length = 0;
    c.phase = FILTER;
    Ok(None)
}

pub(super) fn filter(c: &mut Invocation<'_>, proxy: Handle, original: Method) -> Step {
    let list = object(c.saved.ok_or(StorageError::Kind)?)?;
    let out = c.output.ok_or(StorageError::Kind)?;
    if c.cursor >= c.heap.length(list)?.ok_or(StorageError::Kind)?.value as usize {
        return Ok(Some(Value::Object(out)));
    }
    let v = at(c, list, c.cursor)?;
    if matches!(v, Value::Symbol(_)) == (original == OwnSymbols) {
        let keep = if original == Keys {
            if c.length == 0 {
                let method = standard::internal_method(c.heap, ReflectGetOwnPropertyDescriptor)?;
                c.call_two(method, Value::Undefined, [Value::Object(proxy), v]);
                c.length = 1;
                return Ok(None);
            }
            c.length = 0;
            match c.callback_result()? {
                Value::Object(d) => {
                    descriptor::field(c, d, "enumerable")? == Some(Value::Boolean(true))
                }
                _ => false,
            }
        } else {
            true
        };
        if keep {
            standard::append(c.heap, out, v)?
        }
    }
    c.cursor += 1;
    Ok(None)
}
