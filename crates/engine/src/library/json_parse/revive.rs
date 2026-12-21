//! InternalizeJSONProperty in post-order. Each child rereads its value
//! after earlier reviver calls, including any replacement proxy.
use super::*;

pub(super) const GET: usize = 4;
const BRAND: usize = 5;
const READ_LENGTH: usize = 6;
const CONVERT_LENGTH: usize = 7;
const OBJECT_KEYS: usize = 8;
const NEXT: usize = 9;
const VISIT: usize = 10;
const STORE: usize = 11;
const COMMITTED: usize = 12;
const ITEM: u8 = 5;
const CONTEXT: u8 = 6;
const CHILDREN: u8 = 7;
const NAMES: u8 = 8;
const INDEX: u8 = 9;
const SIZE: u8 = 10;

fn index(v: Slot) -> Result<u64, Failure> {
    match v {
        Value::Number(n) => Ok(n as u64),
        _ => Err(StorageError::Kind.into()),
    }
}

// Mutable sibling properties may have changed since parsing. In that
// case neither primitive source nor descendant metadata can be reused.
fn get(c: &mut Invocation<'_>) -> Step {
    let name = c.property_key(slot(c, NAME)?)?;
    let Some(current) = c.property_field(object(slot(c, HOLDER)?)?, &name)? else {
        return Ok(None);
    };
    let value = current.unwrap_or(Value::Undefined);
    let context = c.heap.object()?;
    let mut children = Value::Undefined;
    if let Value::Object(entries) = slot(c, RECORDS)?
        && let Some(entry) = c.heap.own(entries, &name)?
    {
        let record = object(entry.value)?;
        let old = c.heap.direct_index(record, 0)?.ok_or(StorageError::Kind)?;
        if c.same(old, value) {
            let info = c.heap.direct_index(record, 1)?.ok_or(StorageError::Kind)?;
            if matches!(value, Value::Object(_)) {
                children = info
            } else {
                proxy::put(c, context, "source", info)?
            }
        }
    }
    save(c, ITEM, value)?;
    save(c, CONTEXT, Value::Object(context))?;
    save(c, CHILDREN, children)?;
    c.cursor = if matches!(value, Value::Object(_)) {
        BRAND
    } else {
        VISIT
    };
    Ok(None)
}

fn next(c: &mut Invocation<'_>) -> Step {
    let n = index(slot(c, INDEX)?)?;
    if n == index(slot(c, SIZE)?)? {
        c.cursor = VISIT;
        return Ok(None);
    }
    let key = match slot(c, NAMES)? {
        Value::Object(list) => c
            .heap
            .direct_index(list, n as u32)?
            .ok_or(StorageError::Kind)?,
        _ => {
            let units = c.property_key(Value::Number(n as f64))?;
            string(c, units)?
        }
    };
    let parent = c.saved.ok_or(StorageError::Kind)?;
    let holder = object(slot(c, ITEM)?)?;
    let records = slot(c, CHILDREN)?;
    save(c, INDEX, Value::Number((n + 1) as f64))?;
    scratch::begin(c, holder)?;
    save(c, PARENT, parent)?;
    save(c, NAME, key)?;
    save(c, RECORDS, records)?;
    c.cursor = GET;
    Ok(None)
}

fn store(c: &mut Invocation<'_>) -> Step {
    let value = c.callback_result()?;
    if slot(c, PARENT)? == Value::Null {
        return Ok(Some(value));
    }
    let holder = slot(c, HOLDER)?;
    let name = slot(c, NAME)?;
    if value == Value::Undefined {
        let f = standard::internal_method(c.heap, Method::ReflectDeleteProperty)?;
        c.call_two(f, Value::Undefined, [holder, name]);
    } else {
        let d = object(map(c)?)?;
        proxy::put(c, d, "value", value)?;
        for name in ["configurable", "enumerable", "writable"] {
            proxy::put(c, d, name, Value::Boolean(true))?
        }
        let f = standard::internal_method(c.heap, Method::ReflectDefineProperty)?;
        c.call_three(f, Value::Undefined, [holder, name, Value::Object(d)]);
    }
    c.cursor = COMMITTED;
    Ok(None)
}

pub(super) fn step(c: &mut Invocation<'_>) -> Step {
    match c.cursor {
        GET => return get(c),
        BRAND => {
            let value = slot(c, ITEM)?;
            let Some(array) = array_result::brand(c, object(value)?)? else {
                return Ok(None);
            };
            save(c, INDEX, Value::Number(0.))?;
            if array {
                save(c, NAMES, Value::Undefined)?;
                c.cursor = READ_LENGTH;
            } else {
                let f = standard::internal_method(c.heap, Method::Keys)?;
                c.call_one(f, Value::Undefined, value);
                c.cursor = OBJECT_KEYS;
            }
        }
        READ_LENGTH => {
            let Some(v) = c.read_from(slot(c, ITEM)?, None)? else {
                return Ok(None);
            };
            save(c, SIZE, v)?;
            c.cursor = CONVERT_LENGTH;
        }
        CONVERT_LENGTH => {
            let Some(n) = c.number_step(slot(c, SIZE)?)? else {
                return Ok(None);
            };
            save(
                c,
                SIZE,
                Value::Number((n as u64).min((1u64 << 53) - 1) as f64),
            )?;
            c.cursor = NEXT;
        }
        OBJECT_KEYS => {
            let list = c.callback_result()?;
            let n = c
                .heap
                .length(object(list)?)?
                .ok_or(StorageError::Kind)?
                .value;
            save(c, NAMES, list)?;
            save(c, SIZE, Value::Number(f64::from(n)))?;
            c.cursor = NEXT;
        }
        NEXT => return next(c),
        VISIT => {
            let f = object(c.argument(1)?)?;
            c.call_three(
                f,
                slot(c, HOLDER)?,
                [slot(c, NAME)?, slot(c, ITEM)?, slot(c, CONTEXT)?],
            );
            c.cursor = STORE;
        }
        STORE => return store(c),
        COMMITTED => {
            // A false result is ignored. An abrupt completion still unwinds.
            c.callback_result()?;
            c.saved = Some(slot(c, PARENT)?);
            c.cursor = NEXT;
        }
        _ => return Err(StorageError::Kind.into()),
    }
    Ok(None)
}
