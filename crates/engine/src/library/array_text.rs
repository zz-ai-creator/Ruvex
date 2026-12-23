//! Resumable generic array conversion. The receiver is boxed once. Each
//! getter result remains a root until its conversion has committed.
use super::*;
use ruvex_heap::{Handle, PayloadKey};

pub(super) fn receiver(c: &mut Invocation<'_>) -> Result<Handle, Failure> {
    if let Some(object) = c.output {
        return Ok(object);
    }
    let object = match c.receiver {
        Value::Undefined | Value::Null => return Err(TYPE),
        Value::Object(h) => h,
        v => {
            let Some(Value::Object(h)) = wrappers::wrap(c, v)? else {
                return Err(StorageError::Kind.into());
            };
            h
        }
    };
    c.output = Some(object);
    Ok(object)
}

pub(super) fn to_string(c: &mut Invocation<'_>) -> Step {
    // Once join is rejected, only resume the intrinsic tag lookup. Both
    // proxy unwrapping and @@toStringTag may suspend independently.
    if c.length != 0 {
        return reflect::tag(c);
    }
    let base = receiver(c)?;
    let Some(field) = c.descriptor_field(base, "join")? else {
        return Ok(None);
    };
    if let Some(Value::Object(method)) = field
        && c.heap.is_callable(method)?
    {
        // Ignore every argument passed to toString. A replacement join
        // may return any JS value, including a non-string.
        c.forward_list(method, Value::Object(base), None)?;
        return Ok(None);
    }
    c.length = 1;
    c.receiver = Value::Object(base);
    reflect::tag(c)
}

const LENGTH: usize = 0;
const CONVERT_LENGTH: usize = 1;
const SEPARATOR: usize = 2;
const READ: usize = 3;
const CONVERT: usize = 4;
const LOOKUP: usize = 5;
const CALLED: usize = 6;
const STRINGIFY: usize = 7;
const EMPTY: Slot = Value::String(PayloadKey::Empty);

fn method(c: &mut Invocation<'_>, receiver: Slot, name: &str) -> Result<Option<Handle>, Failure> {
    let base = match receiver {
        Value::Object(h) => h,
        Value::String(_) => c.heap.realm().ok_or(UNKNOWN)?.string,
        v => standard::scalar_prototype(c.heap, ruvex_heap::Scalar::from_value(v).ok_or(TYPE)?)?,
    };
    let Some(field) = c.receiver_field(base, receiver, name)? else {
        return Ok(None);
    };
    if let Some(Value::Object(f)) = field
        && c.heap.is_callable(f)?
    {
        return Ok(Some(f));
    }
    Err(TYPE)
}

pub(super) fn object_locale(c: &mut Invocation<'_>) -> Step {
    if let Some(f) = method(c, c.receiver, "toString")? {
        c.forward_list(f, c.receiver, None)?;
    }
    Ok(None)
}

pub(super) fn join(c: &mut Invocation<'_>, separator: Slot, locale: bool) -> Step {
    match c.cursor {
        LENGTH => {
            let base = receiver(c)?;
            let Some(length) = c.read_from(Value::Object(base), None)? else {
                return Ok(None);
            };
            c.saved = Some(length);
            c.cursor = CONVERT_LENGTH;
        }
        CONVERT_LENGTH => {
            let Some(n) = c.number_step(c.saved.ok_or(StorageError::Kind)?)? else {
                return Ok(None);
            };
            c.length = (n as u64).min((1 << 53) - 1);
            c.saved = None;
            c.phase = 0;
            c.cursor = SEPARATOR;
        }
        SEPARATOR => {
            let sep = if matches!(separator, Value::Undefined) {
                let mut comma = c.heap.buffer(1)?;
                comma.push(u16::from(b','));
                comma
            } else {
                let Some(units) = c.key_step(separator)? else {
                    return Ok(None);
                };
                units
            };
            let owner = c.output.ok_or(StorageError::Kind)?;
            // Only an enclosing traversal counts. Alias reuse after a return
            // or a caught throw must start another independent traversal.
            if c.length == 0 || c.building_text(owner) {
                return Ok(Some(EMPTY));
            }
            c.output = Some(c.heap.start_sequence(owner, sep)?);
            c.phase = 0;
            c.cursor = READ;
        }
        READ => {
            let key = c.output.ok_or(StorageError::Kind)?;
            let (base, index) = c.heap.sequence_position(key).ok_or(StorageError::Kind)?;
            if index == c.length {
                return Ok(Some(Value::String(PayloadKey::Dynamic(
                    c.heap.finish_sequence(key)?,
                ))));
            }
            let Some(value) = c.read_from(Value::Object(base), Some(index))? else {
                return Ok(None);
            };
            c.saved = Some(value);
            c.cursor = if locale && !matches!(value, Value::Undefined | Value::Null) {
                LOOKUP
            } else {
                CONVERT
            };
        }
        LOOKUP => {
            let value = c.saved.ok_or(StorageError::Kind)?;
            if let Some(f) = method(c, value, "toLocaleString")? {
                c.cursor = CALLED;
                // ECMA-402 passes both arguments, including omitted values.
                // The base language calls each element with no arguments.
                #[cfg(feature = "intl")]
                if c.locale_provider.is_some() {
                    c.call_two(f, value, [c.argument(0)?, c.argument(1)?]);
                    return Ok(None);
                }
                c.call_zero(f, value);
            }
        }
        CALLED => {
            c.saved = Some(c.callback_result()?);
            c.cursor = STRINGIFY;
        }
        CONVERT | STRINGIFY => {
            let value = c.saved.ok_or(StorageError::Kind)?;
            let part = if c.cursor == CONVERT && matches!(value, Value::Undefined | Value::Null) {
                alloc::vec::Vec::new()
            } else {
                let Some(units) = c.key_step(value)? else {
                    return Ok(None);
                };
                units
            };
            c.heap
                .push_segment(c.output.ok_or(StorageError::Kind)?, part)?;
            c.saved = None;
            c.phase = 0;
            c.cursor = READ;
        }
        _ => return Err(StorageError::Kind.into()),
    }
    Ok(None)
}
