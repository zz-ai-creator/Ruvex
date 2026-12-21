//! Record construction shares acquisition, advancement and closing with the
//! other consumers. Only failures after a successful step close the input.
use super::*;
use ruvex_heap::{Member, Prototype};

const KEY: u8 = 1;
const ENTRY_VALUE: u8 = 2;
const GROUP: u8 = 3;
const CONVERT: u8 = 4;
const NAME: u8 = 4;

pub(in crate::library) fn objects(c: &mut Invocation<'_>, op: Method, source: Slot) -> Step {
    if c.phase == 0 {
        if matches!(source, Value::Null | Value::Undefined) {
            return Err(TYPE);
        }
        let out = c.heap.object()?;
        if op == ObjectGroupBy {
            callable(c, c.argument(1)?)?;
            c.heap.set_prototype(out, Prototype::Null)?;
        }
        c.output = Some(out);
        standard::install_global(c.heap, &b"Symbol".map(u16::from))?;
        c.phase = SOURCE;
    }
    if !matches!(c.phase, KEY | ENTRY_VALUE | GROUP | CONVERT) {
        return run(c, op, source);
    }
    let owner = object(slot(c, OWNER)?)?;
    if let Some(e) = c.callback_throw() {
        return close_throw(c, owner, e);
    }
    match entry(c, op) {
        Ok(None) => {
            c.catch_if_pending();
            Ok(None)
        }
        Err(Failure::Thrown(kind)) => error(c, owner, kind),
        other => other,
    }
}

pub(super) fn accept(c: &mut Invocation<'_>, op: Method, item: Slot) -> Step {
    save(c, CURRENT, item)?;
    if op == ObjectGroupBy {
        c.call_two(
            object(c.argument(1)?)?,
            Value::Undefined,
            [item, Value::Number(c.length as f64)],
        );
        c.catch_callback();
        c.phase = GROUP;
    } else if matches!(item, Value::Object(_)) {
        c.phase = KEY;
    } else {
        return error(c, object(slot(c, OWNER)?)?, Exception::TypeError);
    }
    Ok(None)
}

fn entry(c: &mut Invocation<'_>, op: Method) -> Step {
    match c.phase {
        KEY | ENTRY_VALUE => {
            let i = u64::from(c.phase == ENTRY_VALUE);
            let Some(v) = c.read_from(slot(c, CURRENT)?, Some(i))? else {
                return Ok(None);
            };
            if i == 0 {
                save(c, NAME, v)?;
                c.phase = ENTRY_VALUE;
            } else {
                save(c, CURRENT, v)?;
                c.phase = CONVERT;
            }
        }
        GROUP => {
            let k = c.callback_result()?;
            save(c, NAME, k)?;
            c.phase = CONVERT;
        }
        CONVERT => {
            let Some(k) = c.name_step(slot(c, NAME)?)? else {
                return Ok(None);
            };
            let out = c.output.ok_or(StorageError::Kind)?;
            let value = slot(c, CURRENT)?;
            if op == ObjectGroupBy {
                // The null-prototype result stays private until exhaustion.
                let bucket = match c.heap.observed_key(out, &k)? {
                    None => {
                        let list = c.heap.array()?;
                        if !c
                            .heap
                            .define_key(out, k, Data::ordinary(Value::Object(list)), false)?
                        {
                            return Err(StorageError::Kind.into());
                        }
                        list
                    }
                    Some(Data {
                        value: Member::Value(Value::Object(h)),
                        ..
                    }) => h,
                    _ => return Err(StorageError::Kind.into()),
                };
                standard::append(c.heap, bucket, value)?;
            } else if !c.heap.define_key(out, k, Data::ordinary(value), false)? {
                return Err(StorageError::Kind.into());
            }
            save(c, NAME, Value::Undefined)?;
            save(c, CURRENT, Value::Undefined)?;
            c.length = c.length.saturating_add(1);
            c.phase = ADVANCE;
        }
        _ => return Err(StorageError::Kind.into()),
    }
    Ok(None)
}
