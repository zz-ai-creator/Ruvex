//! Chunks transfer their array to the caller. Windows retain a private
//! circular buffer and copy one element per debit into each fresh output.
use super::*;

pub(super) const PUSH: u8 = 32;
pub(super) const COPY: u8 = 33;
pub(super) const PUBLISH: u8 = 34;
pub(super) const LAST: u8 = 35;
const BUFFER: u8 = INNER_NEXT;

pub(super) fn exhausted(c: &mut Invocation<'_>, h: Handle) -> Step {
    if slot(c, PARTIAL)? == Value::Boolean(true)
        && let Value::Object(buf) = slot(c, BUFFER)?
        && f64::from(c.heap.length(buf)?.ok_or(StorageError::Kind)?.value) < number(slot(c, ACC)?)?
    {
        c.output = Some(buf);
        c.phase = LAST;
        Ok(None)
    } else {
        end(c, h)
    }
}

pub(super) fn step(c: &mut Invocation<'_>, h: Handle, op: Method) -> Step {
    let size = number(slot(c, ACC)?)? as u32;
    let start = number(slot(c, INDEX)?)? as u32;
    match c.phase {
        PUSH => {
            let buf = if let Value::Object(buf) = slot(c, BUFFER)? {
                buf
            } else {
                let buf = c.heap.array()?;
                save(c, BUFFER, Value::Object(buf))?;
                buf
            };
            let len = c.heap.length(buf)?.ok_or(StorageError::Kind)?.value;
            let value = slot(c, CURRENT)?;
            if len < size {
                standard::append(c.heap, buf, value)?;
                if len + 1 < size {
                    c.phase = ADVANCE;
                    return Ok(None);
                }
            } else {
                if !c.heap.replace_index(buf, start, value)? {
                    return Err(StorageError::Kind.into());
                }
                save(c, INDEX, Value::Number(f64::from((start + 1) % size)))?;
            }
            if op == IteratorChunks {
                c.output = Some(buf);
                c.phase = PUBLISH;
            } else {
                c.cursor = 0;
                c.output = None;
                c.phase = COPY;
            }
        }
        COPY => {
            let out = match c.output {
                Some(out) => out,
                None => {
                    let a = c.heap.array()?;
                    c.output = Some(a);
                    a
                }
            };
            let buf = object(slot(c, BUFFER)?)?;
            let index = ((u64::from(start) + c.cursor as u64) % u64::from(size)) as u32;
            let v = c.heap.direct_index(buf, index)?.ok_or(StorageError::Kind)?;
            standard::append(c.heap, out, v)?;
            c.cursor += 1;
            if c.cursor == size as usize {
                c.phase = PUBLISH;
            }
        }
        PUBLISH => {
            let v = Value::Object(c.output.ok_or(StorageError::Kind)?);
            let result = emit(c, h, v)?;
            if op == IteratorChunks {
                save(c, BUFFER, Value::Undefined)?;
            }
            return Ok(result);
        }
        LAST => {
            let reply = result(c, Value::Object(c.output.ok_or(StorageError::Kind)?), false)?;
            c.heap.advance_iterator(h, None)?;
            return Ok(reply);
        }
        _ => return Err(StorageError::Kind.into()),
    }
    Ok(None)
}
