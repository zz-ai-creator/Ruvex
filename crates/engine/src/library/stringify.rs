//! JSON serialization traverses explicit, traced frames. Guest calls and
//! garbage collection never borrow the output buffer or a host call stack.
use super::*;
use alloc::vec::Vec;
use ruvex_heap::{Handle, PayloadKey, Scalar};

mod options;
mod output;

// A frame describes a holder, not the value being serialized. Member names
// are fixed before reading values. A missing key list denotes an array.
const HOLDER: u8 = 0;
const ANCESTOR_OFFSET: u8 = 1;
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
const COPY_NAMES: usize = 20;
const RECORD: usize = 21;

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
// The saved offset addresses the active frame, independently of the
// indentation depth and the replacer array cursor. Never expose a private
// heap handle as a guest object.
const WIDTH: u8 = SEEN + 1;
fn storage(c: &Invocation<'_>) -> Result<Handle, Failure> {
    Ok(c.heap
        .sequence_position(c.output.ok_or(StorageError::Kind)?)
        .ok_or(StorageError::Kind)?
        .0)
}
fn offset(c: &Invocation<'_>) -> Result<usize, Failure> {
    usize::try_from(integer(c.saved.ok_or(StorageError::Kind)?)?)
        .map_err(|_| StorageError::Limit.into())
}
fn slot(c: &Invocation<'_>, i: u8) -> Result<Slot, Failure> {
    Ok(c.heap.dense_get(storage(c)?, offset(c)? + usize::from(i))?)
}
fn save(c: &mut Invocation<'_>, i: u8, value: Slot) -> Result<(), Failure> {
    Ok(c.heap
        .dense_store(storage(c)?, offset(c)? + usize::from(i), value)?)
}
fn option(c: &Invocation<'_>, i: u8) -> Result<Slot, Failure> {
    Ok(c.heap.dense_get(storage(c)?, usize::from(i))?)
}
fn length(n: f64) -> Slot {
    Value::Number((n as u64).min((1u64 << 53) - 1) as f64)
}

pub(super) fn stringify(c: &mut Invocation<'_>, first: Slot) -> Step {
    match c.cursor {
        BEGIN => {
            if !cfg!(feature = "disable-stringify-root")
                && !matches!(first, Value::Object(_) | Value::BigInt { .. })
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
            // Only a callable replacer can observe the root holder as this.
            // The original value stays rooted in the invocation arguments.
            let callable = matches!(c.argument(1)?, Value::Object(f) if c.heap.is_callable(f)?);
            let holder = if cfg!(feature = "disable-stringify-holder") || callable {
                let wrapper = c.heap.object()?;
                if !c.heap.create_data_property(wrapper, Vec::new(), first)? {
                    return Err(StorageError::Kind.into());
                }
                Value::Object(wrapper)
            } else {
                Value::Undefined
            };
            let buffer = c.heap.dense_with_slots(WIDTH)?;
            c.output = Some(c.heap.start_sequence(buffer, Vec::new())?);
            c.saved = Some(Value::Number(0.));
            save(c, HOLDER, holder)?;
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
            let name = slot(c, NAME)?;
            if let Some(h) = base {
                let Some(value) = c.transform_step_with(h, v, &b"toJSON".map(u16::from), |c| {
                    if !matches!(name, Value::Number(_)) {
                        return Ok(name);
                    }
                    let text = c.property_key(name)?;
                    let key = Value::String(PayloadKey::Dynamic(c.heap.insert(text)?));
                    save(c, NAME, key)?;
                    Ok(key)
                })?
                else {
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
            save(c, ANCESTOR_OFFSET, Value::Number(offset(c)? as f64))?;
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
        COPY_NAMES => {
            // Snapshot enumerable names before invoking any member getter.
            // Copy a single field per step, including non-enumerable skips.
            let list = slot(c, KEYS)?;
            let owner = slot(c, HOLDER)?;
            let index =
                usize::try_from(integer(slot(c, INDEX)?)?).map_err(|_| StorageError::Limit)?;
            if standard::copy_key(c.heap, owner, None, index, object(list)?, false)? {
                save(c, INDEX, Value::Number((index + 1) as f64))?;
            } else {
                save(c, INDEX, Value::Number(0.))?;
                set_names(c, list)?;
            }
        }
        RECORD => return record(c),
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

// Walk a single parent per step. References shared by siblings are fine.
fn descend(c: &mut Invocation<'_>) -> Step {
    let value = slot(c, ITEM)?;
    let ancestor =
        usize::try_from(integer(slot(c, ANCESTOR_OFFSET)?)?).map_err(|_| StorageError::Kind)?;
    if ancestor != 0 {
        if c.heap
            .dense_get(storage(c)?, ancestor + usize::from(HOLDER))?
            == value
        {
            return Err(TYPE);
        }
        save(
            c,
            ANCESTOR_OFFSET,
            Value::Number((ancestor - usize::from(WIDTH)) as f64),
        )?;
        return Ok(None);
    }
    let array = slot(c, SEEN)? == Value::Boolean(true);
    if !cfg!(feature = "disable-stringify-leaf")
        && c.length != 0
        && !matches!(c.argument(1)?, Value::Object(_))
        && option(c, GAP)? == EMPTY
        && slot(c, KEYS)? == Value::Undefined
        && !c.protected_global(object(value)?)
        // The leaf charge must equal the steps consumed by its fallback
        // even when a single unit of fuel prevents batching.
        && if array {
            !cfg!(any(feature = "disable-stringify-length", feature = "disable-stringify-index"))
                && output::leaf_array(c, object(value)?)?
        } else {
            !cfg!(any(feature = "disable-stringify-names", feature = "disable-stringify-record"))
                && c.heap.plain_record(object(value)?)?
                && output::leaf_record(c, object(value)?)?
        }
    {
        save(c, EMITTED, Value::Boolean(true))?;
        return output::advance(c);
    }
    // Prepare the private child first. Until publication the parent
    // must still hold the original value for a collection and retry.
    let parent = offset(c)?;
    let child = parent
        .checked_add(usize::from(WIDTH))
        .ok_or(StorageError::Limit)?;
    c.heap.dense_reset_frame(storage(c)?, child, WIDTH)?;
    c.saved = Some(Value::Number(child as f64));
    save(c, HOLDER, value)?;
    save(c, INDEX, Value::Number(0.))?;
    // A cleared EMITTED slot is false until the first member is published.
    let depth = c.length.checked_add(1).ok_or(StorageError::Limit)?;
    if array {
        // A real array owns a non-configurable length data property.
        // Proxy targets still require the observable Get and ToLength steps.
        if !cfg!(feature = "disable-stringify-length")
            && let Some(size) = c.heap.length(object(value)?)?
        {
            save(c, SIZE, Value::Number(f64::from(size.value)))?;
            c.cursor = NEXT;
        } else {
            c.cursor = ARRAY_LENGTH;
        }
    } else if let list @ Value::Object(_) = option(c, NAMES)? {
        set_names(c, list)?;
    } else if !cfg!(feature = "disable-stringify-names")
        && !c.protected_global(object(value)?)
        && c.heap.plain_record(object(value)?)?
    {
        if !cfg!(feature = "disable-stringify-record")
            && !matches!(c.argument(1)?, Value::Object(_))
            && option(c, GAP)? == EMPTY
        {
            c.cursor = RECORD;
        } else {
            snapshot_remaining(c)?;
        }
    } else {
        let f = standard::internal_method(c.heap, Method::Keys)?;
        c.call_one(f, Value::Undefined, value);
        c.cursor = OBJECT_KEYS;
    }
    c.saved = Some(Value::Number(parent as f64));
    if let Err(error) = output::token(c, if array { b'[' } else { b'{' }, false) {
        // The sequence still roots this frame on retry. Drop the unpublished
        // key list before collection so a second attempt can reclaim it.
        c.heap.dense_reset_frame(storage(c)?, child, WIDTH)?;
        return Err(error);
    }
    if c.length != 0 {
        save(c, EMITTED, Value::Boolean(true))?;
    }
    save(c, ITEM, Value::Undefined)?;
    c.saved = Some(Value::Number(child as f64));
    c.length = depth;
    Ok(None)
}

fn close(c: &mut Invocation<'_>, array: bool) -> Step {
    c.length = c.length.checked_sub(1).ok_or(StorageError::Kind)?;
    output::token(c, if array { b']' } else { b'}' }, true)?;
    let child = offset(c)?;
    c.heap.dense_reset_frame(storage(c)?, child, WIDTH)?;
    c.saved = Some(Value::Number((child - usize::from(WIDTH)) as f64));
    output::advance(c)
}

fn snapshot_remaining(c: &mut Invocation<'_>) -> Result<(), Failure> {
    let list = c.heap.array()?;
    save(c, KEYS, Value::Object(list))?;
    c.cursor = COPY_NAMES;
    Ok(())
}

// Before any guest callback the key order cannot change. Stream a
// bounded run of primitive fields. Snapshot the suffix, including the current
// field, before a getter or nested serialization can mutate the holder.
fn record(c: &mut Invocation<'_>) -> Step {
    let owner = object(slot(c, HOLDER)?)?;
    let index = usize::try_from(integer(slot(c, INDEX)?)?).map_err(|_| StorageError::Limit)?;
    output::record_run(c, owner, index)
}

fn next(c: &mut Invocation<'_>) -> Step {
    let list = slot(c, KEYS)?;
    let index = integer(slot(c, INDEX)?)?;
    let size = integer(slot(c, SIZE)?)?;
    if index == size {
        return close(c, list == Value::Undefined);
    }
    let holder = object(slot(c, HOLDER)?)?;
    // Holes, proxy receivers and replacers require ordinary lookup.
    // Delay formatting direct indices until a hook needs the key.
    if !cfg!(feature = "disable-stringify-index")
        && list == Value::Undefined
        && !matches!(c.argument(1)?, Value::Object(_))
        && c.heap.length(holder)?.is_some()
        && let Ok(i) = u32::try_from(index)
        && let Some(value) = c.heap.direct_index(holder, i)?
    {
        // No replacer can see the index. The hook lookup may suspend or
        // invoke a getter, so keep the original element in the frame.
        if matches!(value, Value::Object(_) | Value::BigInt { .. }) {
            save(c, NAME, Value::Number(index as f64))?;
            save(c, ITEM, value)?;
            save(c, INDEX, Value::Number((index + 1) as f64))?;
            c.cursor = HOOK;
            return Ok(None);
        }
        if !cfg!(feature = "disable-stringify-run")
            && option(c, GAP)? == EMPTY
            && let Ok(end) = usize::try_from(size)
        {
            let done = output::array_run(c, holder, i as usize, end)?;
            if done != 0 {
                save(c, EMITTED, Value::Boolean(true))?;
                save(c, INDEX, Value::Number((index + done as u64) as f64))?;
                return Ok(None);
            }
        }
        let text = output::primitive(c, value)?;
        let result = output::emit(c, text)?;
        save(c, INDEX, Value::Number((index + 1) as f64))?;
        return Ok(result);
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
    // Read the current descriptor only after the previous member finished.
    // An observable lookup must resume through GET, including getter replies.
    if !cfg!(feature = "disable-stringify-data")
        && !c.protected_global(holder)
        && let Some(key) = c.string_units(name)
        && let Some(value) = c.heap.ordinary_data(holder, key)?
    {
        save(c, ITEM, value)?;
        c.cursor = if matches!(value, Value::Object(_) | Value::BigInt { .. })
            || matches!(c.argument(1)?, Value::Object(_))
        {
            HOOK
        } else {
            CONVERT
        };
    } else {
        c.cursor = GET;
    }
    Ok(None)
}
