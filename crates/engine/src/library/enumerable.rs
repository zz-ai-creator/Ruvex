//! Snapshot the key order once, then recheck the descriptor and read the
//! value separately. Earlier getters and assignment targets may change the
//! source. Only keyed iteration and assignment include symbol keys.
use super::*;
use ruvex_heap::Handle;
use scratch::{save, slot};

const SOURCE: u8 = 0;
const KEYS: u8 = 1;
const SOURCE_ARGUMENT: u8 = 1;
const ASSIGNED: u8 = 2;
const LIST: u8 = 90;
pub(super) const WALK: u8 = 91;
const DESCRIPTOR: u8 = 92;
const VALUE: u8 = 93;

pub(super) enum Item {
    Pending,
    End,
    Pair(Slot, Slot),
}

pub(super) fn start(c: &mut Invocation<'_>, source: Slot) -> Result<(), Failure> {
    let f = standard::internal_method(c.heap, Method::ReflectOwnKeys)?;
    c.call_one(f, Value::Undefined, source);
    c.cursor = 0;
    c.phase = LIST;
    Ok(())
}

pub(super) fn next(c: &mut Invocation<'_>, source: Slot, symbols: bool) -> Result<Item, Failure> {
    if c.phase == LIST {
        let keys = c.callback_result()?;
        save(c, KEYS, keys)?;
        c.phase = WALK;
    }
    let Value::Object(keys) = slot(c, KEYS)? else {
        return Err(StorageError::Kind.into());
    };
    if c.cursor == c.heap.length(keys)?.ok_or(StorageError::Kind)?.value as usize {
        save(c, KEYS, Value::Undefined)?;
        return Ok(Item::End);
    }
    let key = c
        .heap
        .direct_index(keys, c.cursor as u32)?
        .ok_or(StorageError::Kind)?;
    match c.phase {
        WALK if !symbols && matches!(key, Value::Symbol(_)) => c.cursor += 1,
        WALK => {
            let f = standard::internal_method(c.heap, Method::ReflectGetOwnPropertyDescriptor)?;
            c.call_two(f, Value::Undefined, [source, key]);
            c.phase = DESCRIPTOR;
        }
        DESCRIPTOR => {
            if let Value::Object(d) = c.callback_result()?
                && descriptor::field(c, d, "enumerable")? == Some(Value::Boolean(true))
            {
                let f = standard::internal_method(c.heap, Method::ReflectGet)?;
                c.call_two(f, Value::Undefined, [source, key]);
                c.phase = VALUE;
            } else {
                c.cursor += 1;
                c.phase = WALK;
            }
        }
        VALUE => {
            c.cursor += 1;
            c.phase = WALK;
            return Ok(Item::Pair(key, c.callback_result()?));
        }
        _ => return Err(StorageError::Kind.into()),
    }
    Ok(Item::Pending)
}

fn to_object(c: &mut Invocation<'_>, value: Slot) -> Result<Handle, Failure> {
    match value {
        Value::Object(h) => Ok(h),
        Value::Null | Value::Undefined => Err(TYPE),
        _ => match wrappers::wrap(c, value)? {
            Some(Value::Object(h)) => Ok(h),
            _ => Err(StorageError::Kind.into()),
        },
    }
}

pub(super) fn collect(c: &mut Invocation<'_>, op: Method, first: Slot) -> Step {
    let assign = op == Method::ObjectAssign;
    if c.phase == 0 {
        let h = to_object(c, first)?;
        scratch::begin(c, h)?;
        if assign {
            c.output = Some(h);
            c.length = 1;
            c.phase = SOURCE_ARGUMENT;
        } else {
            c.output = Some(c.heap.array()?);
            start(c, Value::Object(h))?;
        }
        return Ok(None);
    }
    let output = c.output.ok_or(StorageError::Kind)?;
    if c.phase == SOURCE_ARGUMENT {
        if c.length >= u64::from(c.count) {
            return Ok(Some(Value::Object(output)));
        }
        let input = c.argument(c.length as u32)?;
        c.length += 1;
        if !matches!(input, Value::Null | Value::Undefined) {
            let source = Value::Object(to_object(c, input)?);
            save(c, SOURCE, source)?;
            start(c, source)?;
        }
        return Ok(None);
    }
    if c.phase == ASSIGNED {
        if c.callback_result()? != Value::Boolean(true) {
            return Err(TYPE);
        }
        c.phase = WALK;
        return Ok(None);
    }
    match next(c, slot(c, SOURCE)?, assign)? {
        Item::Pending => {}
        Item::End if assign => c.phase = SOURCE_ARGUMENT,
        Item::End => return Ok(Some(Value::Object(output))),
        Item::Pair(key, value) if assign => {
            let f = standard::internal_method(c.heap, Method::ReflectSet)?;
            c.call_three(f, Value::Undefined, [Value::Object(output), key, value]);
            c.phase = ASSIGNED;
        }
        Item::Pair(key, value) => {
            let entry = if op == Method::ObjectEntries {
                let pair = c.heap.array()?;
                standard::append(c.heap, pair, key)?;
                standard::append(c.heap, pair, value)?;
                Value::Object(pair)
            } else {
                value
            };
            standard::append(c.heap, output, entry)?;
        }
    }
    Ok(None)
}
