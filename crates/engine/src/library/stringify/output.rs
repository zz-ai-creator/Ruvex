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

fn append(c: &mut Invocation<'_>, prefix: &[u16], value: &[u16]) -> Result<(), Failure> {
    Ok(c.heap
        .push_fragments(c.output.ok_or(StorageError::Kind)?, &[prefix, value])?)
}

// Reserve one decimal conversion per item, but let strings borrow all
// remaining scratch space. Only complete values advance the committed end.
const SCALAR_UNITS: usize = 32;

// The caller distinguishes omitted object properties from null array items.
// Uncommitted scratch bytes are discarded on overflow or observable lookup.
#[inline]
fn scalar(c: &Invocation<'_>, value: Slot, dst: &mut [u16]) -> Option<usize> {
    let bytes: &[u8] = match value {
        Value::String(_) => return standard::quote_json_into(c.string_units(value)?, dst),
        Value::Number(n) if n.is_finite() => {
            return Some(ruvex_value::Decimal::write_utf16(
                n,
                dst.get_mut(..SCALAR_UNITS)?.try_into().ok()?,
            ));
        }
        Value::Boolean(true) => b"true",
        Value::Boolean(false) => b"false",
        Value::Number(_) | Value::Null | Value::Undefined | Value::Symbol(_) => b"null",
        _ => return None,
    };
    for (unit, byte) in dst.get_mut(..bytes.len())?.iter_mut().zip(bytes) {
        *unit = u16::from(*byte);
    }
    Some(bytes.len())
}

const ARRAY_BATCH: usize = 16;

fn dense_prefix(
    c: &Invocation<'_>,
    holder: Handle,
    index: usize,
    count: usize,
    text: &mut [u16],
) -> (usize, usize) {
    let mut used = 0;
    let mut done = 0;
    {
        let Some(elements) = c.heap.dense_elements(holder, index..index + count) else {
            return (0, 0);
        };
        for value in elements {
            let Some(value) = value else { break };
            let start = used + usize::from(index + done != 0);
            let Some(len) = text.get_mut(start..).and_then(|dst| scalar(c, value, dst)) else {
                break;
            };
            if start != used {
                text[used] = 44;
            }
            used = start + len;
            done += 1;
        }
    }
    (used, done)
}

// The hook and ancestor checks have already run. Commit a child array
// only when the elements and the closing step all fit in this invocation.
pub(super) fn leaf_array(c: &mut Invocation<'_>, holder: Handle) -> Result<bool, Failure> {
    let Some(length) = c.heap.length(holder)? else {
        return Ok(false);
    };
    let count = length.value as usize;
    if count > ARRAY_BATCH || count >= c.private_allowance() {
        return Ok(false);
    }
    let mut text = [0u16; ARRAY_BATCH * (SCALAR_UNITS + 1) + 3];
    let comma = usize::from(slot(c, EMITTED)? == Value::Boolean(true));
    text[0] = 44;
    text[comma] = 91;
    let start = comma + 1;
    let end = text.len() - 1;
    let (used, done) = dense_prefix(c, holder, 0, count, &mut text[start..end]);
    if done != count {
        return Ok(false);
    }
    text[start + used] = 93;
    c.append_private_batch(&text[..=start + used], count + 1)?;
    Ok(true)
}

pub(super) fn array_run(
    c: &mut Invocation<'_>,
    holder: Handle,
    index: usize,
    size: usize,
) -> Result<usize, Failure> {
    let count = (size - index)
        .min(ARRAY_BATCH)
        .min(1 + c.private_allowance());
    let mut text = [0u16; ARRAY_BATCH * (SCALAR_UNITS + 1)];
    let (used, done) = dense_prefix(c, holder, index, count, &mut text);
    if done != 0 {
        c.append_private_batch(&text[..used], done - 1)?;
    }
    Ok(done)
}

pub(super) struct Prefix {
    data: [u16; 36],
    len: usize,
}

impl Prefix {
    fn units(&self) -> &[u16] {
        &self.data[..self.len]
    }
}

// Detach just the prefix before mutably borrowing the output sequence.
// QuoteJSONString handles longer names, escapes and surrogate code units.
pub(super) fn compact_prefix(name: &[u16], comma: bool) -> Option<Prefix> {
    if cfg!(feature = "disable-stringify-prefix")
        || name.len() > 32
        || name
            .iter()
            .any(|&u| matches!(u, 0..=31 | 34 | 92 | 0xd800..=0xdfff))
    {
        return None;
    }
    let mut data = [0u16; 36];
    data[0] = 44;
    let start = usize::from(comma);
    data[start] = 34;
    let end = start + 1 + name.len();
    data[start + 1..end].copy_from_slice(name);
    data[end..end + 2].copy_from_slice(&[34, 58]);
    Some(Prefix { data, len: end + 2 })
}

// Called only after hook lookup, conversion and the ancestor walk. A
// primitive-only array member needs no child frame. Keep all bytes private
// until the closing brace fits and the field and close steps can be paid.
pub(super) fn leaf_record(c: &mut Invocation<'_>, holder: Handle) -> Result<bool, Failure> {
    const MAX_FIELDS: usize = 8;
    let allowance = c.private_allowance().min(MAX_FIELDS + 1);
    const CAPACITY: usize = 256;
    let mut text = [0u16; CAPACITY];
    let comma = usize::from(slot(c, EMITTED)? == Value::Boolean(true));
    text[0] = 44;
    text[comma] = 123;
    let first = comma + 1;
    let mut used = first;
    for i in 0..allowance {
        let Some((name, data)) = c.heap.field(holder, i)? else {
            text[used] = 125;
            c.append_private_batch(&text[..=used], i + 1)?;
            return Ok(true);
        };
        if !data.attributes.enumerable {
            continue;
        }
        let ruvex_heap::Member::Value(value) = data.value else {
            return Ok(false);
        };
        if matches!(value, Value::Undefined | Value::Symbol(_)) {
            continue;
        }
        let Some(prefix) = compact_prefix(&name, used != first) else {
            return Ok(false);
        };
        let start = used + prefix.len;
        let Some(len) = text
            .get_mut(start..CAPACITY - 1)
            .and_then(|dst| scalar(c, value, dst))
        else {
            return Ok(false);
        };
        text[used..start].copy_from_slice(prefix.units());
        used = start + len;
    }
    Ok(false)
}

// Do not speculate past an observable field. A full buffer or a long
// value commits only complete fields, leaving the next one for a new step.
pub(super) fn record_run(c: &mut Invocation<'_>, holder: Handle, index: usize) -> Step {
    const BATCH: usize = 8;
    let mut text = [0u16; BATCH * (36 + SCALAR_UNITS)];
    let mut used = 0;
    let mut done = 0;
    let emitted = slot(c, EMITTED)? == Value::Boolean(true);
    let count = BATCH.min(1 + c.private_allowance());
    while done < count {
        let Some((name, data)) = c.heap.field(holder, index + done)? else {
            if done == 0 {
                return close(c, false);
            }
            break;
        };
        if data.attributes.enumerable {
            let ruvex_heap::Member::Value(value) = data.value else {
                break;
            };
            if matches!(value, Value::Object(_) | Value::BigInt { .. }) {
                break;
            }
            if !matches!(value, Value::Undefined | Value::Symbol(_)) {
                let Some(prefix) = compact_prefix(&name, emitted || used != 0) else {
                    break;
                };
                let start = used + prefix.len;
                let Some(len) = text.get_mut(start..).and_then(|dst| scalar(c, value, dst)) else {
                    if done == 0 {
                        let units = primitive(c, value)?.ok_or(StorageError::Kind)?;
                        append(c, prefix.units(), &units)?;
                        save(c, EMITTED, Value::Boolean(true))?;
                        save(c, INDEX, Value::Number((index + 1) as f64))?;
                        return Ok(None);
                    }
                    break;
                };
                text[used..start].copy_from_slice(prefix.units());
                used = start + len;
            }
        }
        done += 1;
    }
    if done == 0 {
        snapshot_remaining(c)?;
    } else {
        if used != 0 {
            c.append_private_batch(&text[..used], done - 1)?;
            save(c, EMITTED, Value::Boolean(true))?;
        } else {
            c.debit_private_chunks(done - 1);
        }
        save(c, INDEX, Value::Number((index + done) as f64))?;
    }
    Ok(None)
}

// A VM allocation retry repeats the current step. Publish its separator,
// indentation, key and value in one segment, only after all reservations.
fn segment(c: &mut Invocation<'_>, value: &[u16], close: bool) -> Result<(), Failure> {
    if !close && c.length == 0 {
        return append(c, &[], value);
    }
    let emitted = slot(c, EMITTED)? == Value::Boolean(true);
    let comma = !close && emitted;
    let gap = c.string_units(option(c, GAP)?).ok_or(StorageError::Kind)?;
    let indent = !gap.is_empty() && (!close || emitted);
    let named = !close && matches!(slot(c, KEYS)?, Value::Object(_));
    if !cfg!(feature = "disable-stringify-prefix") && gap.is_empty() {
        let start = usize::from(comma);
        if !named {
            return append(c, &[44][..start], value);
        }
        let name = c.string_units(slot(c, NAME)?).ok_or(StorageError::Kind)?;
        if let Some(prefix) = compact_prefix(name, comma) {
            return append(c, prefix.units(), value);
        }
    }
    let key = if named {
        Some(quote(c, slot(c, NAME)?)?)
    } else {
        None
    };
    if !comma && !indent && key.is_none() {
        return append(c, &[], value);
    }
    let depth = usize::try_from(c.length).map_err(|_| StorageError::Limit)?;
    let size = depth
        .checked_mul(if indent { gap.len() } else { 0 })
        .and_then(|n| n.checked_add(usize::from(indent) + usize::from(comma)))
        .and_then(|n| {
            n.checked_add(
                key.as_ref()
                    .map_or(0, |k| k.len() + 1 + usize::from(!gap.is_empty())),
            )
        })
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
        text.extend_from_slice(&k);
        text.push(u16::from(b':'));
        if !gap.is_empty() {
            text.push(u16::from(b' '));
        }
    }
    append(c, &text, value)
}

pub(super) fn token(c: &mut Invocation<'_>, ch: u8, close: bool) -> Result<(), Failure> {
    segment(c, &[u16::from(ch)], close)
}

pub(super) fn emit(c: &mut Invocation<'_>, units: Option<Vec<u16>>) -> Step {
    let units = match units {
        Some(text) => text,
        None if c.length == 0 => return Ok(Some(Value::Undefined)),
        None if slot(c, KEYS)? == Value::Undefined => c.property_key(Value::Null)?,
        None => return advance(c),
    };
    segment(c, &units, false)?;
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
