//! Shared scratch space for interruptible standard library methods. Fields
//! are private own data properties, traced through the invocation's saved
//! handle and never obtained via prototype lookup.
use super::*;
use ruvex_heap::Handle;

fn storage(c: &Invocation<'_>) -> Result<Handle, Failure> {
    match c.saved {
        Some(Value::Object(record)) => Ok(record),
        _ => Err(StorageError::Kind.into()),
    }
}

pub(super) fn slot(c: &Invocation<'_>, i: u8) -> Result<Slot, Failure> {
    Ok(c.heap
        .direct_index(storage(c)?, u32::from(i))?
        .ok_or(StorageError::Kind)?)
}

pub(super) fn save(c: &mut Invocation<'_>, i: u8, v: Slot) -> Result<(), Failure> {
    let record = storage(c)?;
    if !c.heap.replace_index(record, u32::from(i), v)?
        && !c
            .heap
            .create_data_property(record, standard::decimal(i.into())?, v)?
    {
        return Err(StorageError::Kind.into());
    }
    Ok(())
}

pub(super) fn begin(c: &mut Invocation<'_>, owner: Handle) -> Result<(), Failure> {
    let fields = c.heap.array()?;
    standard::append(c.heap, fields, Value::Object(owner))?;
    c.saved = Some(Value::Object(fields));
    Ok(())
}
