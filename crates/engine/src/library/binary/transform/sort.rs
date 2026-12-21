//! Stable bottom-up merge over private views. Snapshot before comparing.
//! Sorting never exposes either work area to a comparator.
use super::*;
const WIDTH: u8 = 4;
const LEFT: u8 = 5;
const RIGHT: u8 = 6;
const MIDDLE: u8 = 7;
const STOP: u8 = 8;
const TAKE: u8 = 9;
const PREPARE: u8 = 10;
const MERGE: u8 = 11;
const COMPARED: u8 = 12;
const NUMBER: u8 = 16;
const PUBLISH: u8 = 24;

fn pos(c: &Invocation<'_>, field: u8) -> Result<usize, Failure> {
    let Value::Number(n) = slot(c, field)? else {
        return Err(StorageError::Kind.into());
    };
    Ok(n as usize)
}
fn mark(c: &mut Invocation<'_>, field: u8, n: usize) -> Result<(), Failure> {
    save(c, field, Value::Number(n as f64))
}

fn ordered(a: Slot, b: Slot, kind: Element) -> Result<bool, Failure> {
    Ok(if let (Value::Number(a), Value::Number(b)) = (a, b) {
        if a.is_nan() || b.is_nan() {
            b.is_nan()
        } else if a == 0. && b == 0. {
            a.is_sign_negative() || b.is_sign_positive()
        } else {
            a <= b
        }
    } else {
        let a = kind.bits(a)?;
        let b = kind.bits(b)?;
        if kind == Element::BigInt64 {
            (a as i64) <= (b as i64)
        } else {
            a <= b
        }
    })
}

fn element(c: &Invocation<'_>, src: Handle, i: usize) -> Result<Slot, Failure> {
    c.heap.indexed_value(src, i as u32)?.ok_or(TYPE)
}

pub(super) fn step(
    c: &mut Invocation<'_>,
    h: Handle,
    kind: Element,
    compare: Slot,
    op: Method,
) -> Step {
    if c.phase == 0 {
        if compare != Value::Undefined
            && !matches!(compare,Value::Object(f) if c.heap.is_callable(f)?)
        {
            return Err(TYPE);
        }
        c.length = view_length(c.heap, h)? as u64;
        scratch::begin(c, h)?;
        let src = indexed::allocate(c, c.length, kind)?;
        save(c, DEST, Value::Object(src))?;
        if c.length > 1 {
            let work = indexed::allocate(c, c.length, kind)?;
            save(c, EXTRA, Value::Object(work))?;
        }
        mark(c, WIDTH, 1)?;
        c.phase = TAKE;
        return Ok(None);
    }
    let n = c.length as usize;
    let src = object(slot(c, DEST)?)?;
    match c.phase {
        TAKE => {
            let count = (n - c.cursor).min(512);
            movement::copy_elements(c.heap, h, src, c.cursor, c.cursor, count)?;
            c.cursor += count;
            if c.cursor == n {
                c.cursor = 0;
                c.phase = PREPARE
            }
        }
        PREPARE => {
            let width = pos(c, WIDTH)?;
            if width >= n {
                if op == TypedToSorted {
                    return Ok(Some(Value::Object(src)));
                }
                c.phase = PUBLISH;
            } else if c.cursor == n {
                let other = slot(c, EXTRA)?;
                save(c, DEST, other)?;
                save(c, EXTRA, Value::Object(src))?;
                mark(c, WIDTH, width.saturating_mul(2))?;
                c.cursor = 0;
            } else {
                let middle = n.min(c.cursor.saturating_add(width));
                mark(c, LEFT, c.cursor)?;
                mark(c, MIDDLE, middle)?;
                mark(c, RIGHT, middle)?;
                mark(c, STOP, n.min(middle.saturating_add(width)))?;
                c.phase = MERGE;
            }
        }
        PUBLISH => {
            let end = n.min(c.cursor.saturating_add(512));
            for i in c.cursor..end {
                let item = element(c, src, i)?;
                c.heap.write_indexed(h, i as u32, item)?;
            }
            c.cursor = end;
            if end == n {
                return Ok(Some(c.receiver));
            }
        }
        COMPARED => {
            let result = c.callback_result()?;
            save(c, ITEM, result)?;
            c.phase = NUMBER;
        }
        _ => {
            let dest = object(slot(c, EXTRA)?)?;
            let l = pos(c, LEFT)?;
            let r = pos(c, RIGHT)?;
            let stop = pos(c, STOP)?;
            let left = if c.phase >= NUMBER {
                c.phase -= NUMBER;
                let Some(num) = c.number_step(slot(c, ITEM)?)? else {
                    c.phase += NUMBER;
                    return Ok(None);
                };
                num.is_nan() || num <= 0.
            } else if l == pos(c, MIDDLE)? {
                false
            } else if r == stop {
                true
            } else {
                let a = element(c, src, l)?;
                let b = element(c, src, r)?;
                if let Value::Object(callback) = compare {
                    c.call_two(callback, Value::Undefined, [a, b]);
                    c.phase = COMPARED;
                    return Ok(None);
                }
                ordered(a, b, kind)?
            };
            let (field, index) = if left { (LEFT, l) } else { (RIGHT, r) };
            let v = element(c, src, index)?;
            c.heap.write_indexed(dest, c.cursor as u32, v)?;
            mark(c, field, index + 1)?;
            c.cursor += 1;
            c.phase = if c.cursor == stop { PREPARE } else { MERGE };
        }
    }
    Ok(None)
}
