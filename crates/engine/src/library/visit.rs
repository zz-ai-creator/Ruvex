//! Array iteration shares a length snapshot, a live lookup and a
//! callback continuation. Searches visit holes, predicates skip them.
use super::*;
use Method::*;
mod copying;
pub(super) use copying::{copy, flatten, mutate, sort};
mod search;
mod transform;
pub(super) use search::search;

// Phases 0..=6 belong to the generic numeric conversion.
const READ: u8 = 7;
const RECEIVE: u8 = 8;

pub(super) fn typed(c: &mut Invocation<'_>, callback: Slot, op: Method) -> Step {
    if c.output.is_none() {
        let Value::Object(h) = c.receiver else {
            return Err(TYPE);
        };
        if !c.heap.is_indexed(h)? {
            return Err(TYPE);
        }
        c.saved = Some(Value::Number(c.heap.element_count(h)?.ok_or(TYPE)? as f64));
    }
    walk(c, callback, op, true)
}

pub(super) fn call(c: &mut Invocation<'_>, callback: Slot, op: Method) -> Step {
    walk(c, callback, op, false)
}

fn walk(c: &mut Invocation<'_>, callback: Slot, op: Method, typed: bool) -> Step {
    let base = array_text::receiver(c)?;
    let creates = matches!(op, ArrayMap | ArrayFilter);
    let fold = matches!(op, ArrayReduce | ArrayReduceRight);
    if c.phase < READ {
        let len = if let Some(len) = c.saved {
            len
        } else {
            let Some(len) = c.read_from(Value::Object(base), None)? else {
                return Ok(None);
            };
            c.saved = Some(len);
            len
        };
        let Some(len) = c.number_step(len)? else {
            return Ok(None);
        };
        // LengthOfArrayLike precedes IsCallable even for an empty receiver.
        if !matches!(callback,Value::Object(h) if c.heap.is_callable(h)?) {
            return Err(TYPE);
        }
        c.length = (len as u64).min((1u64 << 53) - 1);
        if creates {
            return transform::start(c, base, op);
        }
        c.phase = READ;
        // None means there is no initial value yet. Explicit undefined
        // remains a real accumulator and must survive every suspension.
        c.saved = if fold && c.count >= 2 {
            Some(c.argument(1)?)
        } else {
            None
        };
        return Ok(None);
    }
    if creates && !matches!(c.phase, READ | RECEIVE) {
        return transform::progress(c, base, op);
    }
    if c.cursor as u64 == c.length {
        if creates {
            return transform::result(c);
        }
        if fold {
            return Ok(Some(c.saved.ok_or(TYPE)?));
        }
        return Ok(Some(match op {
            ArrayEvery => Value::Boolean(true),
            ArraySome => Value::Boolean(false),
            ArrayFindIndex | ArrayFindLastIndex => Value::Number(-1.),
            _ => Value::Undefined,
        }));
    }
    if fold
        && c.phase == READ
        && let Value::Object(method) = callback
        && c.fold_numbers(method, base, op == ArrayReduceRight)
    {
        return Ok(None);
    }
    if c.phase == READ
        && matches!(
            op,
            ArrayEvery
                | ArraySome
                | ArrayFind
                | ArrayFindLast
                | ArrayFindIndex
                | ArrayFindLastIndex
        )
        && let Value::Object(method) = callback
    {
        let start = c.cursor;
        let reverse = matches!(op, ArrayFindLast | ArrayFindLastIndex);
        let stop = op != ArrayEvery;
        if let Some((i, value)) = c.search_numbers(method, base, reverse, c.argument(1)?, stop) {
            return Ok(Some(match op {
                ArrayEvery | ArraySome => Value::Boolean(stop),
                ArrayFind | ArrayFindLast => value,
                _ => Value::Number(f64::from(i)),
            }));
        }
        if c.cursor != start {
            return Ok(None);
        }
    }
    let position = if matches!(op, ArrayFindLast | ArrayFindLastIndex | ArrayReduceRight) {
        c.length - 1 - c.cursor as u64
    } else {
        c.cursor as u64
    };
    let index = Value::Number(position as f64);
    if c.phase == RECEIVE {
        let result = c.callback_result()?;
        if creates {
            return transform::receive(c, op, result);
        }
        if fold {
            c.saved = Some(result);
        } else {
            let matched = c.truthy(result);
            match op {
                ArrayEvery if !matched => return Ok(Some(Value::Boolean(false))),
                ArraySome if matched => return Ok(Some(Value::Boolean(true))),
                ArrayFind | ArrayFindLast if matched => {
                    return Ok(Some(c.saved.ok_or(StorageError::Kind)?));
                }
                ArrayFindIndex | ArrayFindLastIndex if matched => return Ok(Some(index)),
                _ => {}
            }
            c.saved = None;
        }
        c.phase = READ;
    } else {
        let skip =
            !typed && (creates || fold || matches!(op, ArrayEvery | ArraySome | ArrayForEach));
        let field = if skip {
            c.present_field(base, position)?
        } else {
            c.element_field(base, position)?
        };
        let Some(field) = field else {
            return Ok(None);
        };
        if field.is_none() && skip {
            let distance = if op == ArrayReduceRight {
                before_hole(c, base, position)?
            } else {
                after_hole(c, base, c.cursor as u64)?
            };
            c.cursor = usize::try_from(distance).map_err(|_| StorageError::Limit)?;
            return Ok(None);
        }
        let Value::Object(method) = callback else {
            return Err(TYPE);
        };
        let element = field.unwrap_or(Value::Undefined);
        if fold {
            if let Some(accumulator) = c.saved {
                c.phase = RECEIVE;
                c.call_fold(method, [accumulator, element, index, Value::Object(base)]);
                return Ok(None);
            }
            c.saved = Some(element);
        } else {
            if op == ArrayFilter {
                transform::retain(c, element)?;
            } else if !creates {
                c.saved = Some(element);
            }
            c.phase = RECEIVE;
            c.call_three(
                method,
                c.argument(1)?,
                [element, index, Value::Object(base)],
            );
            return Ok(None);
        }
    }
    c.cursor = c.cursor.checked_add(1).ok_or(StorageError::Limit)?;
    Ok(None)
}

/// A missing index has no observable read in a HasProperty traversal.
/// Cap prototype work per step and stop at the first non-array index.
/// A fresh search after each callback observes new or deleted properties.
fn after_hole(
    c: &Invocation<'_>,
    mut h: ruvex_heap::Handle,
    distance: u64,
) -> Result<u64, Failure> {
    let next = distance + 1;
    let Ok(first) = u32::try_from(next) else {
        return Ok(next);
    };
    let mut best = c.length.min(u64::from(u32::MAX)) as u32;
    if first >= best {
        return Ok(next);
    }
    for _ in 0..16 {
        if c.protected_global(h) || c.heap.is_proxy(h)? {
            return Ok(next);
        }
        if let Some(n) = c.heap.next_own_index(h, first)? {
            if n == first {
                return Ok(next);
            }
            best = best.min(n);
        }
        match c.heap.prototype(h)? {
            ruvex_heap::Prototype::Null => return Ok(u64::from(best)),
            ruvex_heap::Prototype::Intrinsic => return Ok(next),
            ruvex_heap::Prototype::Link(parent) => h = parent,
        }
    }
    Ok(next)
}

/// The cursor counts visited positions in either direction. Descend
/// only through known numeric prefixes. Larger property names continue
/// one at a time, including the first non-array index.
fn before_hole(
    c: &Invocation<'_>,
    mut h: ruvex_heap::Handle,
    position: u64,
) -> Result<u64, Failure> {
    let next = c.length - position;
    let Ok(before) = u32::try_from(position) else {
        return Ok(next);
    };
    if before == 0 {
        return Ok(next);
    }
    let mut best = None;
    for _ in 0..16 {
        if c.protected_global(h) || c.heap.is_proxy(h)? {
            return Ok(next);
        }
        best = best.max(c.heap.previous_own_index(h, before)?);
        if best == Some(before - 1) {
            return Ok(next);
        }
        match c.heap.prototype(h)? {
            ruvex_heap::Prototype::Null => {
                let remaining = best.map_or(0, |index| u64::from(index) + 1);
                return Ok(c.length - remaining);
            }
            ruvex_heap::Prototype::Intrinsic => return Ok(next),
            ruvex_heap::Prototype::Link(parent) => h = parent,
        }
    }
    Ok(next)
}
