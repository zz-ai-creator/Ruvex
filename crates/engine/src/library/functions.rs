//! Ordinary calls through the Function prototype. A private dense list
//! separates observable argument collection from the eventual call.
use super::*;

pub(super) fn forward(c: &mut Invocation<'_>, this_arg: Slot, apply: bool) -> Step {
    let Value::Object(target) = c.receiver else {
        return Err(TYPE);
    };
    if !c.heap.is_callable(target)? {
        return Err(TYPE);
    }
    if !apply {
        c.forward_rest(target, this_arg);
        return Ok(None);
    }

    let source = c.argument(1)?;
    match source {
        Value::Null | Value::Undefined => {
            c.forward_list(target, this_arg, None)?;
            return Ok(None);
        }
        Value::Object(_) => {}
        _ => return Err(TYPE),
    }

    if c.output.is_none() {
        // A getter may return an object that itself requires two method
        // lookups. Keep the result live, and never read length twice.
        let length = if let Some(value) = c.saved {
            value
        } else {
            let Some(value) = c.read_from(source, None)? else {
                return Ok(None);
            };
            c.saved = Some(value);
            value
        };
        let Some(number) = c.number_step(length)? else {
            return Ok(None);
        };
        c.length = (number as u64).min((1u64 << 53) - 1);
        c.saved = None;
        if c.length == 0 {
            c.forward_list(target, this_arg, None)?;
        } else {
            c.output = Some(c.heap.array()?);
        }
        return Ok(None);
    }
    if (c.cursor as u64) < c.length {
        if c.cursor >= u32::MAX as usize {
            return Err(StorageError::Limit.into());
        }
        let Some(value) = c.read_from(source, Some(c.cursor as u64))? else {
            return Ok(None);
        };
        standard::append(c.heap, c.output.ok_or(StorageError::Kind)?, value)?;
        c.cursor += 1;
    } else {
        c.forward_list(target, this_arg, c.output)?;
    }
    Ok(None)
}

fn bound_length(value: Option<Slot>, count: u32) -> f64 {
    let Some(Value::Number(n)) = value else {
        return 0.;
    };
    if n.is_nan() || n <= 0. {
        return 0.;
    }
    let whole = if n < (1u64 << 53) as f64 {
        (n as u64) as f64
    } else {
        n
    };
    (whole - f64::from(count)).max(0.)
}

/// BoundFunctionCreate snapshots the prototype before reading length and
/// name. The private record is traced even when a getter runs guest code.
pub(super) fn bind(c: &mut Invocation<'_>, receiver: Slot) -> Step {
    use ruvex_heap::{LENGTH, PayloadKey};
    let Value::Object(target) = c.receiver else {
        return Err(TYPE);
    };
    if !c.heap.is_callable(target)? {
        return Err(TYPE);
    }
    let Some(wrapper) = c.output else {
        let (wrapper, record) = c.heap.begin_binding(target, receiver)?;
        c.output = Some(wrapper);
        c.saved = Some(Value::Object(record));
        c.cursor = 1;
        return Ok(None);
    };
    if c.cursor < c.count as usize {
        let Some(Value::Object(record)) = c.saved else {
            return Err(StorageError::Kind.into());
        };
        let value = c.argument(c.cursor as u32)?;
        standard::append(c.heap, record, value)?;
        c.cursor += 1;
        return Ok(None);
    }
    if c.phase == 0 {
        c.saved = None;
        c.phase = if c.heap.member(target, LENGTH)?.is_some() {
            1
        } else {
            2
        };
    }
    if c.phase == 1 {
        let Some(value) = c.descriptor_field(target, "length")? else {
            return Ok(None);
        };
        c.length = bound_length(value, c.count.saturating_sub(1)).to_bits();
        c.phase = 2;
        return Ok(None);
    }
    let Some(name) = c.descriptor_field(target, "name")? else {
        return Ok(None);
    };
    let units = name.and_then(|v| c.string_units(v)).unwrap_or_default();
    let mut text = c
        .heap
        .buffer(units.len().checked_add(6).ok_or(StorageError::Limit)?)?;
    text.extend("bound ".encode_utf16());
    text.extend_from_slice(units);
    let key = PayloadKey::Dynamic(c.heap.insert(text)?);
    c.heap
        .finish_binding(wrapper, f64::from_bits(c.length), key)?;
    Ok(Some(Value::Object(wrapper)))
}
