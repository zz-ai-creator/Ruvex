//! Typed array result construction, callbacks and indexed movement.
//! The source is held by the receiver. Scratch slots keep the constructor,
//! destination, filter list and pending conversions alive across callbacks.
use super::*;
use ruvex_heap::Element;
use scratch::{save, slot};

mod sort;
const CTOR: u8 = 0;
const DEST: u8 = 1;
const ITEM: u8 = 2;
const EXTRA: u8 = 3;

const BEGIN: u8 = 8;
const END: u8 = 16;
const LOOKUP: u8 = 24;
const SPECIES: u8 = 25;
const CREATED: u8 = 26;
const VISIT: u8 = 27;
const RECEIVED: u8 = 28;
const WRITE: u8 = 32;
const COPY: u8 = 40;

fn view_length(heap: &Heap, h: Handle) -> Result<usize, Failure> {
    heap.element_count(h)?.ok_or(TYPE)
}

pub(super) fn call(c: &mut Invocation<'_>, first: Slot, op: Method) -> Step {
    let h = object(c.receiver)?;
    let kind = c.heap.element(h)?.ok_or(TYPE)?;
    if matches!(op, TypedSort | TypedToSorted) {
        return sort::step(c, h, kind, first, op);
    }
    if c.phase == 0 {
        let n = if op == TypedSubarray {
            c.heap.indexed_length(h)?.ok_or(TYPE)? as usize
        } else {
            view_length(c.heap, h)?
        };
        c.length = n as u64;
        scratch::begin(c, h)?;
        c.phase = match op {
            TypedMap | TypedFilter => {
                if !matches!(first,Value::Object(f) if c.heap.is_callable(f)?) {
                    return Err(TYPE);
                }
                if op == TypedMap {
                    LOOKUP
                } else {
                    let list = c.heap.array()?;
                    save(c, EXTRA, Value::Object(list))?;
                    VISIT
                }
            }
            TypedReverse | TypedToReversed => {
                let dst = if op == TypedReverse {
                    h
                } else {
                    indexed::allocate(c, c.length, kind)?
                };
                save(c, DEST, Value::Object(dst))?;
                COPY
            }
            _ => BEGIN,
        };
        return Ok(None);
    }
    match c.phase {
        BEGIN..END | END..LOOKUP => bounds(c, first, h, kind, op),
        LOOKUP | SPECIES | CREATED => species(c, h, kind, op),
        VISIT | RECEIVED => visit(c, first, h, op),
        WRITE..COPY => write(c, op),
        COPY => copy(c, h, kind, op),
        _ => Err(StorageError::Kind.into()),
    }
}

fn bounds(c: &mut Invocation<'_>, first: Slot, h: Handle, kind: Element, op: Method) -> Step {
    let n = c.length as usize;
    if c.phase < END {
        c.phase -= BEGIN;
        let Some(start) = c.number_step(first)? else {
            c.phase += BEGIN;
            return Ok(None);
        };
        if op == TypedWith {
            save(
                c,
                EXTRA,
                Value::Number(if start <= -1. {
                    n as f64 + (start as i64) as f64
                } else {
                    (start as i64) as f64
                }),
            )?;
        } else {
            c.cursor = relative(start, n);
        }
        c.phase = END;
        return Ok(None);
    }
    c.phase -= END;
    let end = c.argument(1)?;
    if op == TypedWith {
        let Some(value) = c.element_step(kind, end)? else {
            c.phase += END;
            return Ok(None);
        };
        let Value::Number(i) = slot(c, EXTRA)? else {
            return Err(StorageError::Kind.into());
        };
        if i < 0. || i >= c.heap.indexed_length(h)?.ok_or(TYPE)? as f64 {
            return Err(RANGE);
        }
        save(c, ITEM, value)?;
        let dst = indexed::allocate(c, c.length, kind)?;
        save(c, DEST, Value::Object(dst))?;
        c.phase = COPY;
        return Ok(None);
    }
    let stop = if matches!(end, Value::Undefined) {
        n
    } else {
        let Some(num) = c.number_step(end)? else {
            c.phase += END;
            return Ok(None);
        };
        relative(num, n)
    };
    c.length = stop.saturating_sub(c.cursor) as u64;
    c.phase = LOOKUP;
    Ok(None)
}

fn species(c: &mut Invocation<'_>, h: Handle, kind: Element, op: Method) -> Step {
    let ctor = match c.phase {
        LOOKUP => {
            let Some(value) = c.descriptor_field(h, "constructor")? else {
                return Ok(None);
            };
            match value {
                Some(ctor @ Value::Object(_)) => {
                    save(c, CTOR, ctor)?;
                    c.phase = SPECIES;
                    return Ok(None);
                }
                Some(Value::Undefined) | None => None,
                _ => return Err(TYPE),
            }
        }
        SPECIES => {
            let ctor = slot(c, CTOR)?;
            let key = standard::species_key(c.heap)?;
            let Some(value) = c.symbol_field(object(ctor)?, ctor, key)? else {
                return Ok(None);
            };
            match value {
                Some(Value::Object(f)) if c.is_constructor(f)? => Some(f),
                None | Some(Value::Undefined | Value::Null) => None,
                _ => return Err(TYPE),
            }
        }
        _ => {
            let dst = object(c.callback_result()?)?;
            if c.heap.element(dst)?.ok_or(TYPE)?.bigint() != kind.bigint() {
                return Err(TYPE);
            }
            let len = view_length(c.heap, dst)?;
            if op == TypedSubarray {
                return Ok(Some(Value::Object(dst)));
            }
            if c.heap.immutable_view(dst)? || len < c.length as usize {
                return Err(TYPE);
            }
            save(c, DEST, Value::Object(dst))?;
            if op == TypedSlice {
                if c.length > 0 {
                    let now = view_length(c.heap, h)?;
                    c.length = c.length.min(now.saturating_sub(c.cursor) as u64);
                }
                save(c, EXTRA, Value::Number(c.cursor as f64))?;
            }
            c.cursor = 0;
            c.phase = if op == TypedMap { VISIT } else { COPY };
            return Ok(None);
        }
    };
    let ctor = match ctor {
        Some(v) => v,
        None => standard::binary_constructor(c.heap, Method::for_element(kind))?.0,
    };
    if op == TypedSubarray {
        let (base, tracks) = c.heap.indexed_layout(h)?.ok_or(TYPE)?;
        let offset = base
            .checked_add(c.cursor.checked_mul(kind.size()).ok_or(RANGE)?)
            .ok_or(RANGE)?;
        let buffer = c.heap.view_buffer(h)?.ok_or(TYPE)?;
        let count =
            (!(tracks && matches!(c.argument(1)?, Value::Undefined))).then_some(c.length as usize);
        c.construct_view(ctor, buffer, offset, count);
    } else {
        c.construct_one(ctor, Value::Number(c.length as f64));
    }
    c.phase = CREATED;
    Ok(None)
}

fn visit(c: &mut Invocation<'_>, first: Slot, h: Handle, op: Method) -> Step {
    if c.cursor == c.length as usize {
        if op == TypedMap {
            return Ok(Some(slot(c, DEST)?));
        }
        c.length = c
            .heap
            .length(object(slot(c, EXTRA)?)?)?
            .ok_or(TYPE)?
            .value
            .into();
        c.phase = LOOKUP;
        return Ok(None);
    }
    if c.phase == VISIT {
        let value = c
            .heap
            .indexed_value(h, c.cursor as u32)?
            .unwrap_or(Value::Undefined);
        if op == TypedFilter {
            save(c, ITEM, value)?
        }
        c.call_three(
            object(first)?,
            c.argument(1)?,
            [value, Value::Number(c.cursor as f64), c.receiver],
        );
        c.phase = RECEIVED;
    } else {
        let result = c.callback_result()?;
        if op == TypedMap {
            save(c, ITEM, result)?;
            c.phase = WRITE;
        } else {
            if c.truthy(result) {
                let list = object(slot(c, EXTRA)?)?;
                let value = slot(c, ITEM)?;
                standard::append(c.heap, list, value)?;
            }
            c.cursor += 1;
            c.phase = VISIT;
        }
    }
    Ok(None)
}

fn write(c: &mut Invocation<'_>, op: Method) -> Step {
    let dst = object(slot(c, DEST)?)?;
    c.phase -= WRITE;
    let Some(value) = c.element_step(c.heap.element(dst)?.ok_or(TYPE)?, slot(c, ITEM)?)? else {
        c.phase += WRITE;
        return Ok(None);
    };
    c.heap.write_indexed(dst, c.cursor as u32, value)?;
    c.cursor += 1;
    c.phase = if op == TypedMap { VISIT } else { COPY };
    Ok(None)
}

fn copy(c: &mut Invocation<'_>, h: Handle, kind: Element, op: Method) -> Step {
    let dst = object(slot(c, DEST)?)?;
    let n = c.length as usize;
    let i = c.cursor;
    if i == n || (op == TypedReverse && i >= n / 2) {
        return Ok(Some(Value::Object(dst)));
    }
    match op {
        TypedFilter => {
            let src = object(slot(c, EXTRA)?)?;
            let item = c.heap.direct_index(src, i as u32)?.ok_or(TYPE)?;
            save(c, ITEM, item)?;
            c.phase = WRITE;
            return Ok(None);
        }
        TypedWith => {
            let value = if slot(c, EXTRA)? == Value::Number(i as f64) {
                slot(c, ITEM)?
            } else {
                match c.heap.indexed_value(h, i as u32)? {
                    Some(v) => v,
                    None if kind.bigint() => return Err(TYPE),
                    None => Value::Number(f64::NAN),
                }
            };
            c.heap.write_indexed(dst, i as u32, value)?;
        }
        TypedSlice => {
            let Value::Number(start) = slot(c, EXTRA)? else {
                return Err(StorageError::Kind.into());
            };
            let source = start as usize + i;
            // A species constructor can return a view of the source buffer.
            // Slice observes prior writes in ascending address order.
            let size = if c.heap.view_buffer(h)? == c.heap.view_buffer(dst)? {
                1
            } else {
                (n - i).min(512)
            };
            movement::copy_elements(c.heap, h, dst, source, i, size)?;
            c.cursor += size;
            return Ok(None);
        }
        TypedReverse | TypedToReversed => {
            let j = n - 1 - i;
            let other = c.heap.indexed_value(h, j as u32)?.ok_or(TYPE)?;
            if op == TypedReverse {
                let current = c.heap.indexed_value(h, i as u32)?.ok_or(TYPE)?;
                c.heap.write_indexed(h, j as u32, current)?;
            }
            c.heap.write_indexed(dst, i as u32, other)?;
        }
        _ => return Err(StorageError::Kind.into()),
    }
    c.cursor += 1;
    Ok(None)
}
