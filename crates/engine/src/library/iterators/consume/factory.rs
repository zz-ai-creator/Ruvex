//! Array.from and Array.of construct the result before populating it. A
//! constructor can return an arbitrary object and observe every later write.
//! Keep the iterator method alive across construction and preserve the
//! original array-like length across observable index reads and callbacks.
use super::*;

pub(super) const MAX_LENGTH: u64 = (1 << 53) - 1;
const METHOD: u8 = 1;
const LENGTH: u8 = 2;
const TO_LENGTH: u8 = 3;
const CONSTRUCTED: u8 = 4;
const OPEN: u8 = 5;
const READ: u8 = 6;
const MAPPED: u8 = 7;
const CONVERT: u8 = 8;
const FINISH: u8 = 9;
const RETURN: u8 = 10;

// The iterator consumer uses the same index in c.length. The cursor is
// available until cleanup, which takes ownership of it for the completion.
const ITERABLE: usize = 0;
const ARRAY_LIKE: usize = 1;
const ITEMS: usize = 2;

pub(in crate::library) fn array_factory(c: &mut Invocation<'_>, op: Method, source: Slot) -> Step {
    match c.phase {
        0 if op == ArrayOf => {
            c.cursor = ITEMS;
            construct(c, Some(c.count.into()))
        }
        0 => {
            let mapper = c.argument(1)?;
            if mapper != Value::Undefined {
                callable(c, mapper)?;
            }
            standard::install_global(c.heap, &b"Symbol".map(u16::from))?;
            c.phase = METHOD;
            Ok(None)
        }
        METHOD => {
            let Some(method) = iterator_method(c, source)? else {
                return Ok(None);
            };
            if matches!(method, Value::Null | Value::Undefined) {
                let base = match source {
                    Value::Object(h) => h,
                    v => object(wrappers::wrap(c, v)?.ok_or(StorageError::Kind)?)?,
                };
                record(c, base)?;
                c.cursor = ARRAY_LIKE;
                c.phase = LENGTH;
                Ok(None)
            } else {
                callable(c, method)?;
                c.saved = Some(method);
                c.cursor = ITERABLE;
                construct(c, None)
            }
        }
        LENGTH => {
            let Some(v) = c.read_from(slot(c, OWNER)?, None)? else {
                return Ok(None);
            };
            save(c, NEXT, v)?;
            c.phase = TO_LENGTH;
            Ok(None)
        }
        TO_LENGTH => {
            let Some(n) = c.number_step(slot(c, NEXT)?)? else {
                return Ok(None);
            };
            let n = (n as u64).min(MAX_LENGTH);
            save(c, NEXT, Value::Number(n as f64))?;
            construct(c, Some(n))
        }
        CONSTRUCTED => {
            c.output = Some(object(c.callback_result()?)?);
            ready(c)
        }
        OPEN => {
            let method = object(c.saved.take().ok_or(StorageError::Kind)?)?;
            c.call_zero(method, source);
            c.phase = OPENED;
            Ok(None)
        }
        READ => {
            let v = if c.cursor == ITEMS {
                if c.length == u64::from(c.count) {
                    return complete(c);
                }
                c.argument(c.length as u32)?
            } else {
                let Value::Number(n) = slot(c, NEXT)? else {
                    return Err(StorageError::Kind.into());
                };
                if c.length == n as u64 {
                    return complete(c);
                }
                let Some(v) = c.read_from(slot(c, OWNER)?, Some(c.length))? else {
                    return Ok(None);
                };
                v
            };
            accept(c, v)
        }
        MAPPED => {
            if let Some(e) = c.callback_throw() {
                return close_throw(c, object(slot(c, OWNER)?)?, e);
            }
            let value = c.callback_result()?;
            define(c, value)
        }
        CONVERT => {
            if let Some(e) = c.callback_throw() {
                return close_throw(c, object(slot(c, OWNER)?)?, e);
            }
            let value = if c.cursor == ITEMS {
                c.argument(c.length as u32)?
            } else {
                slot(c, CURRENT)?
            };
            define(c, value)
        }
        FINISH => {
            if c.finish_length(c.output.ok_or(StorageError::Kind)?, c.length)? {
                c.phase = RETURN;
            }
            Ok(None)
        }
        RETURN => Ok(Some(Value::Object(c.output.ok_or(StorageError::Kind)?))),
        OPENED | CAPTURE | ADVANCE | RESULT | DONE | VALUE | CLOSING | CLOSED => run(c, op, source),
        _ => Err(StorageError::Kind.into()),
    }
}

fn construct(c: &mut Invocation<'_>, length: Option<u64>) -> Step {
    if let Value::Object(h) = c.receiver {
        if c.is_constructor(h)? {
            match length {
                Some(len) => c.construct_one(h, Value::Number(len as f64)),
                None => c.construct_zero(h),
            }
            c.phase = CONSTRUCTED;
            return Ok(None);
        }
    }
    c.output = Some(array_result::allocate(c, length.unwrap_or(0))?);
    ready(c)
}

fn ready(c: &mut Invocation<'_>) -> Step {
    let output = c.output.ok_or(StorageError::Kind)?;
    if c.protected_global(output) {
        return Err(UNKNOWN);
    }
    c.phase = if c.cursor == ITERABLE { OPEN } else { READ };
    Ok(None)
}

pub(super) fn complete(c: &mut Invocation<'_>) -> Step {
    c.phase = FINISH;
    c.saved = None;
    Ok(None)
}

pub(super) fn accept(c: &mut Invocation<'_>, v: Slot) -> Step {
    if c.cursor != ITEMS {
        let mapper = c.argument(1)?;
        if mapper != Value::Undefined {
            c.call_two(
                callable(c, mapper)?,
                c.argument(2)?,
                [v, Value::Number(c.length as f64)],
            );
            if c.cursor == ITERABLE {
                c.catch_callback();
            }
            c.phase = MAPPED;
            return Ok(None);
        }
    }
    define(c, v)
}

fn define(c: &mut Invocation<'_>, v: Slot) -> Step {
    let output = c.output.ok_or(StorageError::Kind)?;
    let resuming = c.phase == CONVERT;
    if !resuming && c.cursor != ITEMS && c.heap.is_indexed(output)? {
        save(c, CURRENT, v)?;
    }
    match array_result::define(c, output, c.length, v, resuming) {
        Ok(true) => {
            c.length += 1;
            c.phase = if c.cursor == ITERABLE { ADVANCE } else { READ };
            Ok(None)
        }
        Ok(false) => {
            if c.cursor == ITERABLE {
                c.catch_if_pending()
            }
            c.phase = CONVERT;
            Ok(None)
        }
        Err(Failure::Thrown(kind)) if c.cursor == ITERABLE => {
            error(c, object(slot(c, OWNER)?)?, kind)
        }
        Err(e) => Err(e),
    }
}
