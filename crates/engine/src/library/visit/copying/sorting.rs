//! Stable bottom-up merge. Snapshot all observable reads before comparison,
//! then publish only after every comparison has succeeded. The invocation roots
//! the private merge storage across callbacks and suspensions.
use super::*;
use scratch::dense::{buffer, save, slot};

// Follow ITEM contiguously for direct indexed scratch access.
const WIDTH: u8 = 5;
const RIGHT: u8 = 6;
const OTHER: u8 = 7;
const PREFIX: u8 = OTHER + 1;

const SNAPSHOT: u8 = 10;
const PREPARE: u8 = 11;
const MERGE: u8 = 12;
const COMPARED: u8 = 13;
const NUMBER: u8 = 14;
const STRING_LEFT: u8 = 15;
const STRING_RIGHT: u8 = 16;
const PUBLISH: u8 = 17;
const DELETE: u8 = 18;

fn put(c: &mut Invocation<'_>, key: u8, value: u64) -> Result<(), Failure> {
    save(c, key, Value::Number(value as f64))
}

fn get(c: &Invocation<'_>, key: u8) -> Result<u64, Failure> {
    let Value::Number(n) = slot(c, key)? else {
        return Err(StorageError::Kind.into());
    };
    Ok(n as u64)
}

// A numeric slot is a run offset in the private buffer. An object slot
// holds a toSorted array that can be returned without copying.
fn offset(base: f64, index: u64) -> Result<usize, Failure> {
    usize::try_from(base as u64 + index).map_err(|_| StorageError::Limit.into())
}

fn item(c: &Invocation<'_>, index: u64) -> Result<Slot, Failure> {
    match slot(c, RESULT)? {
        Value::Number(base) => Ok(c.heap.dense_get(buffer(c)?, offset(base, index)?)?),
        Value::Object(h) => Ok(c
            .heap
            .direct_index(h, index as u32)?
            .ok_or(StorageError::Kind)?),
        _ => Err(StorageError::Kind.into()),
    }
}

fn store(c: &mut Invocation<'_>, key: u8, index: u64, value: Slot) -> Result<(), Failure> {
    match slot(c, key)? {
        Value::Number(base) => c
            .heap
            .dense_store(buffer(c)?, offset(base, index)?, value)?,
        Value::Object(h) if c.heap.store_array_slot(h, index as u32, value)? => {}
        _ => return Err(StorageError::Kind.into()),
    }
    Ok(())
}

pub(in crate::library) fn sort(c: &mut Invocation<'_>, op: Method, compare: Slot) -> Step {
    if c.phase == 0
        && compare != Value::Undefined
        && !matches!(compare,Value::Object(f) if c.heap.is_callable(f)?)
    {
        return Err(TYPE);
    }
    if c.phase == 0 {
        let owner = array_text::receiver(c)?;
        c.saved = Some(Value::Object(owner));
        scratch::dense::begin(c, PREFIX)?;
        c.phase = LENGTH;
        return Ok(None);
    }
    let Some(Value::Object(owner)) = c.saved else {
        return Err(StorageError::Kind.into());
    };
    match c.phase {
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
            if op == ArraySort {
                put(c, RESULT, u64::from(PREFIX))?;
            } else {
                let a = c.heap.array()?;
                save(c, RESULT, Value::Object(a))?;
            }
            put(c, POSITION, 0)?;
            put(c, COUNT, 0)?;
            c.phase = SNAPSHOT;
        }
        SNAPSHOT => {
            let i = get(c, POSITION)?;
            if i == c.length {
                let count = get(c, COUNT)?;
                if count > 2 {
                    if op == ArraySort {
                        put(c, OTHER, u64::from(PREFIX) + count)?;
                    } else {
                        let b = c.heap.array()?;
                        save(c, OTHER, Value::Object(b))?;
                    }
                }
                // Only dense private array offsets use the native cursor.
                // Observable source and deletion positions may exceed u32.
                c.cursor = 0;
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
                    let count = get(c, COUNT)?;
                    if count >= u64::from(u32::MAX) {
                        return Err(StorageError::Kind.into());
                    }
                    store(c, RESULT, count, field.unwrap_or(Value::Undefined))?;
                    put(c, COUNT, count + 1)?;
                    put(c, POSITION, i + 1)?;
                }
            }
        }
        PREPARE => {
            let n = get(c, COUNT)?;
            let width = get(c, WIDTH)?;
            let i = c.cursor as u64;
            if width >= n {
                if op == ArrayToSorted {
                    return Ok(Some(slot(c, RESULT)?));
                }
                c.phase = PUBLISH;
            } else if i == n {
                if width > 1 {
                    let a = slot(c, RESULT)?;
                    save(c, RESULT, slot(c, OTHER)?)?;
                    save(c, OTHER, a)?;
                }
                c.cursor = 0;
                put(c, WIDTH, width * 2)?;
            } else {
                put(c, START, i)?;
                put(c, RIGHT, n.min(i + width))?;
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
    // Width doubles each pass. Recover both run bounds from the
    // destination offset without storing two more heap properties.
    let i = c.cursor as u64;
    let width = get(c, WIDTH)?;
    let n = get(c, COUNT)?;
    let base = i & !(2 * width - 1);
    let end = n.min(base + 2 * width);
    let take_left = match c.phase {
        MERGE if left == n.min(base + width) => false,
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
        COMPARED => match c.callback_result()? {
            Value::Number(n) => n.is_nan() || n <= 0.,
            v => {
                save(c, ITEM, v)?;
                c.phase = NUMBER;
                return Ok(());
            }
        },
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
    // Singleton runs occupy disjoint pairs in the private snapshot.
    // Keep stable ties and an odd trailing item in place. Both reads and
    // writes finish without suspending or exposing a partial swap.
    if width == 1 {
        if !take_left {
            let a = item(c, left)?;
            let b = item(c, right)?;
            store(c, RESULT, left, b)?;
            store(c, RESULT, right, a)?;
        }
        c.cursor = end as usize;
        c.phase = PREPARE;
        return Ok(());
    }
    let (field, index) = if take_left {
        (START, left)
    } else {
        (RIGHT, right)
    };
    let v = item(c, index)?;
    store(c, OTHER, i, v)?;
    put(c, field, index + 1)?;
    c.cursor += 1;
    c.phase = if i + 1 == end { PREPARE } else { MERGE };
    Ok(())
}
