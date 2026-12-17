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
    let base = receiver(c)?;
    let Some(field) = c.descriptor_field(base, "join")? else {
        return Ok(None);
    };
    if let Some(Value::Object(method)) = field {
        if c.heap.is_callable(method)? {
            // Ignore every argument passed to toString. A replacement join
            // may return any JS value, including a non-string.
            c.forward_list(method, Value::Object(base), None)?;
            return Ok(None);
        }
    }
    c.receiver = Value::Object(base);
    reflect::tag(c)
}

const LENGTH: usize = 0;
const CONVERT_LENGTH: usize = 1;
const SEPARATOR: usize = 2;
const READ: usize = 3;
const CONVERT: usize = 4;
const EMPTY: Slot = Value::String(PayloadKey::Empty);

pub(super) fn join(c: &mut Invocation<'_>, separator: Slot) -> Step {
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
            c.cursor = CONVERT;
        }
        CONVERT => {
            let value = c.saved.ok_or(StorageError::Kind)?;
            let part = if matches!(value, Value::Undefined | Value::Null) {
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
