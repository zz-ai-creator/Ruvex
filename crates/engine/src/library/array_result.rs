//! Result creation shared by Array factories and species-aware transforms.
use super::*;
use ruvex_heap::Handle;

pub(super) fn allocate(c: &mut Invocation<'_>, length: u64) -> Result<Handle, Failure> {
    let n = u32::try_from(length).map_err(|_| Failure::Thrown(Exception::RangeError))?;
    let array = c.heap.array()?;
    if n != 0 && c.heap.resize_step(array, n, true)? != Resize::Complete(true) {
        return Err(StorageError::Kind.into());
    }
    Ok(array)
}

/// Numeric names cannot alias global identifier bindings. Use the ordinary
/// own property checks even on global objects returned by a constructor.
/// Define an own writable data property. An integer-indexed destination
/// can suspend to convert an object. Check the index before that conversion
/// and let the element store observe a later buffer resize or detach.
pub(super) fn define(
    c: &mut Invocation<'_>,
    output: Handle,
    index: u64,
    value: Slot,
    resuming: bool,
) -> Result<bool, Failure> {
    if c.heap.is_proxy(output)? {
        if resuming {
            c.callback_result()?;
            return Ok(true);
        }
        let f = standard::internal_method(c.heap, Method::ProxyField)?;
        c.call_three(
            f,
            Value::Undefined,
            [Value::Object(output), Value::Number(index as f64), value],
        );
        return Ok(false);
    }
    let value = if c.heap.is_indexed(output)? {
        if !resuming
            && index >= u64::from(c.heap.indexed_length(output)?.ok_or(StorageError::Kind)?)
        {
            return Err(TYPE);
        }
        let Some(n) = c.element_step(c.heap.element(output)?.ok_or(TYPE)?, value)? else {
            return Ok(false);
        };
        n
    } else {
        value
    };
    let created = if !cfg!(feature = "disable-index-definitions")
        && let Ok(i) = u32::try_from(index)
    {
        c.heap.create_index_property(output, i, value)?
    } else {
        let key = c.property_key(Value::Number(index as f64))?;
        c.heap.create_data_property(output, key, value)?
    };
    if !created {
        return Err(TYPE);
    }
    Ok(true)
}

pub(super) const CONSTRUCTOR: u8 = 9;
const SPECIES: u8 = 10;
const CREATED: u8 = 11;
const LOOKUP: u8 = 12;

/// IsArray unwraps one layer per step without consulting any trap.
pub(super) fn brand(c: &mut Invocation<'_>, base: Handle) -> Result<Option<bool>, Failure> {
    let current = c.prototype.take().unwrap_or(base);
    if c.heap.is_proxy(current)? {
        let record = c.heap.proxy_record(current)?.ok_or(TYPE)?;
        c.prototype = Some(c.heap.proxy_parts(record)?.0);
        return Ok(None);
    }
    Ok(Some(c.heap.length(current)?.is_some()))
}

/// ArraySpeciesCreate in the current realm. Scratch field zero keeps the
/// constructor reachable across a species getter. It can be reused for the
/// result once this step returns a handle.
pub(super) fn species(
    c: &mut Invocation<'_>,
    base: Handle,
    size: u64,
) -> Result<Option<Handle>, Failure> {
    if c.phase == CONSTRUCTOR {
        let Some(array) = brand(c, base)? else {
            return Ok(None);
        };
        if !array {
            return Ok(Some(allocate(c, size)?));
        }
        c.phase = LOOKUP;
    }
    let output = match c.phase {
        LOOKUP => {
            let Some(field) = c.descriptor_field(base, "constructor")? else {
                return Ok(None);
            };
            match field {
                None | Some(Value::Undefined) => allocate(c, size)?,
                Some(Value::Object(h))
                    if c.heap.has_realms()
                        && matches!(c.heap.call_target(h)?,ruvex_heap::CallTarget::Native(id) if Method::resolve(id)==Some(Method::Array))
                        && c.heap.realm_of(h)?.map(|r| r.bindings)
                            != c.heap.realm().map(|r| r.bindings) =>
                {
                    allocate(c, size)?
                }
                Some(ctor @ Value::Object(_)) => {
                    scratch::frame::save(c, 0, ctor)?;
                    c.phase = SPECIES;
                    return Ok(None);
                }
                _ => return Err(TYPE),
            }
        }
        SPECIES => {
            let Value::Object(h) = scratch::frame::slot(c, 0)? else {
                return Err(StorageError::Kind.into());
            };
            let key = standard::species_key(c.heap)?;
            let Some(field) = c.symbol_field(h, Value::Object(h), key)? else {
                return Ok(None);
            };
            match field {
                None | Some(Value::Undefined | Value::Null) => allocate(c, size)?,
                Some(Value::Object(ctor)) if c.is_constructor(ctor)? => {
                    c.construct_one(ctor, Value::Number(size as f64));
                    c.phase = CREATED;
                    return Ok(None);
                }
                _ => return Err(TYPE),
            }
        }
        CREATED => {
            let Value::Object(output) = c.callback_result()? else {
                return Err(TYPE);
            };
            output
        }
        _ => return Err(StorageError::Kind.into()),
    };
    Ok(Some(output))
}
