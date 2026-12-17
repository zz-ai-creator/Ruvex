//! Uint8 element movement. Commit each observable conversion once and
//! reacquire both byte ranges for every bounded transfer.
use super::*;

// Phases 0..=5 belong to ToPrimitive. No guest code can run between
// transfer chunks. Their only live source is the rooted view in output.
const FORWARD: u8 = 6;
const BACKWARD: u8 = 7;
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
    let origin = c.heap.view_range(source)?.ok_or(TYPE)?.start + from;
    let destination = c.heap.view_range(target)?.ok_or(TYPE)?.start + to;
    let reverse = c.heap.view_buffer(source)? == c.heap.view_buffer(target)?
        && destination > origin
        && destination - origin < count;
    c.output = Some(source);
    c.cursor = count;
    c.phase = if reverse { BACKWARD } else { FORWARD };
    c.length = pair(from, to);
    c.saved = None;
    transfer(c, result)
}

fn transfer(c: &mut Invocation<'_>, result: Slot) -> Step {
    let source = c.output.ok_or(StorageError::Kind)?;
    let target = object(c.receiver)?;
    let (from, to) = split(c.length);
    let n = c.cursor.min(CHUNK);
    let rest = c.cursor - n;
    let shift = if c.phase == BACKWARD { rest } else { 0 };
    let src = c.heap.view_buffer(source)?.ok_or(TYPE)?;
    let dst = c.heap.view_buffer(target)?.ok_or(TYPE)?;
    let a = c.heap.view_range(source)?.ok_or(TYPE)?;
    let b = c.heap.view_range(target)?.ok_or(TYPE)?;
    c.heap
        .copy_buffer_range(src, a.start + from + shift, dst, b.start + to + shift, n)?;
    if rest == 0 {
        return Ok(Some(result));
    }
    if c.phase == FORWARD {
        c.length = pair(from + n, to + n);
    }
    c.cursor = rest;
    Ok(None)
}

pub(super) fn copy_within(c: &mut Invocation<'_>, first: Slot) -> Step {
    if c.phase >= FORWARD {
        return transfer(c, c.receiver);
    }
    let target = object(c.receiver)?;
    if c.cursor == 0 {
        if !c.heap.is_indexed(target)? {
            return Err(TYPE);
        }
        c.length = c.heap.view_range(target)?.ok_or(TYPE)?.len() as u64;
        c.cursor = 1;
    }
    let (start, len) = split(c.length);
    if c.cursor == 1 {
        let Some(to) = c.number_step(first)? else {
            return Ok(None);
        };
        c.saved = Some(Value::Number(relative(to, len) as f64));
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
    let now = c.heap.view_range(target)?.ok_or(TYPE)?.len();
    let n = count.min(now.saturating_sub(start.max(to)));
    begin(c, target, start, to, n, c.receiver)
}

// The element loop boxes the source once. A length getter and each value
// getter may suspend before their own conversion can run.
pub(super) fn set(c: &mut Invocation<'_>, first: Slot) -> Step {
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
        let len = c.heap.view_range(target)?.ok_or(TYPE)?.len();
        if let Value::Object(h) = first
            && c.heap.is_indexed(h)?
        {
            let count = c.heap.view_range(h)?.ok_or(TYPE)?.len();
            if count > len.checked_sub(offset).ok_or(RANGE)? {
                return Err(RANGE);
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
    let Some(number) = c.number_step(c.saved.ok_or(StorageError::Kind)?)? else {
        return Ok(None);
    };
    c.saved = None;
    c.phase = 0;
    if c.cursor == 0 {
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
            .write_indexed_number(target, (offset + (c.cursor - 1)) as u32, number)?;
        if c.cursor == len {
            return Ok(Some(Value::Undefined));
        }
    }
    c.cursor += 1;
    Ok(None)
}
