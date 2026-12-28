//! Private scratch space for interruptible standard library methods.
//! Sparse records use the saved handle. Fixed layouts can use the output
//! root for contiguous values. Neither path consults guest prototypes.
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
    if !c.heap.store_array_slot(record, u32::from(i), v)? {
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

/// For methods with a fixed private layout and a spare output root.
/// The prefix contains only values, with no property keys or descriptors.
pub(super) mod dense {
    use super::*;

    pub(crate) fn begin(c: &mut Invocation<'_>, count: u8) -> Result<(), Failure> {
        c.output = Some(c.heap.dense_with_slots(count)?);
        Ok(())
    }

    pub(crate) fn buffer(c: &Invocation<'_>) -> Result<Handle, Failure> {
        Ok(c.output.ok_or(StorageError::Kind)?)
    }

    pub(crate) fn slot(c: &Invocation<'_>, i: u8) -> Result<Slot, Failure> {
        Ok(c.heap.dense_get(buffer(c)?, usize::from(i))?)
    }

    pub(crate) fn save(c: &mut Invocation<'_>, i: u8, value: Slot) -> Result<(), Failure> {
        Ok(c.heap.dense_store(buffer(c)?, usize::from(i), value)?)
    }
}

/// Fixed layouts whose output root is already occupied by the receiver.
/// Private values need tracing across suspensions, but no JS descriptors.
pub(super) mod frame {
    use super::*;

    pub(crate) fn begin(c: &mut Invocation<'_>, owner: Handle, count: u8) -> Result<(), Failure> {
        let fields = c.heap.dense_with_slots(count)?;
        c.heap.dense_store(fields, 0, Value::Object(owner))?;
        c.saved = Some(Value::Object(fields));
        Ok(())
    }

    pub(crate) fn slot(c: &Invocation<'_>, i: u8) -> Result<Slot, Failure> {
        Ok(c.heap.dense_get(storage(c)?, usize::from(i))?)
    }

    pub(crate) fn save(c: &mut Invocation<'_>, i: u8, value: Slot) -> Result<(), Failure> {
        Ok(c.heap.dense_store(storage(c)?, usize::from(i), value)?)
    }
}
