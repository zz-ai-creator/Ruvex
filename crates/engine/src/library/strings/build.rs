//! String builders preflight the final size and allocate the output once.
use super::*;
use ruvex_heap::Member;

const MAX_LENGTH: u64 = (1u64 << 53) - 1;
const RANGE: Failure = Failure::Thrown(Exception::RangeError);

fn buffer(c: &Invocation<'_>, size: u64) -> Result<Vec<u16>, Failure> {
    if size > MAX_LENGTH {
        return Err(RANGE);
    }
    Ok(c.heap
        .buffer(usize::try_from(size).map_err(|_| StorageError::Limit)?)?)
}

/// Copy at most one partial unit sequence, then double the completed prefix.
fn fill_units(out: &mut Vec<u16>, pattern: &[u16], count: usize) {
    let base = out.len();
    out.extend_from_slice(&pattern[..pattern.len().min(count)]);
    while out.len() - base < count {
        let copied = out.len() - base;
        out.extend_from_within(base..base + copied.min(count - copied));
    }
}

pub(super) fn fill(c: &mut Invocation<'_>, value: Slot, method: Method) -> Step {
    let len = units(c, value)?.len() as u64;
    if c.length == 0 {
        let Some(n) = c.number_step(c.argument(0)?)? else {
            return Ok(None);
        };
        if method == Method::Repeat {
            if n <= -1. || n == f64::INFINITY {
                return Err(RANGE);
            }
            if len == 0 || n as u64 == 1 {
                return Ok(Some(value));
            }
            if n as u64 == 0 {
                return Ok(Some(Value::String(PayloadKey::Empty)));
            }
            let target = len.checked_mul(n as u64).ok_or(RANGE)?;
            let mut out = buffer(c, target)?;
            fill_units(&mut out, units(c, value)?, target as usize);
            return result(c, out);
        }
        c.length = (n as u64).min(MAX_LENGTH);
        if c.length <= len {
            return Ok(Some(value));
        }
        c.phase = 0;
    }
    let filler = c.argument(1)?;
    let pattern = if matches!(filler, Value::Undefined) {
        &[32u16][..]
    } else {
        let Some(v) = c.string_step(filler)? else {
            return Ok(None);
        };
        units(c, v)?
    };
    if pattern.is_empty() {
        return Ok(Some(value));
    }
    let mut out = buffer(c, c.length)?;
    let s = units(c, value)?;
    if method == Method::PadEnd {
        out.extend_from_slice(s);
    }
    fill_units(&mut out, pattern, (c.length - len) as usize);
    if method == Method::PadStart {
        out.extend_from_slice(s);
    }
    result(c, out)
}

// The receiver remains in saved. Each argument that may invoke guest code
// completes exactly once before the next one is touched.
pub(super) fn concat(c: &mut Invocation<'_>, value: Slot) -> Step {
    if c.count == 0 {
        return Ok(Some(value));
    }
    if c.cursor == 0 {
        c.length = units(c, value)?.len() as u64;
    }
    if c.cursor < c.count as usize {
        let Some(v) = c.string_step(c.argument(c.cursor as u32)?)? else {
            return Ok(None);
        };
        c.phase = 0;
        c.length = c
            .length
            .checked_add(units(c, v)?.len() as u64)
            .ok_or(RANGE)?;
        if c.length > MAX_LENGTH {
            return Err(RANGE);
        }
        if c.count == 1 {
            if units(c, v)?.is_empty() {
                return Ok(Some(value));
            }
            if units(c, value)?.is_empty() {
                return Ok(Some(v));
            }
            let mut out = buffer(c, c.length)?;
            out.extend_from_slice(units(c, value)?);
            out.extend_from_slice(units(c, v)?);
            return result(c, out);
        }
        let parts = match c.output {
            Some(h) => h,
            None => c.heap.array()?,
        };
        standard::append(c.heap, parts, v)?;
        c.output = Some(parts);
        c.cursor += 1;
        return Ok(None);
    }
    let parts = c.output.ok_or(StorageError::Kind)?;
    let mut out = buffer(c, c.length)?;
    out.extend_from_slice(units(c, value)?);
    for i in 0..c.cursor {
        out.extend_from_slice(units(c, part(c, parts, i)?)?);
    }
    result(c, out)
}

fn require_object(c: &mut Invocation<'_>, value: Slot) -> Result<ruvex_heap::Handle, Failure> {
    match value {
        Value::Object(h) if c.protected_global(h) => Err(UNKNOWN),
        Value::Object(h) => Ok(h),
        Value::Null | Value::Undefined => Err(TYPE),
        _ => {
            let Some(Value::Object(h)) = wrappers::wrap(c, value)? else {
                return Err(StorageError::Kind.into());
            };
            Ok(h)
        }
    }
}

pub(super) fn part(
    c: &Invocation<'_>,
    parts: ruvex_heap::Handle,
    i: usize,
) -> Result<Slot, Failure> {
    let (_, data) = c.heap.field(parts, i)?.ok_or(StorageError::Kind)?;
    let Member::Value(v) = data.value else {
        return Err(StorageError::Kind.into());
    };
    Ok(v)
}

// Capture the raw reference and its length once, then alternate literal
// reads and substitutions. The array is private. Index zero holds the
// source, and subsequent values are already converted string fragments.
pub(super) fn raw(c: &mut Invocation<'_>) -> Step {
    let Some(parts) = c.output else {
        let cooked = if let Some(Value::Object(h)) = c.saved {
            h
        } else {
            require_object(c, c.argument(0)?)?
        };
        c.saved = Some(Value::Object(cooked));
        let Some(field) = c.descriptor_field(cooked, "raw")? else {
            return Ok(None);
        };
        let literals = require_object(c, field.unwrap_or(Value::Undefined))?;
        let parts = c.heap.array()?;
        standard::append(c.heap, parts, Value::Object(literals))?;
        c.saved = None;
        c.output = Some(parts);
        return Ok(None);
    };
    let Value::Object(literals) = part(c, parts, 0)? else {
        return Err(StorageError::Kind.into());
    };
    if c.length == 0 {
        if c.saved.is_none() {
            let Some(field) = c.descriptor_field(literals, "length")? else {
                return Ok(None);
            };
            c.saved = Some(field.unwrap_or(Value::Undefined));
        }
        let Some(n) = c.number_step(c.saved.ok_or(StorageError::Kind)?)? else {
            return Ok(None);
        };
        let count = (n as u64).min(MAX_LENGTH);
        if count == 0 {
            return Ok(Some(Value::String(PayloadKey::Empty)));
        }
        c.length = count * 2 - 1;
        c.phase = 0;
        c.saved = None;
        return Ok(None);
    }
    if (c.cursor as u64) < c.length {
        let i = c.cursor / 2;
        if c.saved.is_none() {
            if c.cursor.is_multiple_of(2) {
                let Some(field) = c.property_field(literals, &standard::decimal(i)?)? else {
                    return Ok(None);
                };
                c.saved = Some(field.unwrap_or(Value::Undefined));
            } else if i + 1 < c.count as usize {
                c.saved = Some(c.argument((i + 1) as u32)?);
            } else {
                c.cursor += 1;
                return Ok(None);
            }
        }
        let Some(v) = c.string_step(c.saved.ok_or(StorageError::Kind)?)? else {
            return Ok(None);
        };
        standard::append(c.heap, parts, v)?;
        c.saved = None;
        c.phase = 0;
        c.cursor += 1;
        return Ok(None);
    }
    let end = c.heap.length(parts)?.ok_or(StorageError::Kind)?.value as usize;
    if end == 2 {
        return Ok(Some(part(c, parts, 1)?));
    }
    let mut size = 0u64;
    for i in 1..end {
        size = size
            .checked_add(units(c, part(c, parts, i)?)?.len() as u64)
            .ok_or(RANGE)?;
    }
    let mut out = buffer(c, size)?;
    for i in 1..end {
        out.extend_from_slice(units(c, part(c, parts, i)?)?);
    }
    result(c, out)
}

/// Annex B CreateHTML. Only ASCII quotation marks in the attribute are escaped.
pub(super) fn html(
    c: &mut Invocation<'_>,
    value: Slot,
    tag: &str,
    attribute: Option<&str>,
) -> Step {
    let attr = if let Some(name) = attribute {
        let Some(v) = c.string_step(c.argument(0)?)? else {
            return Ok(None);
        };
        Some((name, units(c, v)?))
    } else {
        None
    };
    let body = units(c, value)?;
    let mut size = body.len() as u64 + 2 * tag.len() as u64 + 5;
    if let Some((name, text)) = attr {
        let quotes = text.iter().filter(|&&u| u == 34).count() as u64;
        size += name.len() as u64 + 4 + text.len() as u64 + 5 * quotes;
    }
    let mut out = buffer(c, size)?;
    out.push(60);
    out.extend(tag.encode_utf16());
    if let Some((name, text)) = attr {
        out.push(32);
        out.extend(name.encode_utf16());
        out.extend([61, 34]);
        for &u in text {
            if u == 34 {
                out.extend("&quot;".encode_utf16());
            } else {
                out.push(u);
            }
        }
        out.push(34);
    }
    out.push(62);
    out.extend_from_slice(body);
    out.extend([60, 47]);
    out.extend(tag.encode_utf16());
    out.push(62);
    debug_assert_eq!(out.len() as u64, size);
    result(c, out)
}
