//! Stable bottom-up merge. Snapshot all observable reads before comparison,
//! then publish only after every comparison has succeeded. Both buffers are
//! private dense arrays rooted by the invocation across suspensions.
use super::*;

const OTHER: u8 = 6;
const WIDTH: u8 = 7;
const RIGHT: u8 = 8;
const END: u8 = 9;
const SNAPSHOT: u8 = 10;
const PREPARE: u8 = 11;
const MERGE: u8 = 12;
const COMPARED: u8 = 13;
const NUMBER: u8 = 14;
const STRING_LEFT: u8 = 15;
const STRING_RIGHT: u8 = 16;
const PUBLISH: u8 = 17;
const DELETE: u8 = 18;

fn buffer(c: &Invocation<'_>, key: u8) -> Result<Handle, Failure> {
    let Value::Object(h) = slot(c, key)? else {
        return Err(StorageError::Kind.into());
    };
    Ok(h)
}

fn item(c: &Invocation<'_>, index: u64) -> Result<Slot, Failure> {
    Ok(c.heap
        .direct_index(result(c)?, index as u32)?
        .ok_or(StorageError::Kind)?)
}

pub(in crate::library) fn sort(c: &mut Invocation<'_>, op: Method, compare: Slot) -> Step {
    if c.phase == 0
        && compare != Value::Undefined
        && !matches!(compare,Value::Object(f) if c.heap.is_callable(f)?)
    {
        return Err(TYPE);
    }
    let owner = array_text::receiver(c)?;
    match c.phase {
        0 => {
            scratch::begin(c, owner)?;
            c.phase = LENGTH;
        }
        LENGTH => {
            let Some(len) = c.read_from(Value::Object(owner), None)? else {
                return Ok(None);
            };
            save(c, ITEM, len)?;
            c.phase = CONVERT_LENGTH;
        }
        CONVERT_LENGTH => {
            let Some(n) = c.number_step(slot(c, ITEM)?)? else {
                return Ok(None);
            };
            c.length = (n as u64).min(MAX);
            if op == ArrayToSorted && c.length > u32::MAX as u64 {
                return Err(Failure::Thrown(Exception::RangeError));
            }
            let a = c.heap.array()?;
            save(c, RESULT, Value::Object(a))?;
            put(c, POSITION, 0)?;
            put(c, COUNT, 0)?;
            c.phase = SNAPSHOT;
        }
        SNAPSHOT => {
            let i = get(c, POSITION)?;
            if i == c.length {
                if get(c, COUNT)? > 1 {
                    let b = c.heap.array()?;
                    save(c, OTHER, Value::Object(b))?;
                }
                put(c, WIDTH, 1)?;
                put(c, POSITION, 0)?;
                c.phase = PREPARE;
            } else {
                let field = if op == ArraySort {
                    c.present_field(owner, i)?
                } else {
                    c.element_field(owner, i)?
                };
                let Some(field) = field else { return Ok(None) };
                if field.is_none() && op == ArraySort {
                    put(c, POSITION, after_hole(c, owner, i)?)?;
                } else {
                    let out = result(c)?;
                    standard::append(c.heap, out, field.unwrap_or(Value::Undefined))?;
                    put(c, COUNT, get(c, COUNT)? + 1)?;
                    put(c, POSITION, i + 1)?;
                }
            }
        }
        PREPARE => {
            let n = get(c, COUNT)?;
            let width = get(c, WIDTH)?;
            let i = get(c, POSITION)?;
            if width >= n {
                if op == ArrayToSorted {
                    return Ok(Some(slot(c, RESULT)?));
                }
                c.phase = PUBLISH;
            } else if i == n {
                let a = slot(c, RESULT)?;
                save(c, RESULT, slot(c, OTHER)?)?;
                save(c, OTHER, a)?;
                put(c, POSITION, 0)?;
                put(c, WIDTH, width * 2)?;
            } else {
                put(c, START, i)?;
                put(c, OFFSET, n.min(i + width))?;
                put(c, RIGHT, n.min(i + width))?;
                put(c, END, n.min(i + 2 * width))?;
                c.phase = MERGE;
            }
        }
        PUBLISH => {
            let i = get(c, POSITION)?;
            if i == get(c, COUNT)? {
                c.phase = DELETE
            } else if splice::write(c, owner, i, item(c, i)?)? {
                put(c, POSITION, i + 1)?;
            }
        }
        DELETE => {
            let i = get(c, POSITION)?;
            if i == c.length {
                return Ok(Some(Value::Object(owner)));
            }
            c.delete(i)?;
            put(
                c,
                POSITION,
                i + splice::gap(c, owner, i, i, false)?.min(c.length - i),
            )?;
        }
        _ => merge(c, compare)?,
    }
    Ok(None)
}

fn merge(c: &mut Invocation<'_>, compare: Slot) -> Result<(), Failure> {
    let left = get(c, START)?;
    let right = get(c, RIGHT)?;
    let end = get(c, END)?;
    let take_left = match c.phase {
        MERGE if left == get(c, OFFSET)? => false,
        MERGE if right == end => true,
        MERGE => {
            let a = item(c, left)?;
            let b = item(c, right)?;
            if b == Value::Undefined {
                true
            } else if a == Value::Undefined {
                false
            } else {
                if let Value::Object(f) = compare {
                    c.call_two(f, Value::Undefined, [a, b]);
                    c.phase = COMPARED;
                } else {
                    c.phase = STRING_LEFT;
                }
                return Ok(());
            }
        }
        COMPARED => {
            let v = c.callback_result()?;
            save(c, ITEM, v)?;
            c.phase = NUMBER;
            return Ok(());
        }
        NUMBER => {
            let Some(n) = c.number_step(slot(c, ITEM)?)? else {
                return Ok(());
            };
            n.is_nan() || n <= 0.
        }
        STRING_LEFT => {
            let Some(s) = c.string_step(item(c, left)?)? else {
                return Ok(());
            };
            save(c, ITEM, s)?;
            c.phase = STRING_RIGHT;
            return Ok(());
        }
        STRING_RIGHT => {
            let Some(s) = c.string_step(item(c, right)?)? else {
                return Ok(());
            };
            c.string_units(slot(c, ITEM)?).ok_or(TYPE)? <= c.string_units(s).ok_or(TYPE)?
        }
        _ => return Err(StorageError::Kind.into()),
    };
    let (field, index) = if take_left {
        (START, left)
    } else {
        (RIGHT, right)
    };
    let v = item(c, index)?;
    let dest = buffer(c, OTHER)?;
    let i = get(c, POSITION)?;
    if !c.heap.replace_index(dest, i as u32, v)? {
        standard::append(c.heap, dest, v)?;
    }
    put(c, field, index + 1)?;
    put(c, POSITION, i + 1)?;
    c.phase = if i + 1 == end { PREPARE } else { MERGE };
    Ok(())
}
