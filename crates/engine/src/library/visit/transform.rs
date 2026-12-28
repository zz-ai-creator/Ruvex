//! ArraySpeciesCreate runs after receiver conversion, length and callback
//! validation. Only real arrays consult constructor and Symbol.species.
//! Keep the result and the filtered value alive across guest activations.
use super::*;
use ruvex_heap::Handle;
use scratch::frame::{save, slot};

const CONVERT: u8 = 13;

const RESULT: u8 = 0;
const COUNT: u8 = 1;
const ITEM: u8 = 2;

fn size(c: &Invocation<'_>, op: Method) -> u64 {
    if op == ArrayMap { c.length } else { 0 }
}

pub(super) fn start(c: &mut Invocation<'_>, base: Handle, op: Method) -> Step {
    scratch::frame::begin(c, base, ITEM + 1)?;
    c.phase = array_result::CONSTRUCTOR;
    progress(c, base, op)
}

pub(super) fn progress(c: &mut Invocation<'_>, base: Handle, op: Method) -> Step {
    if c.phase == CONVERT {
        return store(c, op, slot(c, ITEM)?);
    }
    let Some(output) = array_result::species(c, base, size(c, op))? else {
        return Ok(None);
    };
    save(c, RESULT, Value::Object(output))?;
    if op == ArrayFilter {
        save(c, COUNT, Value::Number(0.))?;
    }
    c.phase = READ;
    Ok(None)
}

pub(super) fn result(c: &Invocation<'_>) -> Step {
    Ok(Some(slot(c, RESULT)?))
}

pub(super) fn retain(c: &mut Invocation<'_>, value: Slot) -> Result<(), Failure> {
    save(c, ITEM, value)
}

pub(super) fn receive(c: &mut Invocation<'_>, op: Method, result: Slot) -> Step {
    if op == ArrayFilter {
        if !c.truthy(result) {
            return advance(c);
        }
        return store(c, op, slot(c, ITEM)?);
    }
    store(c, op, result)
}

fn store(c: &mut Invocation<'_>, op: Method, value: Slot) -> Step {
    let Value::Object(output) = slot(c, RESULT)? else {
        return Err(StorageError::Kind.into());
    };
    let index = if op == ArrayFilter {
        let Value::Number(n) = slot(c, COUNT)? else {
            return Err(StorageError::Kind.into());
        };
        n as u64
    } else {
        c.cursor as u64
    };
    if !array_result::define(c, output, index, value, c.phase == CONVERT)? {
        if op == ArrayMap && c.phase != CONVERT {
            retain(c, value)?;
        }
        c.phase = CONVERT;
        return Ok(None);
    }
    if op == ArrayFilter {
        save(c, COUNT, Value::Number((index + 1) as f64))?;
    }
    advance(c)
}

fn advance(c: &mut Invocation<'_>) -> Step {
    c.phase = READ;
    c.cursor = c.cursor.checked_add(1).ok_or(StorageError::Limit)?;
    Ok(None)
}
