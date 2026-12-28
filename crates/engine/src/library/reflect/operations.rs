//! The target controls descriptor lookup. A separate receiver supplies
//! accessor `this` and owns the result of an ordinary data write.
use super::*;
use ruvex_heap::{NumericKey, Prototype};

pub(in crate::library) fn operation(c: &mut Invocation<'_>, first: Slot, method: Method) -> Step {
    use Method::*;
    let Value::Object(h) = first else {
        return Err(TYPE);
    };
    match method {
        ReflectDefineProperty => descriptor::define(c, first),
        ReflectGetOwnPropertyDescriptor => one(c, first),
        ReflectGetPrototypeOf => prototype(c, first, GetPrototypeOf),
        ReflectSetPrototypeOf => {
            let p = parent(c.argument(1)?)?;
            Ok(Some(Value::Boolean(c.heap.set_prototype(h, p)?)))
        }
        ReflectIsExtensible => Ok(Some(Value::Boolean(c.heap.extensible(h)?))),
        ReflectPreventExtensions => {
            if c.heap.variable_index_set(h)? {
                return Ok(Some(Value::Boolean(false)));
            }
            standard::expose_symbols(c.heap, h)?;
            c.heap.prevent_extensions(h)?;
            Ok(Some(Value::Boolean(true)))
        }
        ReflectOwnKeys if c.protected_global(h) => {
            let Some(snapshot) = c.prototype else {
                let snapshot = c.heap.object()?;
                c.heap.set_prototype(snapshot, Prototype::Null)?;
                c.prototype = Some(snapshot);
                return Ok(None);
            };
            if c.output.is_none() {
                if snapshot_global_key(c, h, snapshot, true, true)? {
                    return Ok(None);
                }
                c.cursor = 0;
            }
            own_keys(c, snapshot)
        }
        ReflectOwnKeys => own_keys(c, h),
        _ if matches!(c.cursor, DEFINE | DELEGATE)
            && matches!(method, ReflectSet | ReflectGet | ReflectHas) =>
        {
            Ok(Some(c.callback_result()?))
        }
        ReflectSet if c.cursor != 0 => resume_set(c),
        ReflectGet if c.cursor != 0 => Ok(Some(c.callback_result()?)),
        _ => {
            let Some(key) = c.name_step(c.argument(1)?)? else {
                return Ok(None);
            };
            match method {
                ReflectDeleteProperty => {
                    let ok = match key {
                        PropertyKey::Text(k) if c.protected_global(h) => {
                            match c.update_global_data(h, &k, None)? {
                                Some(ok) => ok,
                                None => c.heap.delete(h, &k)?,
                            }
                        }
                        PropertyKey::Text(k) => c.heap.delete(h, &k)?,
                        PropertyKey::Symbol(id) => c.heap.delete_symbol(h, id)?,
                    };
                    Ok(Some(Value::Boolean(ok)))
                }
                ReflectGet | ReflectHas | ReflectSet => access(c, h, key, method),
                _ => Err(UNKNOWN),
            }
        }
    }
}

fn own_keys(c: &mut Invocation<'_>, h: Handle) -> Step {
    let Some(out) = c.output else {
        standard::expose_symbols(c.heap, h)?;
        c.output = Some(c.heap.array()?);
        return Ok(None);
    };
    if let Some(name) = c.heap.namespace_key(h, c.cursor)? {
        let mut key = c.heap.buffer(name.len())?;
        key.extend_from_slice(name);
        let value = Value::String(PayloadKey::Dynamic(c.heap.insert(key)?));
        standard::append(c.heap, out, value)?;
        c.cursor += 1;
        return Ok(None);
    }
    let Some((key, _)) = c.heap.own_key_at(h, c.cursor)? else {
        return Ok(Some(Value::Object(out)));
    };
    let value = match key {
        PropertyKey::Text(k) => Value::String(PayloadKey::Dynamic(c.heap.insert(k)?)),
        PropertyKey::Symbol(id) => Value::Symbol(id),
    };
    standard::append(c.heap, out, value)?;
    c.cursor += 1;
    Ok(None)
}

fn numeric(c: &Invocation<'_>, h: Handle, key: &PropertyKey) -> Result<NumericKey, Failure> {
    Ok(match key {
        PropertyKey::Text(k) => c.heap.numeric_key(h, k)?,
        PropertyKey::Symbol(_) => NumericKey::Ordinary,
    })
}

fn access(c: &mut Invocation<'_>, target: Handle, key: PropertyKey, op: Method) -> Step {
    let set = op == Method::ReflectSet;
    let index = if set { 3 } else { 2 };
    let receiver = if c.count > index {
        c.argument(index)?
    } else {
        Value::Object(target)
    };
    let mut h = target;
    let descriptor = loop {
        if c.protected_global(h)
            && let PropertyKey::Text(name) = &key
            && let Some(d) = c.global_own(h, name)?
        {
            break Some(Data {
                value: Member::Value(d.value),
                attributes: d.attributes,
            });
        }
        if c.heap.is_proxy(h)? {
            let f = standard::internal_method(c.heap, op)?;
            let k = proxy::key_value(c, key)?;
            c.cursor = DELEGATE;
            match op {
                Method::ReflectSet => c.call_four(
                    f,
                    Value::Undefined,
                    [Value::Object(h), k, c.argument(2)?, receiver],
                ),
                Method::ReflectGet => {
                    c.call_three(f, Value::Undefined, [Value::Object(h), k, receiver])
                }
                _ => c.call_two(f, Value::Undefined, [Value::Object(h), k]),
            }
            return Ok(None);
        }
        if set && c.heap.is_module_namespace(h)? {
            return Ok(Some(Value::Boolean(false)));
        }
        if op == Method::ReflectHas
            && let PropertyKey::Text(k) = &key
            && let Some(has) = c.heap.namespace_has(h, k)?
        {
            return Ok(Some(Value::Boolean(has)));
        }
        // Writes must check integer-indexed restrictions before observing a
        // descriptor. Reads get the descriptor and prototype decision together.
        if set {
            let kind = numeric(c, h, &key)?;
            if kind != NumericKey::Ordinary {
                if c.heap.immutable_view(h)? {
                    return Ok(Some(Value::Boolean(false)));
                }
                if receiver == Value::Object(h) {
                    return element(c, h, kind);
                }
            }
        }
        use ruvex_heap::MemberStep;
        let parent = match &key {
            PropertyKey::Text(name) => match c.heap.observed_step(h, name)? {
                MemberStep::Own(d) => break Some(d),
                MemberStep::InvalidIndex if set => return Ok(Some(Value::Boolean(true))),
                MemberStep::InvalidIndex => break None,
                MemberStep::Inherited(proto) => proto,
            },
            PropertyKey::Symbol(id) => match c.heap.symbol_member(h, *id)? {
                Some(d) => break Some(d),
                None => c.heap.prototype(h)?,
            },
        };
        match parent {
            Prototype::Link(p) => h = p,
            Prototype::Null => break None,
            Prototype::Intrinsic => return Err(UNKNOWN),
        }
    };
    if op == Method::ReflectHas {
        return Ok(Some(Value::Boolean(descriptor.is_some())));
    }
    if let Some(d) = descriptor {
        match d.value {
            Member::Value(v) => {
                if !set {
                    return Ok(Some(v));
                }
                if !d.attributes.writable {
                    return Ok(Some(Value::Boolean(false)));
                }
            }
            Member::Accessor(pair) => {
                let (get, write) = pair.methods();
                if set {
                    let Some(f) = write else {
                        return Ok(Some(Value::Boolean(false)));
                    };
                    c.call_one(f, receiver, c.argument(2)?);
                } else {
                    let Some(f) = get else {
                        return Ok(Some(Value::Undefined));
                    };
                    c.call_zero(f, receiver);
                }
                c.cursor = ACCESSOR;
                return Ok(None);
            }
            Member::Restricted => return Err(TYPE),
            _ => return Err(StorageError::Kind.into()),
        }
    }
    if !set {
        return Ok(Some(Value::Undefined));
    }
    let Value::Object(r) = receiver else {
        return Ok(Some(Value::Boolean(false)));
    };
    let value = c.argument(2)?;
    if c.protected_global(r)
        && let PropertyKey::Text(name) = &key
        && let Some(ok) = c.update_global_data(r, name, Some(value))?
    {
        return Ok(Some(Value::Boolean(ok)));
    }
    if c.heap.is_proxy(r)? {
        let name = proxy::key_value(c, key)?;
        c.output = Some(r);
        c.saved = Some(name);
        c.cursor = RECEIVER;
        let method = standard::internal_method(c.heap, Method::ReflectGetOwnPropertyDescriptor)?;
        c.call_two(method, Value::Undefined, [receiver, name]);
        return Ok(None);
    }
    let mut next = Data::ordinary(value);
    if let Some(d) = c.heap.observed_key(r, &key)? {
        if !matches!(d.value, Member::Value(_)) || !d.attributes.writable {
            return Ok(Some(Value::Boolean(false)));
        }
        next.attributes = d.attributes;
    }
    if matches!(&key,PropertyKey::Text(k) if k==LENGTH) && c.heap.length(r)?.is_some() {
        c.cursor = ARRAY_LENGTH;
        c.output = Some(r);
        return descriptor::assign_length(c, r, value);
    }
    let kind = numeric(c, r, &key)?;
    if kind != NumericKey::Ordinary {
        if let NumericKey::Element(i) = kind
            && c.heap.indexed_value(r, i)?.is_some()
        {
            return element(c, r, kind);
        }
        return Ok(Some(Value::Boolean(false)));
    }
    Ok(Some(Value::Boolean(
        c.heap.define_key(r, key, next, false)?,
    )))
}

// A suspended value conversion must never repeat key conversion or lookup.
const ACCESSOR: usize = 1;
const ARRAY_LENGTH: usize = 2;
const BYTE: usize = 3;
const INVALID: usize = 4;
const RECEIVER: usize = 5;
const DEFINE: usize = 6;
const DELEGATE: usize = 7;

fn element(c: &mut Invocation<'_>, h: Handle, kind: NumericKey) -> Step {
    if c.heap.immutable_view(h)? {
        return Ok(Some(Value::Boolean(false)));
    }
    c.output = Some(h);
    if let NumericKey::Element(i) = kind {
        c.cursor = BYTE;
        c.length = u64::from(i);
    } else {
        c.cursor = INVALID;
    }
    resume_set(c)
}

fn resume_set(c: &mut Invocation<'_>) -> Step {
    if c.cursor == ACCESSOR {
        c.discard_setter_result();
        return Ok(Some(Value::Boolean(true)));
    }
    let h = c.output.ok_or(StorageError::Kind)?;
    let value = c.argument(2)?;
    if c.cursor == RECEIVER {
        let previous = c.callback_result()?;
        if let Value::Object(d) = previous
            && descriptor::field(c, d, "writable")? != Some(Value::Boolean(true))
        {
            return Ok(Some(Value::Boolean(false)));
        }
        let d = c.heap.object()?;
        c.heap.set_prototype(d, Prototype::Null)?;
        proxy::put(c, d, "value", value)?;
        if matches!(previous, Value::Undefined) {
            for name in ["enumerable", "configurable", "writable"] {
                proxy::put(c, d, name, Value::Boolean(true))?;
            }
        }
        let method = standard::internal_method(c.heap, Method::ReflectDefineProperty)?;
        c.call_three(
            method,
            Value::Undefined,
            [
                Value::Object(h),
                c.saved.ok_or(StorageError::Kind)?,
                Value::Object(d),
            ],
        );
        c.cursor = DEFINE;
        return Ok(None);
    }
    if c.cursor == ARRAY_LENGTH {
        return descriptor::assign_length(c, h, value);
    }
    let Some(n) = c.element_step(c.heap.element(h)?.ok_or(TYPE)?, value)? else {
        return Ok(None);
    };
    if c.cursor == BYTE {
        c.heap.write_indexed(h, c.length as u32, n)?;
    }
    Ok(Some(Value::Boolean(true)))
}
