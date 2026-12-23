//! Prepare the property list in caller order. A replacer array is read
//! once, before converting the indentation argument or visiting the root.
use super::*;
use ruvex_heap::Prototype;

pub(super) const REPLACER: usize = 1;
const LIST_LENGTH: usize = 2;
const LIST_BOUND: usize = 3;
const ENTRY: usize = 4;
const NAME_STRING: usize = 5;
const SPACE: usize = 6;

fn gap(c: &mut Invocation<'_>) -> Result<Option<Slot>, Failure> {
    let value = c.argument(2)?;
    let value = if let Value::Object(h) = value {
        if matches!(c.heap.scalar_data(h)?, Some(Scalar::Number(_))) {
            let Some(n) = c.number_step(value)? else {
                return Ok(None);
            };
            Value::Number(n)
        } else if c.heap.string_data(h)?.is_some() {
            let Some(s) = c.string_step(value)? else {
                return Ok(None);
            };
            s
        } else {
            Value::Undefined
        }
    } else {
        value
    };
    let units = match value {
        Value::Number(n) if n >= 1. => {
            let len = (n as usize).min(10);
            let mut units = c.heap.buffer(len)?;
            units.resize(len, u16::from(b' '));
            units
        }
        Value::String(_) => {
            match c.string_units(value).ok_or(StorageError::Kind)?.len() {
                0 => return Ok(Some(EMPTY)),
                1..=10 => return Ok(Some(value)),
                _ => {}
            }
            let mut units = c.heap.buffer(10)?;
            units.extend_from_slice(&c.string_units(value).ok_or(StorageError::Kind)?[..10]);
            units
        }
        _ => return Ok(Some(EMPTY)),
    };
    Ok(Some(Value::String(PayloadKey::Dynamic(
        c.heap.insert(units)?,
    ))))
}

pub(super) fn step(c: &mut Invocation<'_>, first: Slot) -> Step {
    let replacer = c.argument(1)?;
    match c.cursor {
        REPLACER => {
            if let Value::Object(h) = replacer
                && !c.heap.is_callable(h)?
            {
                let Some(list) = array_result::brand(c, h)? else {
                    return Ok(None);
                };
                if list {
                    let names = c.heap.array()?;
                    let seen = c.heap.object()?;
                    c.heap.set_prototype(seen, Prototype::Null)?;
                    save(c, NAMES, Value::Object(names))?;
                    save(c, SEEN, Value::Object(seen))?;
                    c.cursor = LIST_LENGTH;
                    return Ok(None);
                }
            }
            c.cursor = SPACE;
        }
        LIST_LENGTH => {
            let Some(v) = c.read_from(replacer, None)? else {
                return Ok(None);
            };
            save(c, ITEM, v)?;
            c.cursor = LIST_BOUND;
        }
        LIST_BOUND => {
            let Some(n) = c.number_step(slot(c, ITEM)?)? else {
                return Ok(None);
            };
            save(c, SIZE, length(n))?;
            c.cursor = ENTRY;
        }
        ENTRY => {
            if c.length == integer(slot(c, SIZE)?)? {
                save(c, SEEN, Value::Undefined)?;
                c.length = 0;
                c.cursor = SPACE;
                return Ok(None);
            }
            let Some(v) = c.read_from(replacer, Some(c.length))? else {
                return Ok(None);
            };
            c.length += 1;
            let valid = match v {
                Value::Number(_) | Value::String(_) => true,
                Value::Object(h) => {
                    c.heap.string_data(h)?.is_some()
                        || matches!(c.heap.scalar_data(h)?, Some(Scalar::Number(_)))
                }
                _ => false,
            };
            if valid {
                save(c, ITEM, v)?;
                c.cursor = NAME_STRING;
            }
        }
        NAME_STRING => {
            let Some(name) = c.string_step(slot(c, ITEM)?)? else {
                return Ok(None);
            };
            let key = c.property_key(name)?;
            let seen = object(slot(c, SEEN)?)?;
            if c.heap.member(seen, &key)?.is_none() {
                if !c
                    .heap
                    .create_data_property(seen, key, Value::Boolean(true))?
                {
                    return Err(StorageError::Kind.into());
                }
                standard::append(c.heap, object(slot(c, NAMES)?)?, name)?;
            }
            c.cursor = ENTRY;
        }
        SPACE => {
            let Some(space) = gap(c)? else {
                return Ok(None);
            };
            save(c, GAP, space)?;
            save(c, ITEM, first)?;
            c.cursor = HOOK;
        }
        _ => return Err(StorageError::Kind.into()),
    }
    Ok(None)
}
