//! A conversion may resize or detach a buffer. Save only numeric inputs
//! between steps. Reacquire the byte range after the last guest callback.
use super::*;
use Method::*;
use ruvex_heap::{Handle, Heap};

mod access;
pub(super) mod codec;
mod factory;
mod indexed;
mod movement;
mod transform;
const RANGE: Failure = Failure::Thrown(Exception::RangeError);

fn object(value: Slot) -> Result<Handle, Failure> {
    match value {
        Value::Object(h) => Ok(h),
        _ => Err(TYPE),
    }
}
fn index(c: &mut Invocation<'_>, value: Slot) -> Result<Option<u64>, Failure> {
    let Some(x) = c.number_step(value)? else {
        return Ok(None);
    };
    if x <= -1. || x >= 9007199254740992. {
        return Err(RANGE);
    }
    Ok(Some(x as u64))
}
fn size(n: u64) -> Result<usize, Failure> {
    usize::try_from(n).map_err(|_| RANGE)
}
fn attached(heap: &Heap, h: Handle) -> Result<usize, Failure> {
    let b = heap.block(h)?.ok_or(TYPE)?;
    if b.detached() {
        return Err(TYPE);
    }
    Ok(b.byte_length())
}

pub(super) fn call(c: &mut Invocation<'_>, first: Slot, method: Method) -> Step {
    if let Some(kind) = method.element() {
        if !c.construct {
            return Err(TYPE);
        }
        return indexed::construct(c, first, kind);
    }
    if matches!(method, ArrayBuffer | DataView) && !c.construct {
        return Err(TYPE);
    }
    match method {
        ArrayBuffer => create(c, first),
        TypedArray => Err(TYPE),
        TypedForEach => visit::typed(c, first, ArrayForEach),
        TypedEvery => visit::typed(c, first, ArrayEvery),
        TypedSome => visit::typed(c, first, ArraySome),
        TypedFind => visit::typed(c, first, ArrayFind),
        TypedFindIndex => visit::typed(c, first, ArrayFindIndex),
        TypedFindLast => visit::typed(c, first, ArrayFindLast),
        TypedFindLastIndex => visit::typed(c, first, ArrayFindLastIndex),
        TypedReduce => visit::typed(c, first, ArrayReduce),
        TypedReduceRight => visit::typed(c, first, ArrayReduceRight),
        TypedAt | TypedIncludes | TypedJoin | TypedLocale => {
            if c.output.is_none() {
                let h = object(c.receiver)?;
                if !c.heap.is_indexed(h)? {
                    return Err(TYPE);
                }
                let size = c.heap.element_count(h)?.ok_or(TYPE)?;
                c.output = Some(h);
                c.saved = Some(Value::Number(size as f64));
                if matches!(method, TypedJoin | TypedLocale) {
                    c.cursor = 1
                } else {
                    c.phase = 1
                }
            }
            if matches!(method, TypedJoin | TypedLocale) {
                array_text::join(
                    c,
                    if method == TypedLocale {
                        Value::Undefined
                    } else {
                        first
                    },
                    method == TypedLocale,
                )
            } else {
                visit::search(
                    c,
                    if method == TypedAt {
                        ArrayAt
                    } else {
                        ArrayIncludes
                    },
                    first,
                )
            }
        }
        TypedMap | TypedFilter | TypedSlice | TypedWith | TypedToReversed | TypedReverse
        | TypedSort | TypedToSorted => transform::call(c, first, method),
        TypedSubarray => transform::call(c, first, method),
        TypedFrom | TypedOf => factory::call(c, first, method),
        TypedSet => movement::set(c, first),
        TypedCopyWithin | TypedFill => movement::range(c, first, method == TypedFill),
        TypedIndexOf | TypedLastIndexOf => indexed::search(c, first, method == TypedLastIndexOf),
        TypedBuffer | TypedByteLength | TypedLength | TypedOffset => {
            let h = object(c.receiver)?;
            let kind = c.heap.element(h)?.ok_or(TYPE)?;
            if method == TypedBuffer {
                return Ok(Some(Value::Object(c.heap.view_buffer(h)?.ok_or(TYPE)?)));
            }
            let range = c.heap.view_range(h)?.unwrap_or(0..0);
            Ok(Some(Value::Number(if method == TypedOffset {
                range.start
            } else if method == TypedLength {
                range.len() / kind.size()
            } else {
                range.len()
            } as f64)))
        }
        DataView => view(c, object(first)?),
        BufferIsView => Ok(Some(Value::Boolean(
            matches!(first,Value::Object(h) if c.heap.view_buffer(h)?.is_some()),
        ))),
        BufferSlice => slice(c, object(c.receiver)?, first),
        BufferLength | BufferMaximum | BufferResizable | BufferDetached | BufferResize
        | BufferTransfer | BufferTransferFixed => {
            let h = object(c.receiver)?;
            let b = c.heap.block(h)?.ok_or(TYPE)?;
            let result = match method {
                BufferLength => Value::Number(b.byte_length() as f64),
                BufferMaximum => Value::Number(b.max_byte_length() as f64),
                BufferResizable => Value::Boolean(b.resizable()),
                BufferDetached => Value::Boolean(b.detached()),
                _ => {
                    let resize = method == BufferResize;
                    if resize && !b.resizable() {
                        return Err(TYPE);
                    }
                    let length = if !resize && matches!(first, Value::Undefined) {
                        b.byte_length() as u64
                    } else {
                        let Some(n) = index(c, first)? else {
                            return Ok(None);
                        };
                        n
                    };
                    attached(c.heap, h)?;
                    let b = c.heap.block(h)?.ok_or(TYPE)?;
                    let fixed = method == BufferTransferFixed;
                    let len = size(length)?;
                    if len > c.heap.byte_block_limit()
                        || (!fixed && b.resizable() && len > b.max_byte_length())
                    {
                        return Err(RANGE);
                    }
                    if resize {
                        c.heap.resize_buffer(h, len)?;
                        Value::Undefined
                    } else {
                        let (_, proto) = standard::binary_constructor(c.heap, ArrayBuffer)?;
                        Value::Object(c.heap.transfer_buffer(h, proto, len, fixed)?)
                    }
                }
            };
            Ok(Some(result))
        }
        _ => {
            let h = object(c.receiver)?;
            if c.heap.is_indexed(h)? {
                return Err(TYPE);
            }
            let b = c.heap.view_buffer(h)?.ok_or(TYPE)?;
            match method {
                ViewBuffer => Ok(Some(Value::Object(b))),
                ViewLength | ViewOffset => {
                    let range = c.heap.view_range(h)?.ok_or(TYPE)?;
                    Ok(Some(Value::Number(if method == ViewOffset {
                        range.start
                    } else {
                        range.len()
                    } as f64)))
                }
                _ => access::call(c, first, method, h, b),
            }
        }
    }
}

fn prototype(c: &mut Invocation<'_>, method: Method) -> Result<Option<Handle>, Failure> {
    if let Some(target) = c.alternate_target {
        let Some(parent) = c.property_field(target, &b"prototype".map(u16::from))? else {
            return Ok(None);
        };
        if let Some(Value::Object(h)) = parent {
            return Ok(Some(h));
        }
    }
    Ok(Some(standard::binary_constructor(c.heap, method)?.1))
}

fn create(c: &mut Invocation<'_>, first: Slot) -> Step {
    if c.cursor == 0 {
        let Some(n) = index(c, first)? else {
            return Ok(None);
        };
        c.length = n;
        c.phase = 0;
        c.cursor = 1;
        return Ok(None);
    }
    if c.cursor == 1 {
        if let Value::Object(options) = c.argument(1)? {
            let Some(value) = c.descriptor_field(options, "maxByteLength")? else {
                return Ok(None);
            };
            c.saved = value;
        }
        c.cursor = 2;
        return Ok(None);
    }
    if c.cursor == 2 {
        let maximum = match c.saved {
            None | Some(Value::Undefined) => None,
            Some(v) => {
                let Some(max) = index(c, v)? else {
                    return Ok(None);
                };
                if max < c.length {
                    return Err(RANGE);
                }
                Some(size(max)?)
            }
        };
        c.saved = maximum.map(|n| Value::Number(n as f64));
        c.cursor = 3;
    }
    let Some(proto) = prototype(c, ArrayBuffer)? else {
        return Ok(None);
    };
    let maximum = match c.saved {
        Some(Value::Number(v)) => Some(v as usize),
        None => None,
        _ => return Err(StorageError::Kind.into()),
    };
    let len = size(c.length)?;
    if maximum.unwrap_or(len) > c.heap.byte_block_limit() {
        return Err(RANGE);
    }
    Ok(Some(Value::Object(
        c.heap.byte_buffer(proto, len, maximum)?,
    )))
}

fn view(c: &mut Invocation<'_>, buffer: Handle) -> Step {
    if c.cursor == 0 {
        c.heap.block(buffer)?.ok_or(TYPE)?;
        let Some(n) = index(c, c.argument(1)?)? else {
            return Ok(None);
        };
        let available = attached(c.heap, buffer)?
            .checked_sub(size(n)?)
            .ok_or(RANGE)?;
        c.length = n;
        c.cursor = 1;
        c.saved = Some(Value::Number(available as f64));
        c.phase = 0;
        return Ok(None);
    }
    if c.cursor == 1 {
        let length = c.argument(2)?;
        let len = if matches!(length, Value::Undefined) {
            None
        } else {
            let Some(n) = index(c, length)? else {
                return Ok(None);
            };
            let Some(Value::Number(available)) = c.saved else {
                return Err(StorageError::Kind.into());
            };
            if n > available as u64 {
                return Err(RANGE);
            }
            Some(size(n)?)
        };
        c.saved = len.map(|n| Value::Number(n as f64));
        c.cursor = 2;
    }
    let Some(proto) = prototype(c, DataView)? else {
        return Ok(None);
    };
    // A prototype getter can invalidate the range checked above.
    let len = match c.saved {
        Some(Value::Number(v)) => Some(v as usize),
        None => None,
        _ => return Err(StorageError::Kind.into()),
    };
    let offset = size(c.length)?;
    let remaining = attached(c.heap, buffer)?.checked_sub(offset).ok_or(RANGE)?;
    if len.is_some_and(|n| n > remaining) {
        return Err(RANGE);
    }
    Ok(Some(Value::Object(
        c.heap.data_view(proto, buffer, offset, len)?,
    )))
}

fn relative(x: f64, len: usize) -> usize {
    if x <= -1. {
        len.saturating_sub((-x) as usize)
    } else {
        (x as usize).min(len)
    }
}

fn slice(c: &mut Invocation<'_>, h: Handle, first: Slot) -> Step {
    // Capture length before converting either boundary.
    if c.cursor == 0 {
        c.length = attached(c.heap, h)? as u64;
        c.cursor = 1;
        return Ok(None);
    }
    if c.cursor == 1 {
        let Some(start) = c.number_step(first)? else {
            return Ok(None);
        };
        c.saved = Some(Value::Number(relative(start, c.length as usize) as f64));
        c.cursor = 2;
        c.phase = 0;
        return Ok(None);
    }
    let Some(Value::Number(start)) = c.saved else {
        return Err(StorageError::Kind.into());
    };
    let start = start as usize;
    if c.cursor == 2 {
        let end = c.argument(1)?;
        let len = c.length as usize;
        let end = if matches!(end, Value::Undefined) {
            len
        } else {
            let Some(x) = c.number_step(end)? else {
                return Ok(None);
            };
            relative(x, len)
        };
        c.length = end.saturating_sub(start) as u64;
        c.cursor = 3;
        return Ok(None);
    }
    let (original, proto) = standard::binary_constructor(c.heap, ArrayBuffer)?;
    let len = c.length as usize;
    if c.cursor == 3 {
        let Some(ctor) = c.descriptor_field(h, "constructor")? else {
            return Ok(None);
        };
        match ctor {
            None | Some(Value::Undefined) => c.cursor = 5,
            Some(Value::Object(v)) => {
                c.output = Some(v);
                c.cursor = 4;
            }
            _ => return Err(TYPE),
        }
    }
    if c.cursor == 4 {
        let ctor = c.output.ok_or(StorageError::Kind)?;
        {
            let key = standard::species_key(c.heap)?;
            let Some(species) = c.symbol_field(ctor, Value::Object(ctor), key)? else {
                return Ok(None);
            };
            match species {
                None | Some(Value::Undefined | Value::Null) => {}
                Some(Value::Object(f)) if f == original => {}
                Some(Value::Object(f)) => {
                    c.cursor = 6;
                    c.construct_one(f, Value::Number(len as f64));
                    return Ok(None);
                }
                _ => return Err(TYPE),
            }
        }
        c.cursor = 5;
    }
    let dst = if c.cursor == 6 {
        let dst = object(c.callback_result()?)?;
        if dst == h || attached(c.heap, dst)? < len {
            return Err(TYPE);
        }
        dst
    } else {
        c.heap.byte_buffer(proto, len, None)?
    };
    let current = attached(c.heap, h)?;
    let copied = len.min(current.saturating_sub(start));
    if copied > 0 {
        c.heap.copy_buffer(h, start, dst, copied)?
    }
    Ok(Some(Value::Object(dst)))
}
