//! TypedArray.from exhausts iterables before constructing a result. Array-like
//! inputs instead interleave reads, mapping, conversion and writes.
use super::*;
use scratch::{save, slot};

const LENGTH: u8 = 32;
const CONVERT_LENGTH: u8 = 40;
const CREATED: u8 = 48;
const READ: u8 = 49;
const MAPPED: u8 = 50;
const WRITE: u8 = 56;

fn construct(c: &mut Invocation<'_>, ctor: Handle, n: u64) -> Step {
    c.length = n;
    c.cursor = 0;
    c.output = None;
    c.construct_one(ctor, Value::Number(n as f64));
    c.phase = CREATED;
    Ok(None)
}

pub(super) fn call(c: &mut Invocation<'_>, first: Slot, method: Method) -> Step {
    let ctor = object(c.receiver)?;
    let mapper = if method == TypedFrom {
        c.argument(1)?
    } else {
        Value::Undefined
    };
    if c.phase == 0 {
        if !c.is_constructor(ctor)?
            || (mapper != Value::Undefined && !c.heap.is_callable(object(mapper)?)?)
        {
            return Err(TYPE);
        }
        if method == TypedOf {
            scratch::begin(c, ctor)?;
            return construct(c, ctor, c.count.into());
        }
    }
    if c.phase < LENGTH {
        let Some(values) = iterators::consume::iterable_list(c, first)? else {
            return Ok(None);
        };
        if let Value::Object(list) = values {
            let n = c.heap.length(list)?.ok_or(TYPE)?.value;
            scratch::begin(c, list)?;
            return construct(c, ctor, n.into());
        }
        let owner = match first {
            Value::Object(h) => h,
            v => object(wrappers::wrap(c, v)?.ok_or(StorageError::Kind)?)?,
        };
        scratch::begin(c, owner)?;
        c.phase = LENGTH;
    }
    match c.phase {
        LENGTH => {
            let Some(length) = c.read_from(slot(c, 0)?, None)? else {
                return Ok(None);
            };
            save(c, 1, length)?;
            c.phase = CONVERT_LENGTH;
        }
        CONVERT_LENGTH..CREATED => {
            c.phase -= CONVERT_LENGTH;
            let Some(n) = c.number_step(slot(c, 1)?)? else {
                c.phase += CONVERT_LENGTH;
                return Ok(None);
            };
            return construct(c, ctor, (n as u64).min((1 << 53) - 1));
        }
        CREATED => {
            let dest = object(c.callback_result()?)?;
            if c.heap.element(dest)?.is_none()
                || c.heap.immutable_view(dest)?
                || (c.heap.element_count(dest)?.ok_or(TYPE)? as u64) < c.length
            {
                return Err(TYPE);
            }
            c.output = Some(dest);
            c.phase = READ;
        }
        READ => {
            if c.cursor as u64 == c.length {
                return Ok(Some(Value::Object(c.output.ok_or(StorageError::Kind)?)));
            }
            let item = if method == TypedOf {
                c.argument(c.cursor as u32)?
            } else {
                let Some(v) = c.read_from(slot(c, 0)?, Some(c.cursor as u64))? else {
                    return Ok(None);
                };
                v
            };
            if mapper != Value::Undefined {
                c.call_two(
                    object(mapper)?,
                    c.argument(2)?,
                    [item, Value::Number(c.cursor as f64)],
                );
                c.phase = MAPPED;
            } else {
                save(c, 1, item)?;
                c.phase = WRITE;
            }
        }
        MAPPED => {
            let result = c.callback_result()?;
            save(c, 1, result)?;
            c.phase = WRITE;
        }
        WRITE.. => {
            let dest = c.output.ok_or(StorageError::Kind)?;
            let kind = c.heap.element(dest)?.ok_or(TYPE)?;
            c.phase -= WRITE;
            let Some(value) = c.element_step(kind, slot(c, 1)?)? else {
                c.phase += WRITE;
                return Ok(None);
            };
            c.heap.write_indexed(dest, c.cursor as u32, value)?;
            c.cursor += 1;
            c.phase = READ;
        }
        _ => return Err(StorageError::Kind.into()),
    }
    Ok(None)
}
