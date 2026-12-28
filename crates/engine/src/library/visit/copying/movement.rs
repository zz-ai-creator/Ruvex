//! Mutating array methods share strict element assignment and deletion
//! with splice. None of them consults the species constructor.
use super::*;

const TARGET: u8 = 3;
const START_INDEX: u8 = 4;
const END_INDEX: u8 = 5;
const SHIFT_FIRST: u8 = 6;
const RANGE: u8 = 7;
const STORE: u8 = 8;
const CONTINUE: u8 = 9;
const LOWER: u8 = 10;
const UPPER: u8 = 11;
const CHANGE_LOW: u8 = 12;
const CHANGE_HIGH: u8 = 13;
const NEXT_PAIR: u8 = 14;
const BEFORE_HIGH: u8 = 15;

// Presence and value must remain distinct even for explicit undefined.
const LOW_PRESENT: u8 = 6;
const HIGH_PRESENT: u8 = 7;
const HIGH_VALUE: u8 = 8;

pub(in crate::library) fn mutate(c: &mut Invocation<'_>, op: Method) -> Step {
    let owner = array_text::receiver(c)?;
    c.receiver = Value::Object(owner);
    match c.phase {
        0 => {
            let Some(n) = c.read(None)? else {
                return Ok(None);
            };
            c.saved = Some(n);
            c.phase = CONVERT_LENGTH;
        }
        CONVERT_LENGTH => {
            let Some(n) = c.number_step(c.saved.ok_or(StorageError::Kind)?)? else {
                return Ok(None);
            };
            c.length = (n as u64).min(MAX);
            scratch::frame::begin(c, owner, HIGH_VALUE + 1)?;
            put(c, POSITION, 0)?;
            c.phase = match op {
                ArrayUnshift => {
                    let size = c.length + u64::from(c.count);
                    if size > MAX {
                        return Err(TYPE);
                    }
                    put(c, START, 0)?;
                    put(c, COUNT, 0)?;
                    put(c, RESULT, size)?;
                    splice::BEGIN
                }
                ArrayShift => SHIFT_FIRST,
                ArrayReverse => LOWER,
                ArrayFill => START_INDEX,
                ArrayCopyWithin => TARGET,
                _ => return Err(StorageError::Kind.into()),
            };
        }
        SHIFT_FIRST => {
            let first = if c.length == 0 {
                Value::Undefined
            } else {
                let Some(v) = c.read(Some(0))? else {
                    return Ok(None);
                };
                v
            };
            save(c, RESULT, first)?;
            put(c, START, 0)?;
            put(c, COUNT, c.length.min(1))?;
            c.phase = splice::BEGIN;
        }
        DONE => return Ok(Some(slot(c, RESULT)?)),
        _ if matches!(op, ArrayShift | ArrayUnshift) => splice::step(c, owner, op)?,
        _ if op == ArrayReverse => reverse(c, owner)?,
        TARGET | START_INDEX | END_INDEX => bounds(c, op)?,
        _ => range(c, owner, op)?,
    }
    Ok(None)
}

fn bounds(c: &mut Invocation<'_>, op: Method) -> Result<(), Failure> {
    let arg = c.argument(u32::from(c.phase - TARGET))?;
    let n = if c.phase == END_INDEX && arg == Value::Undefined {
        c.length
    } else {
        let Some(n) = c.number_step(arg)? else {
            return Ok(());
        };
        relative(c.length, n)
    };
    match c.phase {
        TARGET => {
            put(c, OFFSET, n)?;
            c.phase = START_INDEX;
        }
        START_INDEX => {
            put(c, START, n)?;
            c.phase = END_INDEX;
        }
        END_INDEX => {
            let from = get(c, START)?;
            if op == ArrayFill {
                put(c, OFFSET, from)?;
            }
            let limit = c.length - get(c, OFFSET)?;
            put(c, COUNT, n.saturating_sub(from).min(limit))?;
            c.phase = RANGE;
        }
        _ => return Err(StorageError::Kind.into()),
    }
    Ok(())
}

fn range(c: &mut Invocation<'_>, owner: Handle, op: Method) -> Result<(), Failure> {
    if c.phase == CONTINUE {
        c.discard_setter_result();
        c.phase = RANGE;
    }
    let i = get(c, POSITION)?;
    let count = get(c, COUNT)?;
    if i == count {
        c.phase = DONE;
        return Ok(());
    }
    let src = get(c, START)?;
    let dst = get(c, OFFSET)?;
    // Disjoint ranges always run forward. Accessors can observe this.
    let backward = src < dst && dst < src + count;
    let delta = if backward { count - 1 - i } else { i };
    let from = src + delta;
    let to = dst + delta;
    let v = if op == ArrayFill {
        let value = c.argument(0)?;
        let done = c.fill_array_prefix(owner, to, count - i, value);
        if done != 0 {
            put(c, POSITION, i + done)?;
            c.phase = CONTINUE;
            return Ok(());
        }
        value
    } else if c.phase == STORE {
        slot(c, ITEM)?
    } else {
        let done = c.move_array_prefix::<false>(owner, from, to, count - i, backward);
        if done != 0 {
            put(c, POSITION, i + done)?;
            c.phase = CONTINUE;
            return Ok(());
        }
        let Some(field) = c.present_field(owner, from)? else {
            return Ok(());
        };
        let Some(v) = field else {
            c.delete(to)?;
            c.phase = CONTINUE;
            let steps = splice::gap(c, owner, from, to, backward)?.min(count - i);
            return put(c, POSITION, i + steps);
        };
        v
    };
    if splice::write(c, owner, to, v)? {
        put(c, POSITION, i + 1)?;
        c.phase = CONTINUE;
    } else {
        save(c, ITEM, v)?;
        c.phase = STORE;
    }
    Ok(())
}

fn reverse(c: &mut Invocation<'_>, owner: Handle) -> Result<(), Failure> {
    let lower = get(c, POSITION)?;
    let mid = c.length / 2;
    if lower == mid {
        c.phase = DONE;
        return Ok(());
    }
    let upper = c.length - 1 - lower;
    match c.phase {
        LOWER => {
            let Some(v) = c.present_field(owner, lower)? else {
                return Ok(());
            };
            save(c, ITEM, v.unwrap_or(Value::Undefined))?;
            save(c, LOW_PRESENT, Value::Boolean(v.is_some()))?;
            c.phase = UPPER;
        }
        UPPER => {
            let Some(v) = c.present_field(owner, upper)? else {
                return Ok(());
            };
            let present = slot(c, LOW_PRESENT)? == Value::Boolean(true);
            if v.is_none() && !present {
                let next = after_hole(c, owner, lower)?.min(before_hole(c, owner, upper)?);
                put(c, POSITION, next.min(mid))?;
                c.phase = LOWER;
                return Ok(());
            }
            save(c, HIGH_VALUE, v.unwrap_or(Value::Undefined))?;
            save(c, HIGH_PRESENT, Value::Boolean(v.is_some()))?;
            c.phase = CHANGE_LOW;
        }
        CHANGE_LOW => {
            if slot(c, HIGH_PRESENT)? == Value::Boolean(true) {
                if !splice::write(c, owner, lower, slot(c, HIGH_VALUE)?)? {
                    return Ok(());
                }
            } else {
                c.delete(lower)?;
            }
            c.phase = BEFORE_HIGH;
        }
        BEFORE_HIGH => {
            c.discard_setter_result();
            c.phase = CHANGE_HIGH;
        }
        CHANGE_HIGH => {
            if slot(c, LOW_PRESENT)? == Value::Boolean(true) {
                if !splice::write(c, owner, upper, slot(c, ITEM)?)? {
                    return Ok(());
                }
            } else {
                c.delete(upper)?;
            }
            c.phase = NEXT_PAIR;
        }
        NEXT_PAIR => {
            c.discard_setter_result();
            let next = lower + 1;
            let done = if next < mid
                && slot(c, LOW_PRESENT)? == Value::Boolean(true)
                && slot(c, HIGH_PRESENT)? == Value::Boolean(true)
            {
                c.move_array_prefix::<true>(owner, next, upper - 1, mid - next, false)
            } else {
                0
            };
            if done != 0 {
                // Keep the same scratch roots as the last completed pair.
                let low = c
                    .heap
                    .direct_index(owner, (upper - done) as u32)?
                    .ok_or(StorageError::Kind)?;
                let high = c
                    .heap
                    .direct_index(owner, (lower + done) as u32)?
                    .ok_or(StorageError::Kind)?;
                save(c, ITEM, low)?;
                save(c, HIGH_VALUE, high)?;
            }
            put(c, POSITION, next + done)?;
            c.phase = LOWER;
        }
        _ => return Err(StorageError::Kind.into()),
    }
    Ok(())
}
