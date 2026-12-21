//! Numeric element movement. Commit each observable conversion once and
//! reacquire both byte ranges for every bounded transfer.
use super::*;

// Phases 0..=5 belong to ToPrimitive. No guest code can run between
// transfer chunks. Their only live source is the rooted view in output.
const FORWARD: u8 = 6;
const BACKWARD: u8 = 7;
const SNAPSHOT: u8 = 8;
const CHUNK: usize = 4096;

// View lengths and relative element indices are checked at creation.
// Absolute offsets into the underlying buffer still use usize.
fn pair(a: usize, b: usize) -> u64 {
    debug_assert!(u32::try_from(a).is_ok() && u32::try_from(b).is_ok());
    ((a as u64) << 32) | b as u64
}
fn split(word: u64) -> (usize, usize) {
    ((word >> 32) as usize, word as u32 as usize)
}

fn begin(
    c: &mut Invocation<'_>,
    source: Handle,
    from: usize,
    to: usize,
    count: usize,
    result: Slot,
) -> Step {
    if count == 0 {
        return Ok(Some(result));
    }
    let target = object(c.receiver)?;
    let input = c.heap.element(source)?.ok_or(TYPE)?;
    let output = c.heap.element(target)?.ok_or(TYPE)?;
    let origin = c.heap.view_range(source)?.ok_or(TYPE)?.start + from * input.size();
    let destination = c.heap.view_range(target)?.ok_or(TYPE)?.start + to * output.size();
    let shared = c.heap.view_buffer(source)? == c.heap.view_buffer(target)?;
    let overlaps = shared
        && origin < destination + count * output.size()
        && destination < origin + count * input.size();
    // Differently sized elements can overlap in both directions. Capture
    // the source into a budgeted view before performing the first store.
    if overlaps && input != output {
        let (_, parent) = standard::binary_constructor(c.heap, ArrayBuffer)?;
        let (_, proto) = standard::binary_constructor(c.heap, Method::for_element(input))?;
        let buffer = c.heap.byte_buffer(parent, count * input.size(), None)?;
        c.output = Some(c.heap.indexed_view(proto, buffer, 0, None, input)?);
        c.saved = Some(Value::Object(source));
        c.cursor = 0;
        c.length = pair(count, to);
        c.phase = SNAPSHOT;
        return capture(c);
    }
    let reverse = overlaps && destination > origin;
    c.output = Some(source);
    c.cursor = count;
    c.phase = if reverse { BACKWARD } else { FORWARD };
    c.length = pair(from, to);
    c.saved = None;
    transfer(c, result)
}

fn capture(c: &mut Invocation<'_>) -> Step {
    let Some(Value::Object(source)) = c.saved else {
        return Err(StorageError::Kind.into());
    };
    let snapshot = c.output.ok_or(StorageError::Kind)?;
    let (count, to) = split(c.length);
    let input = c.heap.element(source)?.ok_or(TYPE)?;
    let n = (count - c.cursor).min(CHUNK / input.size());
    copy_elements(c.heap, source, snapshot, c.cursor, c.cursor, n)?;
    c.cursor += n;
    if c.cursor == count {
        c.phase = FORWARD;
        c.length = pair(0, to);
        c.saved = None;
    }
    Ok(None)
}

pub(super) fn copy_elements(
    heap: &mut Heap,
    source: Handle,
    target: Handle,
    from: usize,
    to: usize,
    count: usize,
) -> Result<(), Failure> {
    if !heap.copy_elements(source, target, from, to, count)? {
        return Err(TYPE);
    }
    Ok(())
}

fn transfer(c: &mut Invocation<'_>, result: Slot) -> Step {
    let source = c.output.ok_or(StorageError::Kind)?;
    let target = object(c.receiver)?;
    let (from, to) = split(c.length);
    let width = c
        .heap
        .element(target)?
        .ok_or(TYPE)?
        .size()
        .max(c.heap.element(source)?.ok_or(TYPE)?.size());
    let n = c.cursor.min(CHUNK / width);
    let rest = c.cursor - n;
    let shift = if c.phase == BACKWARD { rest } else { 0 };
    copy_elements(c.heap, source, target, from + shift, to + shift, n)?;
    if rest == 0 {
        return Ok(Some(result));
    }
    if c.phase == FORWARD {
        c.length = pair(from + n, to + n);
    }
    c.cursor = rest;
    Ok(None)
}

// Both methods snapshot the receiver length, convert the first argument
// and then read the start/end operands in order.
pub(super) fn range(c: &mut Invocation<'_>, first: Slot, fill: bool) -> Step {
    if c.phase >= FORWARD {
        if fill {
            return fill_chunk(c);
        }
        return transfer(c, c.receiver);
    }
    let target = object(c.receiver)?;
    if c.cursor == 0 {
        if !c.heap.is_indexed(target)? {
            return Err(TYPE);
        }
        c.length = c.heap.element_count(target)?.ok_or(TYPE)? as u64;
        c.cursor = 1;
    }
    let (start, len) = split(c.length);
    if c.cursor == 1 {
        let val = if fill {
            c.element_step(c.heap.element(target)?.ok_or(TYPE)?, first)?
        } else {
            c.number_step(first)?
                .map(|n| Value::Number(relative(n, len) as f64))
        };
        let Some(to) = val else { return Ok(None) };
        c.saved = Some(to);
        c.phase = 0;
        c.cursor = 2;
        return Ok(None);
    }
    if c.cursor == 2 {
        let Some(from) = c.number_step(c.argument(1)?)? else {
            return Ok(None);
        };
        c.length = pair(relative(from, len), len);
        c.phase = 0;
        c.cursor = 3;
        return Ok(None);
    }
    let end = match c.argument(2)? {
        Value::Undefined => len,
        v => {
            let Some(n) = c.number_step(v)? else {
                return Ok(None);
            };
            relative(n, len)
        }
    };
    if fill {
        // Even an empty interval must revalidate after the conversions.
        let now = c.heap.element_count(target)?.ok_or(TYPE)?;
        c.length = pair(start, end.min(now));
        c.phase = FORWARD;
        return fill_chunk(c);
    }
    let Some(Value::Number(to)) = c.saved else {
        return Err(StorageError::Kind.into());
    };
    let to = to as usize;
    let count = end.saturating_sub(start).min(len - to);
    // A no-op skips the second bounds check even if a conversion detached
    // the buffer. Growth cannot extend the originally requested interval.
    if count == 0 {
        return Ok(Some(c.receiver));
    }
    let now = c.heap.element_count(target)?.ok_or(TYPE)?;
    let n = count.min(now.saturating_sub(start.max(to)));
    begin(c, target, start, to, n, c.receiver)
}

// The element loop boxes the source once. A length getter and each value
// getter may suspend before their own conversion can run.
pub(super) fn set(c: &mut Invocation<'_>, first: Slot) -> Step {
    if c.phase == SNAPSHOT {
        return capture(c);
    }
    if c.phase >= FORWARD {
        return transfer(c, Value::Undefined);
    }
    let target = object(c.receiver)?;
    if c.output.is_none() {
        if !c.heap.is_indexed(target)? {
            return Err(TYPE);
        }
        let Some(n) = c.number_step(c.argument(1)?)? else {
            return Ok(None);
        };
        if n <= -1. {
            return Err(RANGE);
        }
        let offset = n as usize;
        let len = c.heap.element_count(target)?.ok_or(TYPE)?;
        if let Value::Object(h) = first
            && c.heap.is_indexed(h)?
        {
            let count = c.heap.element_count(h)?.ok_or(TYPE)?;
            if count > len.checked_sub(offset).ok_or(RANGE)? {
                return Err(RANGE);
            }
            if c.heap.element(h)?.ok_or(TYPE)?.bigint()
                != c.heap.element(target)?.ok_or(TYPE)?.bigint()
            {
                return Err(TYPE);
            }
            return begin(c, h, 0, offset, count, Value::Undefined);
        }
        let src = match first {
            Value::Null | Value::Undefined => return Err(TYPE),
            Value::Object(h) => h,
            _ => {
                let Some(Value::Object(h)) = wrappers::wrap(c, first)? else {
                    return Err(StorageError::Kind.into());
                };
                h
            }
        };
        c.output = Some(src);
        // An excessive positive offset is reported only after LengthOfArrayLike.
        // Retain the failed bounds relation even for offsets wider than u32.
        c.length = if offset > len {
            pair(1, 0)
        } else {
            pair(offset, len)
        };
        c.phase = 0;
        return Ok(None);
    }
    let source = c.output.ok_or(StorageError::Kind)?;
    let (offset, len) = split(c.length);
    if c.saved.is_none() {
        let index = c.cursor.checked_sub(1).map(|i| i as u64);
        let Some(v) = c.read_from(Value::Object(source), index)? else {
            return Ok(None);
        };
        c.saved = Some(v);
    }
    let value = c.saved.ok_or(StorageError::Kind)?;
    let resolved = if c.cursor == 0 {
        c.number_step(value)?.map(Value::Number)
    } else {
        c.element_step(c.heap.element(target)?.ok_or(TYPE)?, value)?
    };
    let Some(number) = resolved else {
        return Ok(None);
    };
    c.saved = None;
    c.phase = 0;
    if c.cursor == 0 {
        let Value::Number(number) = number else {
            return Err(StorageError::Kind.into());
        };
        let count = (number as u64).min((1 << 53) - 1);
        if count > len.checked_sub(offset).ok_or(RANGE)? as u64 {
            return Err(RANGE);
        }
        if count == 0 {
            return Ok(Some(Value::Undefined));
        }
        c.length = pair(offset, count as usize);
    } else {
        // A getter or ToNumber can detach or resize the target. Invalidated
        // stores are ignored but remaining gets and conversions still run.
        c.heap
            .write_indexed(target, (offset + (c.cursor - 1)) as u32, number)?;
        if c.cursor == len {
            return Ok(Some(Value::Undefined));
        }
    }
    c.cursor += 1;
    Ok(None)
}

fn fill_chunk(c: &mut Invocation<'_>) -> Step {
    let (start, end) = split(c.length);
    if start >= end {
        return Ok(Some(c.receiver));
    }
    let target = object(c.receiver)?;
    let kind = c.heap.element(target)?.ok_or(TYPE)?;
    let bits = kind.bits(c.saved.ok_or(StorageError::Kind)?)?.to_le_bytes();
    let size = kind.size();
    let view = c.heap.view_range(target)?.ok_or(TYPE)?;
    let buffer = c.heap.view_buffer(target)?.ok_or(TYPE)?;
    let stop = end.min(start.saturating_add(CHUNK / size));
    let range = view.start + start * size..view.start + stop * size;
    let dst = c
        .heap
        .buffer_bytes_mut(buffer)?
        .get_mut(range)
        .ok_or(TYPE)?;
    if size == 1 {
        dst.fill(bits[0])
    } else {
        for part in dst.chunks_exact_mut(size) {
            part.copy_from_slice(&bits[..size])
        }
    }
    c.length = pair(stop, end);
    Ok((stop == end).then_some(c.receiver))
}
