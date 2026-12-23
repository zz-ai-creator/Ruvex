//! Built-in iterators keep the receiver alive until the first exhausted step.
//! Length and indexed reads can independently call into guest code.
use super::*;
use ruvex_heap::{Data, Handle, Iteration, PayloadKey};

pub(super) fn result(c: &mut Invocation<'_>, value: Slot, done: bool) -> Step {
    let out = c.heap.object()?;
    for (key, v) in [("value", value), ("done", Value::Boolean(done))] {
        let mut name = c.heap.buffer(key.len())?;
        name.extend(key.encode_utf16());
        c.heap.define_initial(out, name, Data::ordinary(v))?;
    }
    Ok(Some(Value::Object(out)))
}
pub(super) fn resume(c: &mut Invocation<'_>, method: Method, value: Slot) -> Step {
    use ruvex_heap::GeneratorState::*;
    use ruvex_vm::services::Resume;
    let Value::Object(h) = c.receiver else {
        return Err(TYPE);
    };
    let state = c.heap.generator_state(h)?.ok_or(TYPE)?;
    if state == Executing {
        return Err(TYPE);
    }
    let kind = match method {
        Method::GeneratorReturn => Resume::Return,
        Method::GeneratorThrow => Resume::Throw,
        _ => Resume::Next,
    };
    if state == Completed || (state == Start && kind != Resume::Next) {
        if kind == Resume::Throw {
            if state == Start {
                c.heap.close_generator(h)?;
            }
            return Err(c.rethrow(value));
        }
        let reply = result(
            c,
            if kind == Resume::Next {
                Value::Undefined
            } else {
                value
            },
            true,
        )?;
        if state == Start {
            c.heap.close_generator(h)?;
        }
        return Ok(reply);
    }
    c.resume_generator(h, kind, value);
    Ok(None)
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
    if matches!(
        kind,
        Iteration::Wrapped | Iteration::Helper | Iteration::Map | Iteration::Set
    ) || text != (kind == Iteration::Text)
    {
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
        let reply = result(c, Value::String(PayloadKey::Dynamic(h)), false)?;
        c.heap
            .advance_iterator(iterator, Some(index + width as u64))?;
        return Ok(reply);
    }
    if c.phase == 0 {
        if c.output.is_none() {
            c.output = Some(owner);
            c.length = index;
        }
        let Some(len) = (if c.heap.is_indexed(owner)? {
            Some(Value::Number(
                c.heap.element_count(owner)?.ok_or(TYPE)? as f64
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
    let reply = if kind == Iteration::Keys {
        result(c, Value::Number(c.length as f64), false)
    } else {
        c.phase = 2;
        element(c, owner, kind)
    };
    // Guest accessors run after this step, so the increment is visible on
    // reentry. A failed allocation retries the same index after collection.
    if live && !matches!(reply, Err(Failure::Storage(_))) {
        c.heap.advance_iterator(iterator, Some(c.length + 1))?;
    }
    reply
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
            let Value::Object(h) = c.receiver else {
                return Ok(Some(Value::Undefined));
            };
            let Some(kind) = c.heap.element(h)? else {
                return Ok(Some(Value::Undefined));
            };
            let mut tag = c.heap.buffer(kind.name().len())?;
            tag.extend(kind.name().encode_utf16());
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
    if c.phase == 2 {
        let operation = match c.callback_result()? {
            Value::Undefined => Method::ProxyField,
            Value::Object(_) => Method::ProxyStrictSet,
            _ => return Err(StorageError::Kind.into()),
        };
        let f = standard::internal_method(c.heap, operation)?;
        c.call_three(
            f,
            Value::Undefined,
            [c.receiver, c.saved.ok_or(StorageError::Kind)?, input],
        );
        c.phase = 1;
        return Ok(None);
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
    // A missing own descriptor bypasses inherited setters. Existing properties
    // require a strict Set, even if a proxy changes its target during lookup.
    if c.heap.is_proxy(obj)? || c.protected_global(obj) {
        let name = proxy::key_value(c, key)?;
        let lookup = standard::internal_method(c.heap, Method::ReflectGetOwnPropertyDescriptor)?;
        c.saved = Some(name);
        c.call_two(lookup, Value::Undefined, [c.receiver, name]);
        c.phase = 2;
        return Ok(None);
    }
    let data = match c.heap.observed_key(obj, &key)? {
        None => Data::ordinary(input),
        Some(Data {
            value: Member::Accessor(pair),
            ..
        }) => {
            let set = pair.set().ok_or(TYPE)?;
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

/// Prove that the implicit values iterator, its next method and its
/// early close cannot enter JavaScript. Recheck at every binding, including
/// when a prior call used the same array with an untouched prototype.
pub(super) fn array_iteration(heap: &ruvex_heap::Heap, h: Handle) -> Result<bool, StorageError> {
    use ruvex_heap::{Member, Prototype};
    if heap.symbol_field(h, 0)?.is_some() {
        return Ok(false);
    }
    let Some(r) = heap.realm() else {
        return Ok(heap.prototype(h)? == Prototype::Intrinsic);
    };
    if heap.prototype(h)? != Prototype::Link(r.array) {
        return Ok(false);
    }
    let intrinsic = |member: Option<Data<Member>>, method| -> Result<bool, StorageError> {
        let code = match member.map(|d| d.value) {
            Some(Member::Value(Value::Object(f))) => heap.native(f)?,
            Some(Member::Deferred { code, .. }) => Some(code),
            _ => None,
        };
        Ok(code.and_then(Method::resolve) == Some(method))
    };
    if let Some(key) = heap.well_known(&b"iterator".map(u16::from))?
        && !intrinsic(heap.symbol_member(r.array, key)?, Method::ArrayValues)?
    {
        return Ok(false);
    }

    // Only trust the private registry's identities. The two iterator
    // prototypes may still be lazy. Never traverse arbitrary guest chains.
    let close = &b"return".map(u16::from);
    if heap.member(r.object, close)?.is_some() {
        return Ok(false);
    }
    let Some(Value::Object(ctor)) = heap.direct_value(r.registry, &b"Iterator".map(u16::from))?
    else {
        return Ok(true);
    };
    let Some(Value::Object(base)) = heap.direct_value(ctor, &b"prototype".map(u16::from))? else {
        return Ok(false);
    };
    if heap.prototype(base)? != Prototype::Link(r.object) || heap.member(base, close)?.is_some() {
        return Ok(false);
    }
    let Some(Value::Object(proto)) =
        heap.direct_value(r.registry, &b"Array Iterator".map(u16::from))?
    else {
        return Ok(true);
    };
    Ok(heap.prototype(proto)? == Prototype::Link(base)
        && heap.member(proto, close)?.is_none()
        && intrinsic(
            heap.member(proto, &b"next".map(u16::from))?,
            Method::ArrayNext,
        )?)
}
