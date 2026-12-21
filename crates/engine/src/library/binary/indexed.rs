//! Numeric elements with live bounds. Save observable conversions across
//! calls and keep temporary lists inside the traced heap.
use super::*;
use ruvex_heap::Element;

pub(super) fn allocate(
    c: &mut Invocation<'_>,
    length: u64,
    kind: Element,
) -> Result<Handle, Failure> {
    let len = size(length)?.checked_mul(kind.size()).ok_or(RANGE)?;
    if len > c.heap.byte_block_limit() || length > u64::from(u32::MAX) {
        return Err(RANGE);
    }
    let proto = match c.prototype {
        Some(h) => h,
        None => standard::binary_constructor(c.heap, Method::for_element(kind))?.1,
    };
    let (_, parent) = standard::binary_constructor(c.heap, ArrayBuffer)?;
    let b = c.heap.byte_buffer(parent, len, None)?;
    Ok(c.heap.indexed_view(proto, b, 0, None, kind)?)
}

pub(super) fn construct(c: &mut Invocation<'_>, first: Slot, kind: Element) -> Step {
    // An object input needs the prototype before any observable source
    // reads. For a primitive, ToIndex precedes prototype lookup instead.
    let numeric = if matches!(first, Value::Object(_)) {
        None
    } else {
        let Some(n) = index(c, first)? else {
            return Ok(None);
        };
        Some(n)
    };
    if c.alternate_target.is_some() && c.prototype.is_none() {
        let Some(p) = prototype(c, Method::for_element(kind))? else {
            return Ok(None);
        };
        c.prototype = Some(p);
    }
    if let Some(n) = numeric {
        return Ok(Some(Value::Object(allocate(c, n, kind)?)));
    }
    let h = object(first)?;
    if c.heap.block(h)?.is_some() {
        return with_buffer(c, h, kind);
    }
    if let Some(input) = c.heap.element(h)? {
        let n = c.heap.element_count(h)?.ok_or(TYPE)?;
        if input.bigint() != kind.bigint() {
            return Err(TYPE);
        }
        if c.output.is_none() {
            c.output = Some(allocate(c, n as u64, kind)?);
            c.cursor = 0;
        }
        let out = c.output.ok_or(StorageError::Kind)?;
        let stop = n.min(
            c.cursor
                .saturating_add(4096 / input.size().max(kind.size())),
        );
        movement::copy_elements(c.heap, h, out, c.cursor, c.cursor, stop - c.cursor)?;
        c.cursor = stop;
        return Ok((stop == n).then_some(Value::Object(out)));
    }
    // The iterator method is acquired once. A list is exhausted before
    // the first conversion, while array-like sources convert as they read.
    const LIST: u8 = 32;
    const LIKE: u8 = 64;
    if c.phase < LIST {
        if c.phase == 0 && c.heap.length(h)?.is_some() && iterators::array_iteration(c.heap, h)? {
            c.phase = LIST;
        } else {
            let Some(values) = iterators::consume::iterable_list(c, first)? else {
                return Ok(None);
            };
            c.cursor = 0;
            if let Value::Object(list) = values {
                c.saved = Some(Value::Object(list));
                c.length = u64::from(c.heap.length(list)?.ok_or(TYPE)?.value);
                c.output = Some(allocate(c, c.length, kind)?);
                c.phase = LIST;
            } else {
                c.phase = LIKE;
            }
        }
    }
    let mode = if c.phase >= LIKE { LIKE } else { LIST };
    c.phase -= mode;
    let result = if mode == LIST {
        with_array(c, h, kind)
    } else {
        with_like(c, h, kind)
    };
    c.phase += mode;
    result
}

fn with_buffer(c: &mut Invocation<'_>, h: Handle, kind: Element) -> Step {
    if c.cursor == 0 {
        let Some(n) = index(c, c.argument(1)?)? else {
            return Ok(None);
        };
        if n % kind.size() as u64 != 0 {
            return Err(RANGE);
        }
        c.length = n;
        c.cursor = 1;
        c.phase = 0;
        return Ok(None);
    }
    let length = c.argument(2)?;
    let count = if matches!(length, Value::Undefined) {
        None
    } else {
        let Some(n) = index(c, length)? else {
            return Ok(None);
        };
        Some(n)
    };
    let len = attached(c.heap, h)?;
    let offset = size(c.length)?;
    let count = count.map(size).transpose()?;
    let free = len.checked_sub(offset).ok_or(RANGE)?;
    if count.is_some_and(|n| n > free / kind.size())
        || (count.is_none()
            && !c.heap.block(h)?.ok_or(TYPE)?.resizable()
            && free % kind.size() != 0)
    {
        return Err(RANGE);
    }
    let proto = match c.prototype {
        Some(h) => h,
        None => standard::binary_constructor(c.heap, Method::for_element(kind))?.1,
    };
    Ok(Some(Value::Object(
        c.heap.indexed_view(proto, h, offset, count, kind)?,
    )))
}

// Default array iteration obtains the entire list before ToNumber runs.
// Getters can change length between visits.
fn with_array(c: &mut Invocation<'_>, h: Handle, kind: Element) -> Step {
    if c.output.is_none() {
        c.output = Some(c.heap.array()?);
    }
    let out = c.output.ok_or(StorageError::Kind)?;
    let Some(Value::Object(list)) = c.saved else {
        if c.phase == 1 || c.cursor < c.heap.length(h)?.ok_or(TYPE)?.value as usize {
            let Some(v) = c.read_from(Value::Object(h), Some(c.cursor as u64))? else {
                // The element is already selected. Even a getter that
                // truncates the source must still supply the next value.
                c.phase = 1;
                return Ok(None);
            };
            c.phase = 0;
            standard::append(c.heap, out, v)?;
            c.cursor += 1;
        } else {
            c.saved = Some(Value::Object(out));
            c.length = c.cursor as u64;
            c.output = Some(allocate(c, c.length, kind)?);
            c.cursor = 0;
        }
        return Ok(None);
    };
    if c.cursor as u64 == c.length {
        return Ok(Some(Value::Object(out)));
    }
    let (_, item) = c.heap.field(list, c.cursor)?.ok_or(StorageError::Kind)?;
    let ruvex_heap::Member::Value(v) = item.value else {
        return Err(StorageError::Kind.into());
    };
    let Some(n) = c.element_step(kind, v)? else {
        return Ok(None);
    };
    c.heap.write_indexed(out, c.cursor as u32, n)?;
    c.cursor += 1;
    c.phase = 0;
    Ok(None)
}

fn with_like(c: &mut Invocation<'_>, h: Handle, kind: Element) -> Step {
    if let Some(out) = c.output {
        if c.cursor as u64 == c.length {
            return Ok(Some(Value::Object(out)));
        }
        if c.saved.is_none() {
            let Some(v) = c.read_from(Value::Object(h), Some(c.cursor as u64))? else {
                return Ok(None);
            };
            c.saved = Some(v);
        }
        let Some(n) = c.element_step(kind, c.saved.ok_or(StorageError::Kind)?)? else {
            return Ok(None);
        };
        c.heap.write_indexed(out, c.cursor as u32, n)?;
        c.saved = None;
        c.cursor += 1;
    } else {
        if c.saved.is_none() {
            let Some(v) = c.read_from(Value::Object(h), None)? else {
                return Ok(None);
            };
            c.saved = Some(v);
        }
        let Some(n) = c.number_step(c.saved.ok_or(StorageError::Kind)?)? else {
            return Ok(None);
        };
        c.length = (n as u64).min((1 << 53) - 1);
        c.saved = None;
        c.output = Some(allocate(c, c.length, kind)?);
    }
    c.phase = 0;
    Ok(None)
}

pub(super) fn search(c: &mut Invocation<'_>, first: Slot, reverse: bool) -> Step {
    let h = object(c.receiver)?;
    if c.saved.is_none() {
        if !c.heap.is_indexed(h)? {
            return Err(TYPE);
        }
        c.length = c.heap.element_count(h)?.ok_or(TYPE)? as u64;
        if c.length == 0 {
            return Ok(Some(Value::Number(-1.)));
        }
        c.saved = Some(Value::Boolean(false));
    }
    let n = c.length as usize;
    if c.saved == Some(Value::Boolean(false)) {
        let begin = if reverse && c.count < 2 {
            n as f64
        } else {
            let Some(v) = c.number_step(c.argument(1)?)? else {
                return Ok(None);
            };
            v
        };
        c.cursor = if reverse {
            // One past the next element, so -0 can never be returned.
            if begin <= -1. {
                n.saturating_add(1).saturating_sub((-begin) as usize)
            } else {
                (begin as usize).saturating_add(1).min(n)
            }
        } else {
            relative(begin, n)
        };
        c.saved = Some(Value::Boolean(true));
    }
    let i = if reverse {
        if c.cursor == 0 {
            return Ok(Some(Value::Number(-1.)));
        }
        c.cursor -= 1;
        c.cursor
    } else {
        if c.cursor == n {
            return Ok(Some(Value::Number(-1.)));
        }
        c.cursor += 1;
        c.cursor - 1
    };
    if let Some(item) = c.heap.indexed_value(h, i as u32)?
        && match (item, first) {
            (Value::Number(a), Value::Number(b)) => a == b,
            (Value::BigInt { .. }, Value::BigInt { .. }) => c.same(item, first),
            _ => false,
        }
    {
        return Ok(Some(Value::Number(i as f64)));
    }
    Ok(None)
}
