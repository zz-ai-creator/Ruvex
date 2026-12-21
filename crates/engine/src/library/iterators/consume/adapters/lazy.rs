//! A helper runs one protocol action per debit. A successful yield restores
//! suspended state. All failed advances exhaust the helper without retry.
use super::*;
mod batch;

const START: u64 = 0;
const YIELDED: u64 = 1;
const RUNNING: u64 = 2;
const FLATTEN: u8 = 27;
const OPEN_INNER: u8 = 28;
const INNER_METHOD: u8 = 29;
const OPEN_CONCAT: u8 = 30;
const CONCAT_METHOD: u8 = 31;

fn number(v: Slot) -> Result<f64, Failure> {
    let Value::Number(n) = v else {
        return Err(StorageError::Kind.into());
    };
    Ok(n)
}

fn operation(c: &Invocation<'_>) -> Result<Method, Failure> {
    let code =
        core::num::NonZeroU16::new(number(slot(c, TAG)?)? as u16).ok_or(StorageError::Kind)?;
    Method::resolve(code).ok_or(StorageError::Kind.into())
}

pub(super) fn end(c: &mut Invocation<'_>, h: Handle) -> Step {
    let done = result(c, Value::Undefined, true)?;
    c.heap.advance_iterator(h, None)?;
    Ok(done)
}

pub(super) fn emit(c: &mut Invocation<'_>, h: Handle, v: Slot) -> Step {
    let pair = result(c, v, false)?;
    save(c, CURRENT, Value::Undefined)?;
    c.heap.advance_iterator(h, Some(YIELDED))?;
    Ok(pair)
}

fn terminate(c: &mut Invocation<'_>, op: Method, h: Handle) -> Step {
    if op == IteratorConcat && matches!(c.heap.iterator_state(h)?, Some((_, _, START))) {
        return end(c, h);
    }
    let owner = object(slot(c, OWNER)?)?;
    if let Value::Object(inner) = slot(c, INNER)? {
        // The outer iterator is retained by the active helper while
        // unwinding the inner one. Its return must also run on failure.
        c.length = 1;
        close(c, inner, Value::Undefined, NORMAL)
    } else {
        close(c, owner, Value::Undefined, NORMAL)
    }
}

pub(super) fn resume(c: &mut Invocation<'_>, returning: bool) -> Step {
    let h = object(c.receiver)?;
    let Some((Iteration::Helper, fields, state)) = c.heap.iterator_state(h)? else {
        return Err(TYPE);
    };
    if joint::closing(c) {
        return joint::unwind(c, fields.map(|_| h));
    }
    if matches!(c.phase, CLOSING | CLOSED) {
        return unwind(c, h, fields);
    }
    let Some(record) = fields else {
        return result(c, Value::Undefined, true);
    };
    c.saved = Some(Value::Object(record));
    let op = operation(c)?;
    if matches!(op, IteratorZip | IteratorZipKeyed) {
        if c.phase == 0 {
            if state == RUNNING {
                return Err(TYPE);
            }
            if returning && state == START {
                c.heap.advance_iterator(h, None)?;
            } else {
                c.heap.advance_iterator(h, Some(RUNNING))?;
            }
            if returning {
                return joint::stop(c, None);
            }
            // Persist the running state before a row allocation can ask
            // for collection and a retry of the current service step.
            c.phase = joint::BEGIN_ROW;
            return Ok(None);
        }
        return joint::row(c, h, op == IteratorZipKeyed);
    }
    if c.phase == 0 {
        if state == RUNNING {
            return Err(TYPE);
        }
        if returning && state == START {
            if op == IteratorConcat {
                return end(c, h);
            }
            // A return before the first next completes *before* user cleanup.
            c.heap.advance_iterator(h, None)?;
            return close(c, object(slot(c, OWNER)?)?, Value::Undefined, NORMAL);
        }
        c.heap.advance_iterator(h, Some(RUNNING))?;
        if returning {
            return terminate(c, op, h);
        }
        c.phase = if state == START && op == IteratorConcat {
            OPEN_CONCAT
        } else {
            ADVANCE
        };
    }
    let fault = if let Some(failure) = c.callback_throw() {
        failure
    } else {
        match advance(c, h, op) {
            Err(Failure::Thrown(kind)) => Err(kind),
            Ok(None) => {
                c.catch_if_pending();
                return Ok(None);
            }
            other => return other,
        }
    };
    // Failures within a mapper, predicate or inner iterator close the
    // outer iterator. A failure reading the outer step itself does not.
    if matches!(c.phase, VISITED | FLATTEN | OPEN_INNER | INNER_METHOD)
        || matches!(slot(c, INNER)?, Value::Object(_))
    {
        return close_throw(c, object(slot(c, OWNER)?)?, fault);
    }
    c.heap.advance_iterator(h, None)?;
    Err(match fault {
        Ok(v) => c.rethrow(v),
        Err(kind) => Failure::Thrown(kind),
    })
}

fn unwind(c: &mut Invocation<'_>, h: Handle, fields: Option<Handle>) -> Step {
    let outcome = if c.cursor == NORMAL {
        c.callback_throw()
    } else {
        None
    };
    let failed = if outcome.is_some() {
        outcome
    } else {
        match cleanup(c) {
            Ok(None) => {
                if c.cursor == NORMAL {
                    c.catch_if_pending();
                }
                return Ok(None);
            }
            Ok(Some(_)) => None,
            Err(Failure::Thrown(kind)) => Some(Err(kind)),
            other => {
                if fields.is_some() {
                    c.heap.advance_iterator(h, None)?;
                }
                return other;
            }
        }
    };
    if c.length == 1 {
        c.length = 0;
        c.saved = Some(Value::Object(fields.ok_or(StorageError::Kind)?));
        let owner = object(slot(c, OWNER)?)?;
        return if let Some(e) = failed {
            close_throw(c, owner, e)
        } else {
            close(c, owner, Value::Undefined, NORMAL)
        };
    }
    if fields.is_some() {
        c.heap.advance_iterator(h, None)?;
    }
    match failed {
        Some(Ok(v)) => Err(c.rethrow(v)),
        Some(Err(kind)) => Err(Failure::Thrown(kind)),
        None => result(c, Value::Undefined, true),
    }
}

fn advance(c: &mut Invocation<'_>, h: Handle, op: Method) -> Step {
    let inner = matches!(slot(c, INNER)?, Value::Object(_));
    let arg = slot(c, ACC)?;
    match c.phase {
        batch::PUSH | batch::COPY | batch::PUBLISH | batch::LAST => return batch::step(c, h, op),
        OPEN_CONCAT => {
            let list = object(arg)?;
            let i = number(slot(c, INDEX)?)? as usize;
            if i >= c.heap.length(list)?.ok_or(StorageError::Kind)?.value as usize {
                return end(c, h);
            }
            let receiver = c
                .heap
                .own(list, &standard::decimal(i)?)?
                .ok_or(StorageError::Kind)?
                .value;
            let f = c
                .heap
                .own(list, &standard::decimal(i + 1)?)?
                .ok_or(StorageError::Kind)?
                .value;
            save(c, INDEX, Value::Number((i + 2) as f64))?;
            c.call_zero(object(f)?, receiver);
            c.phase = OPENED;
        }
        OPENED | OPEN_INNER => {
            let value = c.callback_result()?;
            object(value)?;
            save(c, CURRENT, value)?;
            c.phase = if c.phase == OPENED {
                CONCAT_METHOD
            } else {
                INNER_METHOD
            };
        }
        INNER_METHOD | CONCAT_METHOD => {
            let iter = slot(c, CURRENT)?;
            let Some(next) = c.descriptor_field(object(iter)?, "next")? else {
                return Ok(None);
            };
            let index = if c.phase == INNER_METHOD {
                INNER
            } else {
                OWNER
            };
            save(c, index, iter)?;
            save(c, index + 1, next.unwrap_or(Value::Undefined))?;
            save(c, CURRENT, Value::Undefined)?;
            c.phase = ADVANCE;
        }
        ADVANCE => {
            if op == IteratorTake && number(arg)? == 0. {
                return terminate(c, op, h);
            }
            let owner = slot(c, if inner { INNER } else { OWNER })?;
            let f = slot(c, if inner { INNER_NEXT } else { NEXT })?;
            c.call_zero(callable(c, f)?, owner);
            c.phase = RESULT;
        }
        RESULT => {
            let value = c.callback_result()?;
            object(value)?;
            save(c, CURRENT, value)?;
            c.phase = DONE;
        }
        DONE => {
            let step = object(slot(c, CURRENT)?)?;
            let Some(done) = c.descriptor_field(step, "done")? else {
                return Ok(None);
            };
            if done.is_some_and(|v| c.truthy(v)) {
                if inner {
                    save(c, INNER, Value::Undefined)?;
                    save(c, INNER_NEXT, Value::Undefined)?;
                    c.phase = ADVANCE;
                } else if matches!(op, IteratorChunks | IteratorWindows) {
                    return batch::exhausted(c, h);
                } else if op == IteratorConcat {
                    c.phase = OPEN_CONCAT;
                } else {
                    return end(c, h);
                }
            } else if op == IteratorDrop && number(arg)? > 0. {
                save(c, ACC, Value::Number(number(arg)? - 1.))?;
                c.phase = ADVANCE;
            } else {
                c.phase = VALUE;
            }
        }
        VALUE => {
            let step = object(slot(c, CURRENT)?)?;
            let Some(value) = c.descriptor_field(step, "value")? else {
                return Ok(None);
            };
            let v = value.unwrap_or(Value::Undefined);
            if matches!(op, IteratorWindows | IteratorChunks) {
                save(c, CURRENT, v)?;
                c.phase = batch::PUSH;
                return Ok(None);
            }
            if inner || matches!(op, IteratorTake | IteratorDrop | IteratorConcat) {
                let reply = emit(c, h, v)?;
                if op == IteratorTake {
                    save(c, ACC, Value::Number(number(arg)? - 1.))?;
                }
                return Ok(reply);
            }
            let i = slot(c, INDEX)?;
            save(c, INDEX, Value::Number(number(i)? + 1.))?;
            save(c, CURRENT, v)?;
            c.call_two(object(arg)?, Value::Undefined, [v, i]);
            c.phase = VISITED;
        }
        VISITED => {
            let v = c.callback_result()?;
            match op {
                IteratorFilter if !c.truthy(v) => c.phase = ADVANCE,
                IteratorFilter => return emit(c, h, slot(c, CURRENT)?),
                IteratorMap => return emit(c, h, v),
                IteratorFlatMap => {
                    object(v)?;
                    save(c, CURRENT, v)?;
                    c.phase = FLATTEN;
                }
                _ => return Err(StorageError::Kind.into()),
            }
        }
        FLATTEN => {
            let v = slot(c, CURRENT)?;
            let key = c
                .heap
                .well_known(&b"iterator".map(u16::from))?
                .ok_or(StorageError::Kind)?;
            let Some(method) = c.symbol_field(object(v)?, v, key)? else {
                return Ok(None);
            };
            match method {
                None | Some(Value::Null | Value::Undefined) => c.phase = INNER_METHOD,
                Some(f) => {
                    c.call_zero(callable(c, f)?, v);
                    c.phase = OPEN_INNER;
                }
            }
        }
        _ => return Err(StorageError::Kind.into()),
    }
    Ok(None)
}
