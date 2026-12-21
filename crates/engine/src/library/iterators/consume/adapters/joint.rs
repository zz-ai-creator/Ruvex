//! Joint iterators capture input methods eagerly but only pull a row on
//! demand. The flat private array has one record per input position, even
//! when several positions use the very same iterator object.
use super::*;

mod collect;
pub(super) use collect::create;
mod rows;
pub(super) use rows::row;

pub(super) const BEGIN_ROW: u8 = 32;
const ITER: u32 = 0;
const METHOD: u32 = 1;
const KEY: u32 = 2;
const PAD: u32 = 3;
const WIDTH: u32 = 4;

const SHORTEST: Slot = Value::Number(0.);
const LONGEST: Slot = Value::Number(1.);
const STRICT: Slot = Value::Number(2.);

fn columns(c: &Invocation<'_>) -> Result<Handle, Failure> {
    object(slot(c, OWNER)?)
}

fn size(c: &Invocation<'_>) -> Result<u32, Failure> {
    Ok(c.heap.length(columns(c)?)?.ok_or(StorageError::Kind)?.value)
}

fn read(c: &Invocation<'_>, offset: u32) -> Result<Slot, Failure> {
    Ok(c.heap
        .direct_index(columns(c)?, c.cursor as u32 + offset)?
        .ok_or(StorageError::Kind)?)
}

fn set(c: &mut Invocation<'_>, offset: u32, v: Slot) -> Result<(), Failure> {
    if !c
        .heap
        .replace_index(columns(c)?, c.cursor as u32 + offset, v)?
    {
        return Err(StorageError::Kind.into());
    }
    Ok(())
}

type Fault = Result<Slot, Exception>;

const SELECT: u8 = 70;
const GET_RETURN: u8 = 71;
const CALLED: u8 = 72;

pub(super) fn closing(c: &Invocation<'_>) -> bool {
    matches!(c.phase, SELECT | GET_RETURN | CALLED)
}

fn preserve(c: &mut Invocation<'_>, failure: Fault) {
    if c.cursor == NORMAL {
        match failure {
            Ok(v) => {
                c.saved = Some(v);
                c.cursor = THROW;
            }
            Err(kind) => c.cursor = BUILTIN + kind as usize,
        }
    }
}

// Free the partial row and all acquisition scratch. The column array and
// optional outer source remain traced independently of the helper, which
// may already be exhausted by a return before the first next.
fn close_all(c: &mut Invocation<'_>, failure: Option<Fault>, outer: Option<Handle>) -> Step {
    c.prototype = Some(columns(c)?);
    c.length = u64::from(size(c)?);
    c.output = outer;
    c.saved = Some(Value::Undefined);
    c.cursor = NORMAL;
    if let Some(failure) = failure {
        preserve(c, failure);
    }
    c.phase = SELECT;
    Ok(None)
}

pub(super) fn stop(c: &mut Invocation<'_>, failure: Option<Fault>) -> Step {
    close_all(c, failure, None)
}

fn return_step(c: &mut Invocation<'_>, owner: Handle, called: u8) -> Result<bool, Failure> {
    if c.phase == called {
        object(c.callback_result()?)?;
        return Ok(true);
    }
    let Some(method) = c.descriptor_field(owner, "return")? else {
        return Ok(false);
    };
    if let Some(v) = method
        && !matches!(v, Value::Null | Value::Undefined)
    {
        c.call_zero(callable(c, v)?, Value::Object(owner));
        c.phase = called;
        return Ok(false);
    }
    Ok(true)
}

/// Close all live entries in reverse acquisition order. Preserve the first
/// abrupt completion even if a later return getter or method also throws.
pub(super) fn unwind(c: &mut Invocation<'_>, helper: Option<Handle>) -> Step {
    let item = if c.length > 0 {
        let offset = (c.length as u32) - WIDTH;
        c.heap
            .direct_index(c.prototype.ok_or(StorageError::Kind)?, offset)?
            .ok_or(StorageError::Kind)?
    } else if let Some(input) = c.output {
        Value::Object(input)
    } else {
        if let Some(h) = helper {
            c.heap.advance_iterator(h, None)?;
        }
        finish(c)?;
        return result(c, Value::Undefined, true);
    };
    if let Value::Object(h) = item {
        if let Some(e) = c.callback_throw() {
            preserve(c, e);
        } else {
            if c.phase == SELECT {
                c.phase = GET_RETURN;
            }
            match return_step(c, h, CALLED) {
                Ok(false) => {
                    c.catch_if_pending();
                    return Ok(None);
                }
                Ok(true) => {}
                Err(Failure::Thrown(kind)) => preserve(c, Err(kind)),
                Err(e) => return Err(e),
            }
        }
    }
    if c.length > 0 {
        c.length -= u64::from(WIDTH);
    } else {
        c.output = None;
    }
    c.phase = SELECT;
    Ok(None)
}
