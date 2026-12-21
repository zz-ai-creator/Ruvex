//! Resumable construction of native errors, including observable message
//! conversion and HasProperty/Get of the optional cause.
use super::*;
use Method::*;
use ruvex_heap::{Attributes, Data, Handle, PayloadKey};
fn obj(v: Slot) -> Result<Handle, Failure> {
    if let Value::Object(h) = v {
        Ok(h)
    } else {
        Err(TYPE)
    }
}
pub(super) fn string(c: &mut Invocation<'_>, s: &str) -> Result<Slot, Failure> {
    let mut buf = c.heap.buffer(s.len())?;
    buf.extend(s.encode_utf16());
    Ok(Value::String(PayloadKey::Dynamic(c.heap.insert(buf)?)))
}
pub(super) fn field(
    c: &mut Invocation<'_>,
    h: Handle,
    name: &str,
    v: Slot,
    enumerable: bool,
) -> Result<(), Failure> {
    let mut key = c.heap.buffer(name.len())?;
    key.extend(name.encode_utf16());
    c.heap.define_initial(
        h,
        key,
        Data {
            value: v,
            attributes: Attributes {
                enumerable,
                writable: true,
                configurable: true,
            },
        },
    )?;
    Ok(())
}

pub(super) fn construct(c: &mut Invocation<'_>, kind: Method, first: Slot) -> Step {
    let index = match kind {
        AggregateError => 1,
        SuppressedError => 2,
        _ => 0,
    };
    if c.phase == 0 {
        let message = match c.argument(index)? {
            Value::Undefined => None,
            v => {
                let Some(s) = c.string_step(v)? else {
                    return Ok(None);
                };
                Some(s)
            }
        };
        let err = standard::error(c.heap, kind, message)?;
        if kind == SuppressedError {
            field(c, err, "error", first, false)?;
            field(c, err, "suppressed", c.argument(1)?, false)?;
            return Ok(Some(Value::Object(err)));
        }
        c.output = Some(err);
        if let Value::Object(opts) = c.argument(index + 1)? {
            let has = standard::internal_method(c.heap, ReflectHas)?;
            let key = string(c, "cause")?;
            c.phase = 1;
            c.call_two(has, Value::Undefined, [Value::Object(opts), key]);
            return Ok(None);
        }
        c.phase = 3;
    }
    let err = c.output.ok_or(UNKNOWN)?;
    if c.phase == 1 {
        c.phase = if c.callback_result()? == Value::Boolean(true) {
            2
        } else {
            3
        };
    }
    if c.phase == 2 {
        let Some(cause) = c.descriptor_field(obj(c.argument(index + 1)?)?, "cause")? else {
            return Ok(None);
        };
        field(c, err, "cause", cause.unwrap_or(Value::Undefined), false)?;
        c.phase = 3;
    }
    if kind != AggregateError {
        return Ok(Some(Value::Object(err)));
    }
    if c.phase == 3 {
        let list = standard::internal_method(c.heap, PromiseErrorList)?;
        c.phase = 4;
        c.call_one(list, Value::Undefined, first);
        return Ok(None);
    }
    let list = obj(c.callback_result()?)?;
    field(c, err, "errors", Value::Object(list), false)?;
    Ok(Some(Value::Object(err)))
}

/// Read and coerce name before looking up message. Both lookups and both
/// conversions may suspend to execute guest code.
pub(super) fn display(c: &mut Invocation<'_>) -> Step {
    let receiver = obj(c.receiver)?;
    if c.phase == 0 {
        scratch::begin(c, receiver)?;
        c.phase = 1;
    }
    if c.phase == 1 {
        let Some(v) = c.descriptor_field(receiver, "name")? else {
            return Ok(None);
        };
        scratch::save(c, 1, v.unwrap_or(Value::Undefined))?;
        c.phase = 2;
    }
    if c.phase == 2 {
        let name = match scratch::slot(c, 1)? {
            Value::Undefined => string(c, "Error")?,
            v => {
                let Some(s) = c.string_step(v)? else {
                    return Ok(None);
                };
                s
            }
        };
        scratch::save(c, 1, name)?;
        c.phase = 3;
    }
    if c.phase == 3 {
        let Some(v) = c.descriptor_field(receiver, "message")? else {
            return Ok(None);
        };
        scratch::save(c, 2, v.unwrap_or(Value::Undefined))?;
        c.phase = 4;
    }
    if c.phase == 4 {
        let name = scratch::slot(c, 1)?;
        let msg = match scratch::slot(c, 2)? {
            Value::Undefined => return Ok(Some(name)),
            v => {
                let Some(s) = c.string_step(v)? else {
                    return Ok(None);
                };
                s
            }
        };
        if c.string_units(name).ok_or(StorageError::Kind)?.is_empty() {
            return Ok(Some(msg));
        }
        if c.string_units(msg).ok_or(StorageError::Kind)?.is_empty() {
            return Ok(Some(name));
        }
        let concat = standard::internal_method(c.heap, Concat)?;
        let sep = string(c, ": ")?;
        c.phase = 5;
        c.call_two(concat, name, [sep, msg]);
        return Ok(None);
    }
    Ok(Some(c.callback_result()?))
}
