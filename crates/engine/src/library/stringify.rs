//! JSON serialization traverses explicit, traced frames. Guest calls and
//! garbage collection never borrow the output buffer or a host call stack.
use super::*;
use alloc::vec::Vec;
use ruvex_heap::{Handle, PayloadKey, Scalar};
use scratch::{save, slot};

mod options;
mod output;

// A frame describes a holder, not the value being serialized. Member names
// are fixed before reading values. A missing key list denotes an array.
const HOLDER: u8 = 0;
const PARENT: u8 = 1;
const NAME: u8 = 2;
const ITEM: u8 = 3;
const KEYS: u8 = 4;
const INDEX: u8 = 5;
const SIZE: u8 = 6;
const EMITTED: u8 = 7;
// Only the root frame carries the options. The sequence keeps it alive.
const GAP: u8 = 8;
const NAMES: u8 = 9;
const SEEN: u8 = 10;
const EMPTY: Slot = Value::String(PayloadKey::Empty);

// The numeric and string coercion protocol owns phase. The serializer
// keeps its independent continuation in cursor.
const BEGIN: usize = 0;
const HOOK: usize = 10;
const REPLACED: usize = 11;
const CONVERT: usize = 12;
const BRAND: usize = 13;
const ANCESTOR: usize = 14;
const ARRAY_LENGTH: usize = 15;
const ARRAY_BOUND: usize = 16;
const OBJECT_KEYS: usize = 17;
const NEXT: usize = 18;
const GET: usize = 19;

fn object(v: Slot) -> Result<Handle, Failure> {
    match v {
        Value::Object(h) => Ok(h),
        _ => Err(StorageError::Kind.into()),
    }
}
fn integer(v: Slot) -> Result<u64, Failure> {
    match v {
        Value::Number(n) => Ok(n as u64),
        _ => Err(StorageError::Kind.into()),
    }
}
fn frame(c: &Invocation<'_>) -> Result<Handle, Failure> {
    object(c.saved.ok_or(StorageError::Kind)?)
}
fn item(c: &Invocation<'_>, record: Handle, i: u8) -> Result<Slot, Failure> {
    Ok(c.heap
        .direct_index(record, u32::from(i))?
        .ok_or(StorageError::Kind)?)
}
fn option(c: &Invocation<'_>, i: u8) -> Result<Slot, Failure> {
    let (root, _) = c
        .heap
        .sequence_position(c.output.ok_or(StorageError::Kind)?)
        .ok_or(StorageError::Kind)?;
    item(c, root, i)
}
fn length(n: f64) -> Slot {
    Value::Number((n as u64).min((1u64 << 53) - 1) as f64)
}

pub(super) fn stringify(c: &mut Invocation<'_>, first: Slot) -> Step {
    match c.cursor {
        BEGIN => {
            if !matches!(first, Value::Object(_) | Value::BigInt { .. })
                && !matches!(c.argument(1)?, Value::Object(_))
                && !matches!(c.argument(2)?, Value::Object(_))
            {
                let Some(units) = output::primitive(c, first)? else {
                    return Ok(Some(Value::Undefined));
                };
                return Ok(Some(Value::String(PayloadKey::Dynamic(
                    c.heap.insert(units)?,
                ))));
            }
            let wrapper = c.heap.object()?;
            if !c.heap.create_data_property(wrapper, Vec::new(), first)? {
                return Err(StorageError::Kind.into());
            }
            scratch::begin(c, wrapper)?;
            save(c, PARENT, Value::Null)?;
            save(c, NAME, EMPTY)?;
            save(c, NAMES, Value::Undefined)?;
            c.cursor = options::REPLACER;
        }
        options::REPLACER..HOOK => return options::step(c, first),
        HOOK => {
            let v = slot(c, ITEM)?;
            let base = match v {
                Value::Object(h) => Some(h),
                Value::BigInt { .. } => {
                    Some(standard::scalar_prototype(c.heap, Scalar::BIGINT_ZERO)?)
                }
                _ => None,
            };
            // The read already committed ITEM. Allocation retries cannot
            // replay a getter. Keep the callback path for any object replacer.
            if base.is_none() && !matches!(c.argument(1)?, Value::Object(_)) {
                let units = output::primitive(c, v)?;
                return output::emit(c, units);
            }
            let name = slot(c, NAME)?;
            if let Some(h) = base {
                let Some(value) = c.transform_step(h, v, &b"toJSON".map(u16::from), name)? else {
                    return Ok(None);
                };
                save(c, ITEM, value)?;
            }
            if let Value::Object(f) = c.argument(1)?
                && c.heap.is_callable(f)?
            {
                c.call_two(f, slot(c, HOLDER)?, [name, slot(c, ITEM)?]);
                c.cursor = REPLACED;
                return Ok(None);
            }
            c.cursor = CONVERT;
        }
        REPLACED => {
            let v = c.callback_result()?;
            save(c, ITEM, v)?;
            c.cursor = CONVERT;
        }
        CONVERT => return convert(c),
        BRAND => {
            let h = object(slot(c, ITEM)?)?;
            let Some(array) = array_result::brand(c, h)? else {
                return Ok(None);
            };
            c.prototype = Some(frame(c)?);
            // Array and object traversal both need a cycle check. Store the
            // brand outside the ancestor frames until we can enter the child.
            c.cursor = ANCESTOR;
            save(c, SEEN, Value::Boolean(array))?;
        }
        ANCESTOR => return descend(c),
        ARRAY_LENGTH => {
            let Some(v) = c.read_from(slot(c, HOLDER)?, None)? else {
                return Ok(None);
            };
            save(c, ITEM, v)?;
            c.cursor = ARRAY_BOUND;
        }
        ARRAY_BOUND => {
            let Some(n) = c.number_step(slot(c, ITEM)?)? else {
                return Ok(None);
            };
            save(c, SIZE, length(n))?;
            save(c, ITEM, Value::Undefined)?;
            c.cursor = NEXT;
        }
        OBJECT_KEYS => {
            let list = c.callback_result()?;
            set_names(c, list)?;
        }
        NEXT => return next(c),
        GET => {
            let holder = object(slot(c, HOLDER)?)?;
            let key = c.property_key(slot(c, NAME)?)?;
            let Some(v) = c.property_field(holder, &key)? else {
                return Ok(None);
            };
            save(c, ITEM, v.unwrap_or(Value::Undefined))?;
            c.cursor = HOOK;
        }
        _ => return Err(StorageError::Kind.into()),
    }
    Ok(None)
}

fn convert(c: &mut Invocation<'_>) -> Step {
    let value = slot(c, ITEM)?;
    let v = if let Value::Object(h) = value {
        if let Some(raw) = c.heap.raw_json(h)? {
            let units = c.property_key(raw)?;
            return output::emit(c, Some(units));
        }
        match c.heap.scalar_data(h)? {
            Some(Scalar::Number(_)) => {
                let Some(n) = c.number_step(value)? else {
                    return Ok(None);
                };
                Value::Number(n)
            }
            Some(Scalar::Boolean(b)) => Value::Boolean(b),
            Some(Scalar::BigInt { .. }) => return Err(TYPE),
            _ if c.heap.string_data(h)?.is_some() => {
                let Some(s) = c.string_step(value)? else {
                    return Ok(None);
                };
                s
            }
            _ if c.heap.is_callable(h)? => Value::Undefined,
            _ => {
                c.cursor = BRAND;
                return Ok(None);
            }
        }
    } else {
        value
    };
    let units = output::primitive(c, v)?;
    output::emit(c, units)
}

fn set_names(c: &mut Invocation<'_>, list: Slot) -> Result<(), Failure> {
    let n = c
        .heap
        .length(object(list)?)?
        .ok_or(StorageError::Kind)?
        .value;
    save(c, KEYS, list)?;
    save(c, SIZE, Value::Number(f64::from(n)))?;
    c.cursor = NEXT;
    Ok(())
}

// Deep frames reuse the root-only GAP position in their own scratch record.
const PATH: u8 = GAP;
const INDEX_DEPTH: u64 = 12;

fn path_hash(value: Slot) -> Result<u64, Failure> {
    Ok(u64::from(object(value)?.cache_hint()))
}

// Index only committed holders. A collection retry can repeat an insertion
// without mistaking the pending child for a cycle.
fn ancestors(c: &mut Invocation<'_>, value: Slot) -> Result<Handle, Failure> {
    let mut record = frame(c)?;
    let (set, count) = if c.length == INDEX_DEPTH {
        (
            c.heap.collection(ruvex_heap::CollectionKind::Set, record)?,
            INDEX_DEPTH,
        )
    } else {
        (object(slot(c, PATH)?)?, 1)
    };
    for _ in 0..count {
        let key = item(c, record, HOLDER)?;
        c.heap
            .collection_put(set, path_hash(key)?, key, key, |_, k| k == key)?;
        record = object(item(c, record, PARENT)?)?;
    }
    if c.heap
        .collection_get(set, path_hash(value)?, |_, k| k == value)?
        .is_some()
    {
        return Err(TYPE);
    }
    Ok(set)
}

fn descend(c: &mut Invocation<'_>) -> Step {
    let value = slot(c, ITEM)?;
    let ancestor = c.prototype.take().ok_or(StorageError::Kind)?;
    let path = if c.length >= INDEX_DEPTH {
        Some(ancestors(c, value)?)
    } else if let Value::Object(parent) = item(c, ancestor, PARENT)? {
        if item(c, ancestor, HOLDER)? == value {
            return Err(TYPE);
        }
        c.prototype = Some(parent);
        return Ok(None);
    } else {
        None
    };
    let array = slot(c, SEEN)? == Value::Boolean(true);
    // Prepare the private child first. Until publication the parent
    // must still hold the original value for a collection and retry.
    let parent = frame(c)?;
    scratch::begin(c, object(value)?)?;
    save(c, PARENT, Value::Object(parent))?;
    save(c, INDEX, Value::Number(0.))?;
    save(c, EMITTED, Value::Boolean(false))?;
    if let Some(set) = path {
        save(c, PATH, Value::Object(set))?;
    }
    let depth = c.length.checked_add(1).ok_or(StorageError::Limit)?;
    if array {
        save(c, KEYS, Value::Undefined)?;
        c.cursor = ARRAY_LENGTH;
    } else if let list @ Value::Object(_) = option(c, NAMES)? {
        set_names(c, list)?;
    } else {
        let f = standard::internal_method(c.heap, Method::Keys)?;
        c.call_one(f, Value::Undefined, value);
        c.cursor = OBJECT_KEYS;
    }
    let child = c.saved;
    c.saved = Some(Value::Object(parent));
    output::token(c, if array { b'[' } else { b'{' }, false)?;
    if c.length != 0 {
        save(c, EMITTED, Value::Boolean(true))?;
    }
    save(c, ITEM, Value::Undefined)?;
    c.saved = child;
    c.length = depth;
    Ok(None)
}

fn next(c: &mut Invocation<'_>) -> Step {
    let list = slot(c, KEYS)?;
    let index = integer(slot(c, INDEX)?)?;
    if index == integer(slot(c, SIZE)?)? {
        c.length = c.length.checked_sub(1).ok_or(StorageError::Kind)?;
        output::token(c, if list == Value::Undefined { b']' } else { b'}' }, true)?;
        if c.length >= INDEX_DEPTH {
            let set = object(slot(c, PATH)?)?;
            let key = slot(c, HOLDER)?;
            c.heap
                .collection_delete(set, path_hash(key)?, |_, k| k == key)?;
        }
        c.saved = Some(slot(c, PARENT)?);
        return output::advance(c);
    }
    let name = if let Value::Object(h) = list {
        c.heap
            .direct_index(h, index as u32)?
            .ok_or(StorageError::Kind)?
    } else {
        let text = c.property_key(Value::Number(index as f64))?;
        Value::String(PayloadKey::Dynamic(c.heap.insert(text)?))
    };
    save(c, NAME, name)?;
    save(c, INDEX, Value::Number((index + 1) as f64))?;
    c.cursor = GET;
    Ok(None)
}
