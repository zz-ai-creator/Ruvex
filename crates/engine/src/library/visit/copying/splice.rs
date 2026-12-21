//! Move a tail in overlap-safe order. Advance only after a successful
//! Set or Delete. A later throw leaves earlier effects visible.
use super::*;

pub(super) const BEGIN: u8 = 20;
const MOVE: u8 = 21;
const WRITE: u8 = 22;
const MOVED: u8 = 23;
const TRIM: u8 = 24;
const INSERT: u8 = 25;
const INSERTED: u8 = 26;
const RESIZE: u8 = 27;

pub(super) fn inserted(c: &Invocation<'_>) -> u64 {
    u64::from(c.count.saturating_sub(2))
}

pub(super) fn step(c: &mut Invocation<'_>, owner: Handle, op: Method) -> Result<(), Failure> {
    // Assignment and deletion act on ToObject(this), including boxed strings.
    c.receiver = Value::Object(owner);
    let start = get(c, START)?;
    let remove = get(c, COUNT)?;
    let add = match op {
        ArrayShift => 0,
        ArrayUnshift => u64::from(c.count),
        _ => inserted(c),
    };
    let size = c.length - remove + add;
    let i = get(c, POSITION)?;
    match c.phase {
        BEGIN => {
            c.discard_setter_result();
            put(c, POSITION, 0)?;
            c.phase = if add == remove { INSERT } else { MOVE };
        }
        MOVE if i == c.length - start - remove => {
            put(c, POSITION, 0)?;
            c.phase = if add < remove { TRIM } else { INSERT };
        }
        MOVE | WRITE => {
            let from = if add < remove {
                start + remove + i
            } else {
                c.length - 1 - i
            };
            let to = from - remove + add;
            let v = if c.phase == WRITE {
                slot(c, ITEM)?
            } else {
                let Some(field) = c.present_field(owner, from)? else {
                    return Ok(());
                };
                let Some(v) = field else {
                    c.delete(to)?;
                    c.phase = MOVED;
                    let steps =
                        gap(c, owner, from, to, add > remove)?.min(c.length - start - remove - i);
                    return put(c, POSITION, i + steps);
                };
                v
            };
            if write(c, owner, to, v)? {
                put(c, POSITION, i + 1)?;
                c.phase = MOVED;
            } else {
                save(c, ITEM, v)?;
                c.phase = WRITE;
            }
        }
        MOVED | INSERTED => {
            c.discard_setter_result();
            c.phase = if c.phase == MOVED { MOVE } else { INSERT };
        }
        TRIM => {
            c.discard_setter_result();
            let end = c.length - i;
            if end == size {
                put(c, POSITION, 0)?;
                c.phase = INSERT;
            } else {
                let index = end - 1;
                c.delete(index)?;
                let next = previous(c, owner, index)?.max(size);
                put(c, POSITION, c.length - next)?;
            }
        }
        INSERT if i == add => c.phase = RESIZE,
        INSERT => {
            let first = if op == ArrayUnshift { 0 } else { 2 };
            let v = c.argument(i as u32 + first)?;
            if write(c, owner, start + i, v)? {
                put(c, POSITION, i + 1)?;
                c.phase = INSERTED;
            }
        }
        RESIZE => {
            if c.finish_length(owner, size)? {
                c.phase = DONE;
            }
        }
        _ => return Err(StorageError::Kind.into()),
    }
    Ok(())
}

pub(super) fn write(
    c: &mut Invocation<'_>,
    owner: Handle,
    to: u64,
    v: Slot,
) -> Result<bool, Failure> {
    let v = if c.heap.is_indexed(owner)? {
        let Some(n) = c.element_step(c.heap.element(owner)?.ok_or(TYPE)?, v)? else {
            return Ok(false);
        };
        n
    } else {
        v
    };
    c.write(Some(to), v)?;
    Ok(true)
}

// A missing source still deletes the destination. Skip a range only if
// there is no readable source (including prototypes) AND no own target.
pub(super) fn gap(
    c: &Invocation<'_>,
    h: Handle,
    from: u64,
    to: u64,
    backward: bool,
) -> Result<u64, Failure> {
    if c.protected_global(h) || c.heap.is_proxy(h)? {
        return Ok(1);
    }
    if !backward {
        let Ok(first) = u32::try_from(to + 1) else {
            return Ok(1);
        };
        let own = c.heap.next_own_index(h, first)?.unwrap_or(u32::MAX);
        Ok((after_hole(c, h, from)? - from).min(u64::from(own) - to))
    } else {
        let src = before_hole(c, h, from)? - (c.length - 1 - from);
        Ok(src.min(to + 1 - previous(c, h, to)?))
    }
}

fn previous(c: &Invocation<'_>, h: Handle, end: u64) -> Result<u64, Failure> {
    if c.protected_global(h) || c.heap.is_proxy(h)? {
        return Ok(end);
    }
    let Ok(before) = u32::try_from(end) else {
        return Ok(end);
    };
    Ok(c.heap
        .previous_own_index(h, before)?
        .map_or(0, |i| u64::from(i) + 1))
}
