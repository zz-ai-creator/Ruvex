//! FlattenIntoArray walks one level at a time. Suspended parents are private
//! traced records; nested arrays never recurse through the Rust call stack.
use super::*;

const SOURCE: u8 = 6;
const PARENT: u8 = 7;
const DEPTH: u8 = 8;
const LIMIT: u8 = 9;
const SCAN: u8 = 13;
const MAPPED: u8 = 14;
const CHECK: u8 = 15;
const RESUME: u8 = 16;

fn source_object(c: &Invocation<'_>) -> Result<Handle, Failure> {
    let Value::Object(h) = slot(c, SOURCE)? else {
        return Err(StorageError::Kind.into());
    };
    Ok(h)
}

fn enter(c: &mut Invocation<'_>, source: Handle, depth: u64) -> Result<(), Failure> {
    let frame = c.heap.array()?;
    for v in [
        slot(c, PARENT)?,
        slot(c, SOURCE)?,
        slot(c, POSITION)?,
        slot(c, DEPTH)?,
        Value::Number(c.length as f64),
    ] {
        standard::append(c.heap, frame, v)?;
    }
    save(c, PARENT, Value::Object(frame))?;
    save(c, SOURCE, Value::Object(source))?;
    put(c, POSITION, 0)?;
    put(c, DEPTH, depth - 1)?;
    c.phase = LENGTH;
    Ok(())
}

fn leave(c: &mut Invocation<'_>) -> Step {
    let Value::Object(frame) = slot(c, PARENT)? else {
        return Ok(Some(slot(c, RESULT)?));
    };
    for (index, field) in [PARENT, SOURCE, POSITION, DEPTH, LIMIT]
        .into_iter()
        .enumerate()
    {
        let v = c
            .heap
            .direct_index(frame, index as u32)?
            .ok_or(StorageError::Kind)?;
        save(c, field, v)?;
    }
    c.length = get(c, LIMIT)?;
    Ok(None)
}

pub(in crate::library) fn flatten(c: &mut Invocation<'_>, op: Method, first: Slot) -> Step {
    let base = array_text::receiver(c)?;
    match c.phase {
        0 => {
            scratch::frame::begin(c, base, LIMIT + 1)?;
            save(c, SOURCE, Value::Object(base))?;
            save(c, PARENT, Value::Undefined)?;
            put(c, POSITION, 0)?;
            put(c, COUNT, 0)?;
            c.phase = LENGTH;
        }
        LENGTH => {
            let Some(v) = c.read_from(slot(c, SOURCE)?, None)? else {
                return Ok(None);
            };
            save(c, ITEM, v)?;
            c.phase = CONVERT_LENGTH;
        }
        CONVERT_LENGTH => {
            let Some(n) = c.number_step(slot(c, ITEM)?)? else {
                return Ok(None);
            };
            c.length = (n as u64).min(MAX);
            c.phase = if slot(c, PARENT)? == Value::Undefined {
                FIRST
            } else {
                SCAN
            };
        }
        FIRST => {
            let depth = if op == ArrayFlatMap {
                if !matches!(first,Value::Object(f) if c.heap.is_callable(f)?) {
                    return Err(TYPE);
                }
                1
            } else if first == Value::Undefined {
                1
            } else {
                let Some(n) = c.number_step(first)? else {
                    return Ok(None);
                };
                // No traversal can exceed the number of addressable elements.
                (n as u64).min(MAX)
            };
            put(c, DEPTH, depth)?;
            c.phase = array_result::CONSTRUCTOR;
        }
        array_result::CONSTRUCTOR..SCAN => {
            let Some(out) = array_result::species(c, base, 0)? else {
                return Ok(None);
            };
            save(c, RESULT, Value::Object(out))?;
            c.phase = SCAN;
        }
        SCAN => {
            let i = get(c, POSITION)?;
            if i >= c.length {
                return leave(c);
            }
            let src = source_object(c)?;
            let Some(field) = c.present_field(src, i)? else {
                return Ok(None);
            };
            let Some(v) = field else {
                put(c, POSITION, after_hole(c, src, i)?)?;
                return Ok(None);
            };
            put(c, POSITION, i + 1)?;
            if op == ArrayFlatMap && slot(c, PARENT)? == Value::Undefined {
                let Value::Object(f) = first else {
                    return Err(TYPE);
                };
                c.call_three(
                    f,
                    c.argument(1)?,
                    [v, Value::Number(i as f64), Value::Object(base)],
                );
                c.phase = MAPPED;
            } else {
                save(c, ITEM, v)?;
                c.phase = CHECK;
            }
        }
        MAPPED => {
            let v = c.callback_result()?;
            save(c, ITEM, v)?;
            c.phase = CHECK;
        }
        CHECK | RESUME => {
            let v = slot(c, ITEM)?;
            let depth = get(c, DEPTH)?;
            if c.phase == CHECK
                && depth > 0
                && let Value::Object(h) = v
            {
                let Some(array) = array_result::brand(c, h)? else {
                    return Ok(None);
                };
                if array {
                    enter(c, h, depth)?;
                    return Ok(None);
                }
            }
            let i = get(c, COUNT)?;
            if i >= MAX {
                return Err(TYPE);
            }
            if array_result::define(c, result(c)?, i, v, c.phase == RESUME)? {
                put(c, COUNT, i + 1)?;
                c.phase = SCAN;
            } else {
                c.phase = RESUME;
            }
        }
        _ => return Err(StorageError::Kind.into()),
    }
    Ok(None)
}
