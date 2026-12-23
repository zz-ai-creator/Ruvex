//! List elements retain their UTF-16 payload, including isolated surrogates.
use super::*;
use ruvex_heap::Handle;

pub(super) fn join_index(i: usize, count: usize) -> usize {
    if count == 2 {
        0
    } else if i == 1 {
        1
    } else if i + 1 == count {
        3
    } else {
        2
    }
}

fn part(c: &mut Invocation<'_>, array: Handle, kind: &str, value: Slot) -> Result<(), Failure> {
    let h = c.heap.object()?;
    let label = locale::text(c, kind)?;
    for (name, v) in [("type", label), ("value", value)] {
        let mut key = c.heap.buffer(name.len())?;
        key.extend(name.encode_utf16());
        c.heap.define_initial(h, key, Data::ordinary(v))?;
    }
    standard::append(c.heap, array, Value::Object(h))?;
    Ok(())
}
pub(super) fn format(c: &mut Invocation<'_>, first: Slot, split: bool) -> Step {
    let Value::Object(receiver) = c.receiver else {
        return Err(TYPE);
    };
    let Some(PrivateElement::Field(Value::Object(record))) = c
        .heap
        .private_element(receiver, brand(c, Method::ListFormatCtor)?)?
    else {
        return Err(TYPE);
    };
    if first == Value::Undefined {
        return Ok(Some(if split {
            Value::Object(c.heap.array()?)
        } else {
            locale::text(c, "")?
        }));
    }
    let Some(Value::Object(items)) = iterators::consume::strings(c, first)? else {
        return Ok(None);
    };
    let len = c.heap.length(items)?.ok_or(UNKNOWN)?.value as usize;
    let get = |i| ascii(c, c.heap.direct_index(record, i)?.ok_or(UNKNOWN)?);
    let patterns = c
        .locale_provider
        .ok_or(UNKNOWN)?
        .list_patterns(&get(0)?, &get(1)?, &get(2)?)
        .ok_or(UNKNOWN)?;
    let array = if split { Some(c.heap.array()?) } else { None };
    let mut capacity = 0usize;
    if !split {
        for i in 0..len {
            let value = c.heap.direct_index(items, i as u32)?.ok_or(UNKNOWN)?;
            let count = c.string_units(value).ok_or(TYPE)?.len();
            capacity = capacity.checked_add(count).ok_or(StorageError::Limit)?;
            if i > 0 {
                let (sep, suffix) = patterns[join_index(i, len)];
                capacity = capacity
                    .checked_add(sep.encode_utf16().count() + suffix.encode_utf16().count())
                    .ok_or(StorageError::Limit)?;
            }
        }
    }
    let mut out = c.heap.buffer(capacity)?;
    let mut emit =
        |c: &mut Invocation<'_>, item: Option<Slot>, text: &str| -> Result<(), Failure> {
            if item.is_none() && text.is_empty() {
                return Ok(());
            }
            if let Some(a) = array {
                if let Some(v) = item {
                    part(c, a, "element", v)?
                } else {
                    let t = locale::text(c, text)?;
                    part(c, a, "literal", t)?
                }
            } else if let Some(v) = item {
                let units = c.string_units(v).ok_or(TYPE)?;

                out.extend_from_slice(units);
            } else {
                out.extend(text.encode_utf16());
            }
            Ok(())
        };
    for i in 0..len {
        let v = c.heap.direct_index(items, i as u32)?.ok_or(UNKNOWN)?;
        if i > 0 {
            emit(c, None, patterns[join_index(i, len)].0)?
        }
        emit(c, Some(v), "")?;
    }
    for i in (1..len).rev() {
        emit(c, None, patterns[join_index(i, len)].1)?
    }
    Ok(Some(if let Some(a) = array {
        Value::Object(a)
    } else {
        Value::String(PayloadKey::Dynamic(c.heap.insert(out)?))
    }))
}
