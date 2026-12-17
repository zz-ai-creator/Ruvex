//! Built-in iterators keep the receiver alive until the first exhausted step.
//! Length and indexed reads can independently call into guest code.
use super::*;
use ruvex_heap::{Data, Handle, Iteration, PayloadKey};

fn result(c: &mut Invocation<'_>, value: Slot, done: bool) -> Step {
    let out = c.heap.object()?;
    for (key, v) in [("value", value), ("done", Value::Boolean(done))] {
        let mut name = c.heap.buffer(key.len())?;
        name.extend(key.encode_utf16());
        c.heap.define_initial(out, name, Data::ordinary(v))?;
    }
    Ok(Some(Value::Object(out)))
}
fn done(c: &mut Invocation<'_>, iterator: Handle) -> Step {
    c.heap.advance_iterator(iterator, None)?;
    result(c, Value::Undefined, true)
}
fn next(c: &mut Invocation<'_>, text: bool) -> Step {
    let Value::Object(iterator) = c.receiver else {
        return Err(TYPE);
    };
    let (kind, owner, index) = c.heap.iterator_state(iterator)?.ok_or(TYPE)?;
    if matches!(kind, Iteration::Wrapped | Iteration::Helper) || text != (kind == Iteration::Text) {
        return Err(TYPE);
    }
    if c.phase == 2 {
        // Commit the index before a guest getter can reenter next().
        let owner = c.output.ok_or(StorageError::Kind)?;
        return element(c, owner, kind);
    }
    // A reentrant length getter may exhaust the shared iterator. This
    // invocation still reads its captured element, without reviving it.
    let live = owner.is_some();
    let Some(owner) = c.output.or(owner) else {
        return result(c, Value::Undefined, true);
    };
    if text {
        let value = Value::String(c.heap.string_data(owner)?.ok_or(TYPE)?);
        let units = c.string_units(value).ok_or(TYPE)?;
        let i = usize::try_from(index).map_err(|_| StorageError::Kind)?;
        let Some(first) = units.get(i) else {
            return done(c, iterator);
        };
        let width = if (0xd800..=0xdbff).contains(first)
            && units
                .get(i + 1)
                .is_some_and(|u| (0xdc00..=0xdfff).contains(u))
        {
            2
        } else {
            1
        };
        let mut data = c.heap.buffer(width)?;
        data.extend_from_slice(&units[i..i + width]);
        let h = c.heap.insert(data)?;
        c.heap
            .advance_iterator(iterator, Some(index + width as u64))?;
        return result(c, Value::String(PayloadKey::Dynamic(h)), false);
    }
    if c.phase == 0 {
        if c.output.is_none() {
            c.output = Some(owner);
            c.length = index;
        }
        let Some(len) = (if c.heap.is_indexed(owner)? {
            Some(Value::Number(
                c.heap.view_range(owner)?.ok_or(TYPE)?.len() as f64
            ))
        } else {
            c.read_from(Value::Object(owner), None)?
        }) else {
            return Ok(None);
        };
        c.saved = Some(len);
        c.phase = 1;
    }
    let Some(n) = c.number_step(c.saved.ok_or(StorageError::Kind)?)? else {
        return Ok(None);
    };
    let length = (n as u64).min((1 << 53) - 1);
    if c.length >= length {
        return if live {
            done(c, iterator)
        } else {
            result(c, Value::Undefined, true)
        };
    }
    if live {
        c.heap.advance_iterator(iterator, Some(c.length + 1))?;
    }
    if kind == Iteration::Keys {
        return result(c, Value::Number(c.length as f64), false);
    }
    c.phase = 2;
    element(c, owner, kind)
}
fn element(c: &mut Invocation<'_>, owner: Handle, kind: Iteration) -> Step {
    let Some(val) = c.read_from(Value::Object(owner), Some(c.length))? else {
        return Ok(None);
    };
    if kind != Iteration::Entries {
        return result(c, val, false);
    }
    let pair = c.heap.array()?;
    standard::append(c.heap, pair, Value::Number(c.length as f64))?;
    standard::append(c.heap, pair, val)?;
    result(c, Value::Object(pair), false)
}
pub(super) fn call(c: &mut Invocation<'_>, method: Method) -> Step {
    use Method::*;
    match method {
        TypedTag => {
            if !matches!(c.receiver,Value::Object(h) if c.heap.is_indexed(h)?) {
                return Ok(Some(Value::Undefined));
            }
            let mut tag = c.heap.buffer(10)?;
            tag.extend("Uint8Array".encode_utf16());
            return Ok(Some(Value::String(PayloadKey::Dynamic(
                c.heap.insert(tag)?,
            ))));
        }
        IteratorSelf | ArraySpecies => return Ok(Some(c.receiver)),
        IteratorDispose => {
            if c.phase == 1 {
                c.callback_result()?;
                return Ok(Some(Value::Undefined));
            }
            let owner = array_text::receiver(c)?;
            let Some(v) = c.descriptor_field(owner, "return")? else {
                return Ok(None);
            };
            match v {
                None | Some(Value::Null | Value::Undefined) => return Ok(Some(Value::Undefined)),
                Some(Value::Object(f)) if c.heap.is_callable(f)? => {
                    c.call_zero(f, c.receiver);
                    c.phase = 1;
                    return Ok(None);
                }
                _ => return Err(TYPE),
            }
        }
        ArrayNext | StringNext => return next(c, method == StringNext),
        _ => {}
    }
    if matches!(c.receiver, Value::Null | Value::Undefined) {
        return Err(TYPE);
    }
    let (base, kind) = if method == StringIterator {
        let Some(text) = c.string_step(c.receiver)? else {
            return Ok(None);
        };
        let Value::String(s) = text else {
            return Err(TYPE);
        };
        let Value::Object(owner) = c.string_object(s)? else {
            return Err(TYPE);
        };
        (owner, Iteration::Text)
    } else {
        let owner = array_text::receiver(c)?;
        if matches!(method, TypedEntries | TypedValues | TypedKeys)
            && (!c.heap.is_indexed(owner)? || c.heap.view_range(owner)?.is_none())
        {
            return Err(TYPE);
        }
        let kind = match method {
            ArrayEntries | TypedEntries => Iteration::Entries,
            ArrayKeys | TypedKeys => Iteration::Keys,
            ArrayValues | TypedValues => Iteration::Values,
            _ => return Err(UNKNOWN),
        };
        (owner, kind)
    };
    standard::install_global(c.heap, &b"Symbol".map(u16::from))?;
    let proto = standard::iterator_prototype(c.heap, kind == Iteration::Text)?;
    Ok(Some(Value::Object(c.heap.iterator(base, proto, kind)?)))
}

pub(super) mod consume;

pub(super) fn accessor(c: &mut Invocation<'_>, method: Method, input: Slot) -> Step {
    use ruvex_heap::Member;
    if c.phase == 1 {
        c.callback_result()?;
        return Ok(Some(Value::Undefined));
    }
    let (ctor, proto) = standard::iterator_family(c.heap)?;
    if method == Method::IteratorConstructor {
        return Ok(Some(Value::Object(ctor)));
    }
    if method == Method::IteratorTag {
        let mut text = c.heap.buffer(8)?;
        text.extend("Iterator".encode_utf16());
        return Ok(Some(Value::String(PayloadKey::Dynamic(
            c.heap.insert(text)?,
        ))));
    }
    let Value::Object(obj) = c.receiver else {
        return Err(TYPE);
    };
    if obj == proto {
        return Err(TYPE);
    }
    if c.protected_global(obj) {
        return Err(UNKNOWN);
    }
    let key = if method == Method::SetIteratorConstructor {
        let mut name = c.heap.buffer(11)?;
        name.extend("constructor".encode_utf16());
        PropertyKey::Text(name)
    } else {
        PropertyKey::Symbol(
            c.heap
                .well_known(&b"toStringTag".map(u16::from))?
                .ok_or(StorageError::Kind)?,
        )
    };
    let data = match c.heap.observed_key(obj, &key)? {
        None => Data::ordinary(input),
        Some(Data {
            value: Member::Accessor { set: Some(set), .. },
            ..
        }) => {
            c.call_one(set, c.receiver, input);
            c.phase = 1;
            return Ok(None);
        }
        Some(Data {
            value: Member::Value(_),
            attributes,
        }) if attributes.writable => Data {
            value: input,
            attributes,
        },
        _ => return Err(TYPE),
    };
    if !c.heap.define_key(obj, key, data, false)? {
        return Err(TYPE);
    }
    Ok(Some(Value::Undefined))
}
