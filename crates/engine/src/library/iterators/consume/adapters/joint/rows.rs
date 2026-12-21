//! One iterator step per column. Strict mode probes only done for the
//! remaining inputs when the first input ends, never their value getters.
use super::*;

const FINISHED: u8 = 33;

fn retire(c: &mut Invocation<'_>) -> Result<bool, Failure> {
    set(c, ITER, Value::Undefined)?;
    set(c, METHOD, Value::Undefined)?;
    let Value::Number(open) = slot(c, INDEX)? else {
        return Err(StorageError::Kind.into());
    };
    save(c, INDEX, Value::Number(open - 1.))?;
    Ok(open == 1.)
}

pub(in super::super) fn row(c: &mut Invocation<'_>, h: Handle, keyed: bool) -> Step {
    if c.phase == FINISHED {
        return lazy::end(c, h);
    }
    if c.phase == BEGIN_ROW {
        if size(c)? == 0 {
            return lazy::end(c, h);
        }
        let out = if keyed {
            let obj = c.heap.object()?;
            c.heap.set_prototype(obj, Prototype::Null)?;
            obj
        } else {
            c.heap.array()?
        };
        c.output = Some(out);
        c.phase = ADVANCE;
    }
    let fault = if let Some(e) = c.callback_throw() {
        e
    } else {
        match step(c, h, keyed) {
            Ok(None) => {
                c.catch_if_pending();
                return Ok(None);
            }
            Err(Failure::Thrown(kind)) => Err(kind),
            other => return other,
        }
    };
    // A source whose own step failed must not receive return().
    retire(c)?;
    stop(c, Some(fault))
}

fn step(c: &mut Invocation<'_>, h: Handle, keyed: bool) -> Step {
    let out = c.output.ok_or(StorageError::Kind)?;
    let value = match c.phase {
        ADVANCE => {
            if c.cursor == size(c)? as usize {
                return lazy::emit(c, h, Value::Object(out));
            }
            let input = read(c, ITER)?;
            if input != Value::Undefined {
                c.call_zero(callable(c, read(c, METHOD)?)?, input);
                c.phase = RESULT;
                return Ok(None);
            }
            read(c, PAD)?
        }
        RESULT => {
            let result = c.callback_result()?;
            object(result)?;
            save(c, CURRENT, result)?;
            c.phase = DONE;
            return Ok(None);
        }
        DONE => {
            let Some(done) = c.descriptor_field(object(slot(c, CURRENT)?)?, "done")? else {
                return Ok(None);
            };
            if !done.is_some_and(|v| c.truthy(v)) {
                if c.length != 0 {
                    return stop(c, Some(Err(Exception::TypeError)));
                }
                c.phase = VALUE;
                return Ok(None);
            }
            let last = retire(c)?;
            let mode = slot(c, ACC)?;
            if mode == SHORTEST {
                return stop(c, None);
            }
            if mode == STRICT {
                if c.cursor != 0 && c.length == 0 {
                    return stop(c, Some(Err(Exception::TypeError)));
                }
                c.length = 1;
                c.cursor += WIDTH as usize;
            }
            // Retiring a column changes the live count. Materialize the
            // padding or completion on a fresh, independently retryable step.
            c.phase = if last { FINISHED } else { ADVANCE };
            return Ok(None);
        }
        VALUE => {
            let Some(v) = c.descriptor_field(object(slot(c, CURRENT)?)?, "value")? else {
                return Ok(None);
            };
            v.unwrap_or(Value::Undefined)
        }
        _ => return Err(StorageError::Kind.into()),
    };
    if keyed {
        let name = c.name_step(read(c, KEY)?)?.ok_or(StorageError::Kind)?;
        if !c.heap.define_key(out, name, Data::ordinary(value), false)? {
            return Err(StorageError::Kind.into());
        }
    } else {
        standard::append(c.heap, out, value)?;
    }
    c.cursor += WIDTH as usize;
    c.phase = ADVANCE;
    Ok(None)
}
