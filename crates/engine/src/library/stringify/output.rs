//! Emit only after a property has a representation. Array holes and
//! omitted object fields have different effects on separators.
use super::*;

fn quote(c: &Invocation<'_>, v: Slot) -> Result<Vec<u16>, Failure> {
    Ok(standard::quote_json(
        c.string_units(v).ok_or(StorageError::Kind)?,
        c.heap.available(),
    )?)
}
pub(super) fn primitive(c: &mut Invocation<'_>, v: Slot) -> Result<Option<Vec<u16>>, Failure> {
    Ok(Some(match v {
        Value::Undefined | Value::Symbol(_) => return Ok(None),
        Value::BigInt { .. } => return Err(TYPE),
        Value::String(_) => quote(c, v)?,
        Value::Number(n) if !n.is_finite() => c.property_key(Value::Null)?,
        _ => c.property_key(v)?,
    }))
}

fn append(c: &mut Invocation<'_>, text: Vec<u16>) -> Result<(), Failure> {
    Ok(c.heap
        .push_segment(c.output.ok_or(StorageError::Kind)?, text)?)
}

// A VM allocation retry repeats the current step. Publish its separator,
// indentation, key and value in one segment, only after all reservations.
fn segment(c: &mut Invocation<'_>, value: Vec<u16>, close: bool) -> Result<(), Failure> {
    if !close && c.length == 0 {
        return append(c, value);
    }
    let emitted = slot(c, EMITTED)? == Value::Boolean(true);
    let comma = !close && emitted;
    let gap = c.string_units(option(c, GAP)?).ok_or(StorageError::Kind)?;
    let indent = !gap.is_empty() && (!close || emitted);
    // Ordinary keys can be quoted directly in the final segment. Borrow
    // only until append; escaped keys still use the full UTF-16 encoder.
    let escaped;
    let mut plain = false;
    let key = if !close && matches!(slot(c, KEYS)?, Value::Object(_)) {
        let name = slot(c, NAME)?;
        let raw = c.string_units(name).ok_or(StorageError::Kind)?;
        if raw
            .iter()
            .all(|&u| u >= 32 && u != 34 && u != 92 && !(0xd800..=0xdfff).contains(&u))
        {
            plain = true;
            Some(raw)
        } else {
            escaped = quote(c, name)?;
            Some(escaped.as_slice())
        }
    } else {
        None
    };
    if !comma && !indent && key.is_none() {
        return append(c, value);
    }
    let depth = usize::try_from(c.length).map_err(|_| StorageError::Limit)?;
    let size = depth
        .checked_mul(if indent { gap.len() } else { 0 })
        .and_then(|n| n.checked_add(usize::from(indent) + usize::from(comma)))
        .and_then(|n| {
            n.checked_add(key.as_ref().map_or(0, |k| {
                k.len() + 2 * usize::from(plain) + 1 + usize::from(!gap.is_empty())
            }))
        })
        .and_then(|n| n.checked_add(value.len()))
        .ok_or(StorageError::Limit)?;
    let mut text = c.heap.buffer(size)?;
    if comma {
        text.push(u16::from(b','));
    }
    if indent {
        text.push(u16::from(b'\n'));
        for _ in 0..depth {
            text.extend_from_slice(gap)
        }
    }
    if let Some(k) = key {
        if plain {
            text.push(34)
        }
        text.extend_from_slice(k);
        if plain {
            text.push(34)
        }
        text.push(u16::from(b':'));
        if !gap.is_empty() {
            text.push(u16::from(b' '));
        }
    }
    text.extend_from_slice(&value);
    append(c, text)
}

pub(super) fn token(c: &mut Invocation<'_>, ch: u8, close: bool) -> Result<(), Failure> {
    let mut v = c.heap.buffer(1)?;
    v.push(u16::from(ch));
    segment(c, v, close)
}

pub(super) fn emit(c: &mut Invocation<'_>, units: Option<Vec<u16>>) -> Step {
    let units = match units {
        Some(text) => text,
        None if c.length == 0 => return Ok(Some(Value::Undefined)),
        None if slot(c, KEYS)? == Value::Undefined => c.property_key(Value::Null)?,
        None => return advance(c),
    };
    segment(c, units, false)?;
    if c.length != 0 {
        save(c, EMITTED, Value::Boolean(true))?;
    }
    advance(c)
}

pub(super) fn advance(c: &mut Invocation<'_>) -> Step {
    if c.length == 0 {
        let h = c
            .heap
            .finish_sequence(c.output.ok_or(StorageError::Kind)?)?;
        return Ok(Some(Value::String(PayloadKey::Dynamic(h))));
    }
    save(c, ITEM, Value::Undefined)?;
    c.cursor = NEXT;
    Ok(None)
}
