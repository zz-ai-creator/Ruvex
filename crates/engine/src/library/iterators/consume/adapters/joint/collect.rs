//! Capture input records before publishing the helper. The outer iterator
//! closes on a failed inner acquisition, never on failure of its own step.
use super::*;

const OUTER: u8 = 5;
const OUTER_NEXT: u8 = 6;
const STEP: u8 = 7;
const NAME: u8 = 8;
const PADDING: u8 = 9;

const MODE: u8 = 1;
const OPTIONS: u8 = 2;
const INPUT: u8 = 3;
const OPEN: u8 = 4;
const CAPTURE_OUTER: u8 = 5;
const PULL: u8 = 6;
const RECEIVED: u8 = 7;
const CHECK: u8 = 8;
const READ: u8 = 9;
const FLATTEN: u8 = 10;
const OPEN_COLUMN: u8 = 11;
const CAPTURE_COLUMN: u8 = 12;
const PAD_KEY: u8 = 13;
const PAD_READ: u8 = 14;
const PAD_CLOSE: u8 = 15;
const PAD_CLOSED: u8 = 16;
const READY: u8 = 17;

pub(in super::super) fn create(c: &mut Invocation<'_>, op: Method, source: Slot) -> Step {
    if closing(c) {
        return unwind(c, None);
    }
    if c.phase == 0 {
        object(source)?;
        standard::install_global(c.heap, &b"Symbol".map(u16::from))?;
        let list = c.heap.array()?;
        scratch::begin(c, list)?;
        save(c, ACC, SHORTEST)?;
        save(c, PADDING, Value::Undefined)?;
        c.phase = MODE;
    }
    let fault = if let Some(e) = c.callback_throw() {
        e
    } else {
        match acquire_step(c, op, source) {
            Ok(None) => {
                c.catch_if_pending();
                return Ok(None);
            }
            Err(Failure::Thrown(kind)) => Err(kind),
            other => return other,
        }
    };
    let outer = if op == IteratorZip && matches!(c.phase, FLATTEN | OPEN_COLUMN | CAPTURE_COLUMN) {
        Some(object(slot(c, OUTER)?)?)
    } else {
        None
    };
    close_all(c, Some(fault), outer)
}

fn acquire_step(c: &mut Invocation<'_>, op: Method, source: Slot) -> Step {
    let keyed = op == IteratorZipKeyed;
    match c.phase {
        READY => return publish(c, op),
        MODE => {
            let options = c.argument(1)?;
            if options != Value::Undefined {
                let Some(mode) = c.descriptor_field(object(options)?, "mode")? else {
                    return Ok(None);
                };
                let choice = match mode {
                    None | Some(Value::Undefined) => SHORTEST,
                    Some(v) => {
                        let name = c.string_units(v).ok_or(TYPE)?;
                        if name == b"shortest".map(u16::from) {
                            SHORTEST
                        } else if name == b"strict".map(u16::from) {
                            STRICT
                        } else if name == b"longest".map(u16::from) {
                            LONGEST
                        } else {
                            return Err(TYPE);
                        }
                    }
                };
                save(c, ACC, choice)?;
            }
            c.phase = if slot(c, ACC)? == LONGEST {
                OPTIONS
            } else {
                INPUT
            };
        }
        OPTIONS => {
            let Some(pad) = c.descriptor_field(object(c.argument(1)?)?, "padding")? else {
                return Ok(None);
            };
            if let Some(v) = pad
                && v != Value::Undefined
            {
                object(v)?;
                save(c, PADDING, v)?;
            }
            c.phase = INPUT;
        }
        INPUT if keyed => enumerable::start(c, source)?,
        INPUT | OPEN | CAPTURE_OUTER | PULL | RECEIVED | CHECK | READ => {
            return outer_step(c, source);
        }
        FLATTEN => {
            let input = slot(c, CURRENT)?;
            object(input)?;
            let Some(method) = iterator_method(c, input)? else {
                return Ok(None);
            };
            if matches!(method, Value::Null | Value::Undefined) {
                c.phase = CAPTURE_COLUMN;
            } else {
                c.call_zero(callable(c, method)?, input);
                c.phase = OPEN_COLUMN;
            }
        }
        OPEN_COLUMN => {
            let v = c.callback_result()?;
            object(v)?;
            save(c, CURRENT, v)?;
            c.phase = CAPTURE_COLUMN;
        }
        CAPTURE_COLUMN => {
            let item = slot(c, CURRENT)?;
            let Some(next) = c.descriptor_field(object(item)?, "next")? else {
                return Ok(None);
            };
            let key = if keyed {
                slot(c, NAME)?
            } else {
                Value::Undefined
            };
            let list = columns(c)?;
            // A storage retry may have committed a prefix of this record.
            // No guest call can observe the incomplete private array.
            let written = (size(c)? % WIDTH) as usize;
            for v in [
                item,
                next.unwrap_or(Value::Undefined),
                key,
                Value::Undefined,
            ]
            .into_iter()
            .skip(written)
            {
                standard::append(c.heap, list, v)?;
            }
            save(c, CURRENT, Value::Undefined)?;
            c.phase = if keyed { enumerable::WALK } else { PULL };
        }
        PAD_KEY => {
            if c.cursor == size(c)? as usize {
                return ready(c);
            }
            let f = standard::internal_method(c.heap, ReflectGet)?;
            c.call_two(f, Value::Undefined, [slot(c, PADDING)?, read(c, KEY)?]);
            c.phase = PAD_READ;
        }
        PAD_READ => {
            let value = c.callback_result()?;
            set(c, PAD, value)?;
            c.cursor += WIDTH as usize;
            c.phase = PAD_KEY;
        }
        PAD_CLOSE | PAD_CLOSED => {
            if return_step(c, object(slot(c, OUTER)?)?, PAD_CLOSED)? {
                return ready(c);
            }
        }
        _ if keyed => match enumerable::next(c, source, true)? {
            enumerable::Item::Pending | enumerable::Item::Pair(_, Value::Undefined) => {}
            enumerable::Item::Pair(k, v) => {
                save(c, NAME, k)?;
                save(c, CURRENT, v)?;
                c.phase = FLATTEN;
            }
            enumerable::Item::End => return padding(c, op),
        },
        _ => return Err(StorageError::Kind.into()),
    }
    Ok(None)
}

fn padding(c: &mut Invocation<'_>, op: Method) -> Step {
    if slot(c, PADDING)? == Value::Undefined {
        return ready(c);
    }
    c.cursor = 0;
    c.length = 1;
    c.phase = if op == IteratorZip { INPUT } else { PAD_KEY };
    Ok(None)
}

// Padding uses the same iterator protocol as the outer positional input,
// but stops after one value per column and closes a still-open iterator.
fn outer_step(c: &mut Invocation<'_>, source: Slot) -> Step {
    let padding_input = c.length != 0;
    match c.phase {
        INPUT => {
            let v = if padding_input {
                slot(c, PADDING)?
            } else {
                source
            };
            let Some(f) = iterator_method(c, v)? else {
                return Ok(None);
            };
            c.call_zero(callable(c, f)?, v);
            c.phase = OPEN;
        }
        OPEN => {
            let v = c.callback_result()?;
            object(v)?;
            save(c, OUTER, v)?;
            c.phase = CAPTURE_OUTER;
        }
        CAPTURE_OUTER => {
            let Some(next) = c.descriptor_field(object(slot(c, OUTER)?)?, "next")? else {
                return Ok(None);
            };
            save(c, OUTER_NEXT, next.unwrap_or(Value::Undefined))?;
            c.phase = PULL;
        }
        PULL => {
            if padding_input && c.cursor == size(c)? as usize {
                c.phase = PAD_CLOSE;
            } else {
                c.call_zero(callable(c, slot(c, OUTER_NEXT)?)?, slot(c, OUTER)?);
                c.phase = RECEIVED;
            }
        }
        RECEIVED => {
            let step = c.callback_result()?;
            object(step)?;
            save(c, STEP, step)?;
            c.phase = CHECK;
        }
        CHECK => {
            let Some(done) = c.descriptor_field(object(slot(c, STEP)?)?, "done")? else {
                return Ok(None);
            };
            if done.is_some_and(|v| c.truthy(v)) {
                return if padding_input {
                    ready(c)
                } else {
                    padding(c, IteratorZip)
                };
            }
            c.phase = READ;
        }
        READ => {
            let Some(item) = c.descriptor_field(object(slot(c, STEP)?)?, "value")? else {
                return Ok(None);
            };
            let v = item.unwrap_or(Value::Undefined);
            if padding_input {
                set(c, PAD, v)?;
                c.cursor += WIDTH as usize;
                c.phase = PULL;
            } else {
                save(c, CURRENT, v)?;
                c.phase = FLATTEN;
            }
        }
        _ => return Err(StorageError::Kind.into()),
    }
    Ok(None)
}

fn ready(c: &mut Invocation<'_>) -> Step {
    c.phase = READY;
    Ok(None)
}

fn publish(c: &mut Invocation<'_>, op: Method) -> Step {
    for field in [STEP, NAME, PADDING] {
        save(c, field, Value::Undefined)?;
    }
    let mode = slot(c, ACC)?;
    let reply = build(c, op, mode)?;
    save(c, INDEX, Value::Number(f64::from(size(c)? / WIDTH)))?;
    Ok(reply)
}
