//! Search uses a captured length and a live property lookup. Distances
//! are exact safe integers even on hosts with 32-bit native addresses.
use super::*;
use ruvex_heap::Handle;

const LENGTH: u8 = 0;
const CONVERT_LENGTH: u8 = 1;
const OFFSET: u8 = 2;
const PROBE: u8 = 3;
const MAX_LENGTH: u64 = (1 << 53) - 1;

fn missing(op: Method) -> Step {
    Ok(Some(match op {
        ArrayAt => Value::Undefined,
        ArrayIncludes => Value::Boolean(false),
        _ => Value::Number(-1.),
    }))
}

fn same(c: &Invocation<'_>, op: Method, a: Slot, b: Slot) -> bool {
    if let (Value::Number(x), Value::Number(y)) = (a, b) {
        x == y || (op == ArrayIncludes && x.is_nan() && y.is_nan())
    } else {
        c.same(a, b)
    }
}

fn offset(c: &mut Invocation<'_>, op: Method, first: Slot) -> Step {
    let len = c.length as i64;
    let n = if op == ArrayLastIndexOf && c.count < 2 {
        len - 1
    } else {
        let arg = if op == ArrayAt { first } else { c.argument(1)? };
        let Some(n) = c.number_step(arg)? else {
            return Ok(None);
        };
        // Saturation places either infinity beyond the safe-integer range.
        // The cast truncates finite fractions and maps NaN to zero.
        n as i64
    };
    let relative = if n < 0 { len + n } else { n };
    let position = match op {
        ArrayLastIndexOf => relative.min(len - 1),
        ArrayAt => relative,
        _ => relative.max(0),
    };
    if !(0..len).contains(&position) {
        return missing(op);
    }
    let distance = if op == ArrayLastIndexOf {
        len - 1 - position
    } else {
        position
    };
    c.saved = Some(Value::Number(distance as f64));
    c.phase = PROBE;
    Ok(None)
}

fn probe(c: &mut Invocation<'_>, op: Method, owner: Handle, first: Slot) -> Step {
    let Some(Value::Number(distance)) = c.saved else {
        return Err(StorageError::Kind.into());
    };
    let distance = distance as u64;
    let reverse = op == ArrayLastIndexOf;
    let position = if reverse {
        c.length - 1 - distance
    } else {
        distance
    };
    let field = if matches!(op, ArrayAt | ArrayIncludes) {
        c.element_field(owner, position)?
    } else {
        c.present_field(owner, position)?
    };
    let Some(field) = field else {
        return Ok(None);
    };
    if op == ArrayAt {
        return Ok(Some(field.unwrap_or(Value::Undefined)));
    }
    if (field.is_some() || op == ArrayIncludes)
        && same(c, op, first, field.unwrap_or(Value::Undefined))
    {
        return Ok(Some(if op == ArrayIncludes {
            Value::Boolean(true)
        } else {
            Value::Number(position as f64)
        }));
    }
    // With no observable getter in a gap, every missing position has the
    // same outcome. Includes(undefined) already returned at the first hole.
    let mut next = match field {
        Some(_) => distance + 1,
        None if reverse => before_hole(c, owner, position)?,
        None => after_hole(c, owner, distance)?,
    };
    // The first lookup consumes any pending getter reply. Batch only cheap
    // comparisons of own data, never crossing an observable property read.
    if field.is_some() && next < c.length {
        // Bound the extra payload examined in one dispatch. Long strings and
        // big integers may still skip unrelated types without conversion.
        let slow_payload = match first {
            Value::String(_) => c.string_length(first).is_none_or(|len| len > 16),
            Value::BigInt { .. } => true,
            _ => false,
        };
        let stop = (distance + 32).min(c.length);
        let range = if reverse {
            c.length - stop..c.length - next
        } else {
            next..stop
        };
        if let (Ok(lo), Ok(hi)) = (usize::try_from(range.start), usize::try_from(range.end))
            && let Some(mut values) = c.heap.dense_elements(owner, lo..hi)
        {
            while let Some(Some(value)) = if reverse {
                values.next_back()
            } else {
                values.next()
            } {
                if slow_payload
                    && core::mem::discriminant(&first) == core::mem::discriminant(&value)
                {
                    break;
                }
                if same(c, op, first, value) {
                    let i = if reverse { c.length - 1 - next } else { next };
                    return Ok(Some(if op == ArrayIncludes {
                        Value::Boolean(true)
                    } else {
                        Value::Number(i as f64)
                    }));
                }
                next += 1;
            }
        }
    }
    if next >= c.length {
        return missing(op);
    }
    c.saved = Some(Value::Number(next as f64));
    Ok(None)
}

pub(in crate::library) fn search(c: &mut Invocation<'_>, op: Method, first: Slot) -> Step {
    let owner = array_text::receiver(c)?;
    match c.phase {
        LENGTH => {
            let Some(len) = c.read_from(Value::Object(owner), None)? else {
                return Ok(None);
            };
            c.saved = Some(len);
            c.phase = CONVERT_LENGTH;
            Ok(None)
        }
        CONVERT_LENGTH => {
            let Some(n) = c.number_step(c.saved.ok_or(StorageError::Kind)?)? else {
                return Ok(None);
            };
            c.length = (n as u64).min(MAX_LENGTH);
            if c.length == 0 && op != ArrayAt {
                return missing(op);
            }
            c.saved = None;
            c.phase = OFFSET;
            Ok(None)
        }
        OFFSET => offset(c, op, first),
        PROBE => probe(c, op, owner, first),
        _ => Err(StorageError::Kind.into()),
    }
}
