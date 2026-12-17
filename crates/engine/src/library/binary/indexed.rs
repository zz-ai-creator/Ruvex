//! Byte elements with live bounds. Save observable conversions across
//! calls and keep temporary lists inside the traced heap.
use super::*;

fn allocate(c: &mut Invocation<'_>, length: u64) -> Result<Handle, Failure> {
    let len = size(length)?;
    if len > c.heap.byte_block_limit() || length > u64::from(u32::MAX) {
        return Err(RANGE);
    }
    let (_, proto) = standard::binary_constructor(c.heap, Uint8Array)?;
    let (_, parent) = standard::binary_constructor(c.heap, ArrayBuffer)?;
    let b = c.heap.byte_buffer(parent, len, None)?;
    Ok(c.heap.indexed_bytes(proto, b, 0, None)?)
}

pub(super) fn construct(c: &mut Invocation<'_>, first: Slot) -> Step {
    let Value::Object(h) = first else {
        let Some(n) = index(c, first)? else {
            return Ok(None);
        };
        return Ok(Some(Value::Object(allocate(c, n)?)));
    };
    if c.heap.block(h)?.is_some() {
        return with_buffer(c, h);
    }
    if let Some(n) = c.heap.indexed_length(h)? {
        let range = c.heap.view_range(h)?.ok_or(TYPE)?;
        let src = c.heap.view_buffer(h)?.ok_or(TYPE)?;
        let out = allocate(c, n.into())?;
        let dst = c.heap.view_buffer(out)?.ok_or(TYPE)?;
        c.heap.copy_buffer(src, range.start, dst, range.len())?;
        return Ok(Some(Value::Object(out)));
    }
    if c.heap.length(h)?.is_some() {
        return with_array(c, h);
    }
    with_like(c, h)
}

fn with_buffer(c: &mut Invocation<'_>, h: Handle) -> Step {
    if c.cursor == 0 {
        let Some(n) = index(c, c.argument(1)?)? else {
            return Ok(None);
        };
        c.length = n;
        c.cursor = 1;
        c.phase = 0;
        return Ok(None);
    }
    let length = c.argument(2)?;
    let count = if matches!(length, Value::Undefined) {
        None
    } else {
        let Some(n) = index(c, length)? else {
            return Ok(None);
        };
        Some(n)
    };
    let len = attached(c.heap, h)?;
    let offset = size(c.length)?;
    let count = count.map(size).transpose()?;
    let free = len.checked_sub(offset).ok_or(RANGE)?;
    if count.is_some_and(|n| n > free) {
        return Err(RANGE);
    }
    let (_, proto) = standard::binary_constructor(c.heap, Uint8Array)?;
    Ok(Some(Value::Object(
        c.heap.indexed_bytes(proto, h, offset, count)?,
    )))
}

// Default array iteration obtains the entire list before ToNumber runs.
// Getters can change length between visits.
fn with_array(c: &mut Invocation<'_>, h: Handle) -> Step {
    if c.output.is_none() {
        c.output = Some(c.heap.array()?);
    }
    let out = c.output.ok_or(StorageError::Kind)?;
    let Some(Value::Object(list)) = c.saved else {
        if c.phase == 1 || c.cursor < c.heap.length(h)?.ok_or(TYPE)?.value as usize {
            let Some(v) = c.read_from(Value::Object(h), Some(c.cursor as u64))? else {
                // The element is already selected. Even a getter that
                // truncates the source must still supply the next value.
                c.phase = 1;
                return Ok(None);
            };
            c.phase = 0;
            standard::append(c.heap, out, v)?;
            c.cursor += 1;
        } else {
            c.saved = Some(Value::Object(out));
            c.length = c.cursor as u64;
            c.output = Some(allocate(c, c.length)?);
            c.cursor = 0;
        }
        return Ok(None);
    };
    if c.cursor as u64 == c.length {
        return Ok(Some(Value::Object(out)));
    }
    let (_, item) = c.heap.field(list, c.cursor)?.ok_or(StorageError::Kind)?;
    let ruvex_heap::Member::Value(v) = item.value else {
        return Err(StorageError::Kind.into());
    };
    let Some(n) = c.number_step(v)? else {
        return Ok(None);
    };
    c.heap.write_indexed_number(out, c.cursor as u32, n)?;
    c.cursor += 1;
    c.phase = 0;
    Ok(None)
}

fn with_like(c: &mut Invocation<'_>, h: Handle) -> Step {
    if let Some(out) = c.output {
        if c.cursor as u64 == c.length {
            return Ok(Some(Value::Object(out)));
        }
        if c.saved.is_none() {
            let Some(v) = c.read_from(Value::Object(h), Some(c.cursor as u64))? else {
                return Ok(None);
            };
            c.saved = Some(v);
        }
        let Some(n) = c.number_step(c.saved.ok_or(StorageError::Kind)?)? else {
            return Ok(None);
        };
        c.heap.write_indexed_number(out, c.cursor as u32, n)?;
        c.saved = None;
        c.cursor += 1;
    } else {
        if c.saved.is_none() {
            let Some(v) = c.read_from(Value::Object(h), None)? else {
                return Ok(None);
            };
            c.saved = Some(v);
        }
        let Some(n) = c.number_step(c.saved.ok_or(StorageError::Kind)?)? else {
            return Ok(None);
        };
        c.length = (n as u64).min((1 << 53) - 1);
        c.saved = None;
        c.output = Some(allocate(c, c.length)?);
    }
    c.phase = 0;
    Ok(None)
}

pub(super) fn subarray(c: &mut Invocation<'_>, first: Slot) -> Step {
    let h = object(c.receiver)?;
    let (base, tracks) = c.heap.indexed_layout(h)?.ok_or(TYPE)?;
    let end = c.argument(1)?;
    if c.cursor == 0 {
        c.length = u64::from(c.heap.indexed_length(h)?.ok_or(TYPE)?);
        c.cursor = 1;
    }
    if c.cursor == 1 {
        let Some(n) = c.number_step(first)? else {
            return Ok(None);
        };
        let start = relative(n, c.length as usize);
        c.saved = Some(Value::Number(start as f64));
        c.cursor = 2;
        c.phase = 0;
        return Ok(None);
    }
    let Some(Value::Number(start)) = c.saved else {
        return Err(StorageError::Kind.into());
    };
    let start = start as usize;
    let auto = tracks && matches!(end, Value::Undefined);
    if c.cursor == 2 {
        let len = c.length as usize;
        let last = if matches!(end, Value::Undefined) {
            len
        } else {
            let Some(n) = c.number_step(end)? else {
                return Ok(None);
            };
            relative(n, len)
        };
        c.length = last.saturating_sub(start) as u64;
        c.cursor = 3;
        c.phase = 0;
        return Ok(None);
    }
    let Some(ctor) = c.descriptor_field(h, "constructor")? else {
        return Ok(None);
    };
    let (original, proto) = standard::binary_constructor(c.heap, Uint8Array)?;
    match ctor {
        None | Some(Value::Undefined) => {}
        Some(Value::Object(v)) if v == original => {}
        Some(Value::Object(v)) if c.heap.is_callable(v)? => return Err(UNKNOWN),
        Some(Value::Object(_)) => {}
        _ => return Err(TYPE),
    }
    let buffer = c.heap.view_buffer(h)?.ok_or(TYPE)?;
    let offset = base.checked_add(start).ok_or(RANGE)?;
    let remaining = attached(c.heap, buffer)?.checked_sub(offset).ok_or(RANGE)?;
    let len = (!auto).then_some(c.length as usize);
    if len.is_some_and(|n| n > remaining) {
        return Err(RANGE);
    }
    Ok(Some(Value::Object(
        c.heap.indexed_bytes(proto, buffer, offset, len)?,
    )))
}

pub(super) fn search(c: &mut Invocation<'_>, first: Slot, reverse: bool) -> Step {
    let h = object(c.receiver)?;
    if c.saved.is_none() {
        if !c.heap.is_indexed(h)? {
            return Err(TYPE);
        }
        c.length = c.heap.view_range(h)?.ok_or(TYPE)?.len() as u64;
        if c.length == 0 {
            return Ok(Some(Value::Number(-1.)));
        }
        c.saved = Some(Value::Boolean(false));
    }
    let n = c.length as usize;
    if c.saved == Some(Value::Boolean(false)) {
        let begin = if reverse && c.count < 2 {
            n as f64
        } else {
            let Some(v) = c.number_step(c.argument(1)?)? else {
                return Ok(None);
            };
            v
        };
        c.cursor = if reverse {
            // One past the next element, so -0 can never be returned.
            if begin <= -1. {
                n.saturating_add(1).saturating_sub((-begin) as usize)
            } else {
                (begin as usize).saturating_add(1).min(n)
            }
        } else {
            relative(begin, n)
        };
        c.saved = Some(Value::Boolean(true));
    }
    let i = if reverse {
        if c.cursor == 0 {
            return Ok(Some(Value::Number(-1.)));
        }
        c.cursor -= 1;
        c.cursor
    } else {
        if c.cursor == n {
            return Ok(Some(Value::Number(-1.)));
        }
        c.cursor += 1;
        c.cursor - 1
    };
    if let Value::Number(wanted) = first
        && c.heap.indexed_number(h, i as u32)? == Some(wanted)
    {
        return Ok(Some(Value::Number(i as f64)));
    }
    Ok(None)
}
