//! A conversion may resize or detach a buffer. Save only numeric inputs
//! between steps. Reacquire the byte range after the last guest callback.
use super::*;
use Method::*;
use ruvex_heap::{Handle, Heap};

mod access;
pub(super) mod atomic;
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

pub(super) fn is_getter(method: Method) -> bool {
    matches!(
        method,
        SharedLength
            | SharedMaximum
            | SharedGrowable
            | BufferLength
            | BufferMaximum
            | BufferResizable
            | BufferDetached
            | BufferImmutable
            | TypedBuffer
            | TypedByteLength
            | TypedLength
            | TypedOffset
            | ViewBuffer
            | ViewLength
            | ViewOffset
    )
}

pub(super) fn property(heap: &Heap, receiver: Slot, method: Method) -> Result<Slot, Failure> {
    let h = object(receiver)?;
    if matches!(
        method,
        SharedLength
            | SharedMaximum
            | SharedGrowable
            | BufferLength
            | BufferMaximum
            | BufferResizable
            | BufferDetached
            | BufferImmutable
    ) {
        let b = heap.block(h)?.ok_or(TYPE)?;
        if b.shared() != matches!(method, SharedLength | SharedMaximum | SharedGrowable) {
            return Err(TYPE);
        }
        return Ok(match method {
            BufferLength | SharedLength => Value::Number(b.byte_length() as f64),
            BufferMaximum | SharedMaximum => Value::Number(b.max_byte_length() as f64),
            BufferResizable | SharedGrowable => Value::Boolean(b.resizable()),
            BufferImmutable => Value::Boolean(b.immutable()),
            BufferDetached => Value::Boolean(b.detached()),
            _ => unreachable!(),
        });
    }
    let kind = heap.element(h)?;
    if kind.is_none() != matches!(method, ViewLength | ViewOffset | ViewBuffer) {
        return Err(TYPE);
    }
    if matches!(method, ViewBuffer | TypedBuffer) {
        return Ok(Value::Object(heap.view_buffer(h)?.ok_or(TYPE)?));
    }
    if kind.is_none() && heap.view_buffer(h)?.is_none() {
        return Err(TYPE);
    }
    let range = match heap.view_range(h)? {
        Some(range) => range,
        None if kind.is_some() => 0..0,
        None => return Err(TYPE),
    };
    let n = match method {
        TypedOffset | ViewOffset => range.start,
        TypedLength => range.len() >> kind.ok_or(TYPE)?.size().trailing_zeros(),
        _ => range.len(),
    };
    Ok(Value::Number(n as f64))
}

pub(super) fn call(c: &mut Invocation<'_>, first: Slot, method: Method) -> Step {
    if let Some(kind) = method.element() {
        if !c.construct {
            return Err(TYPE);
        }
        return indexed::construct(c, first, kind);
    }
    if matches!(method, ArrayBuffer | SharedArrayBuffer | DataView) && !c.construct {
        return Err(TYPE);
    }
    if matches!(
        method,
        TypedSet | TypedFill | TypedCopyWithin | TypedReverse | TypedSort
    ) && c.heap.immutable_view(object(c.receiver)?)?
    {
        return Err(TYPE);
    }
    match method {
        ArrayBuffer | SharedArrayBuffer => create(c, first, method),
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
        m if is_getter(m) => property(c.heap, c.receiver, m).map(Some),
        DataView => view(c, object(first)?),
        BufferIsView => Ok(Some(Value::Boolean(
            matches!(first,Value::Object(h) if c.heap.view_buffer(h)?.is_some()),
        ))),
        BufferSlice | BufferSliceImmutable | SharedSlice => {
            slice(c, object(c.receiver)?, first, method)
        }
        BufferResize
        | BufferTransfer
        | BufferTransferFixed
        | BufferTransferImmutable
        | SharedGrow => {
            let h = object(c.receiver)?;
            let b = c.heap.block(h)?.ok_or(TYPE)?;
            if b.shared() != (method == SharedGrow) {
                return Err(TYPE);
            }
            let result = {
                let resize = matches!(method, BufferResize | SharedGrow);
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
                if b.immutable() {
                    return Err(TYPE);
                }
                let fixed = matches!(method, BufferTransferFixed | BufferTransferImmutable);
                let len = size(length)?;
                if len > c.heap.byte_block_limit()
                    || (!fixed && b.resizable() && len > b.max_byte_length())
                {
                    return Err(RANGE);
                }
                if method == SharedGrow {
                    if len < b.byte_length() {
                        return Err(RANGE);
                    }
                    c.heap.grow_buffer(h, len)?;
                    Value::Undefined
                } else if resize {
                    c.heap.resize_buffer(h, len)?;
                    Value::Undefined
                } else {
                    let (_, proto) = standard::binary_constructor(c.heap, ArrayBuffer)?;
                    let dst = c.heap.transfer_buffer(h, proto, len, fixed)?;
                    if method == BufferTransferImmutable {
                        c.heap.seal_buffer(dst)?;
                    }
                    Value::Object(dst)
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
            access::call(c, first, method, h, b)
        }
    }
}

fn prototype(c: &mut Invocation<'_>, method: Method) -> Result<Option<Handle>, Failure> {
    // The active intrinsic has a fixed own prototype. Only a distinct
    // newTarget needs observable lookup and a realm-specific fallback.
    let key = &b"prototype".map(u16::from);
    let Some(target) = c.alternate_target else {
        let descriptor = c.heap.own(c.callee, key)?.ok_or(TYPE)?;
        let Value::Object(parent) = descriptor.value else {
            return Err(TYPE);
        };
        return Ok(Some(parent));
    };
    let Some(parent) = c.property_field(target, key)? else {
        return Ok(None);
    };
    if let Some(Value::Object(h)) = parent {
        return Ok(Some(h));
    }
    Ok(Some(
        in_target_realm(c, |heap| standard::binary_constructor(heap, method))?.1,
    ))
}

fn create(c: &mut Invocation<'_>, first: Slot, method: Method) -> Step {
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
    let Some(proto) = prototype(c, method)? else {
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
    Ok(Some(Value::Object(if method == SharedArrayBuffer {
        c.heap.shared_buffer(proto, len, maximum)?
    } else {
        c.heap.byte_buffer(proto, len, maximum)?
    })))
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

fn slice(c: &mut Invocation<'_>, h: Handle, first: Slot, method: Method) -> Step {
    let shared = method == SharedSlice;
    if c.heap.block(h)?.ok_or(TYPE)?.shared() != shared {
        return Err(TYPE);
    }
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
    let (original, proto) = standard::binary_constructor(
        c.heap,
        if shared {
            SharedArrayBuffer
        } else {
            ArrayBuffer
        },
    )?;
    let len = c.length as usize;
    if method == BufferSliceImmutable {
        // Coercion may detach or shrink the source. Never consult species here.
        if start + len > attached(c.heap, h)? {
            return Err(RANGE);
        }
        let dst = c.heap.byte_buffer(proto, len, None)?;
        if len != 0 {
            c.heap.copy_buffer(h, start, dst, len)?;
        }
        c.heap.seal_buffer(dst)?;
        return Ok(Some(Value::Object(dst)));
    }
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
        if dst == h
            || c.heap.same_buffer_storage(h, dst)?
            || c.heap.block(dst)?.ok_or(TYPE)?.shared() != shared
            || c.heap.block(dst)?.ok_or(TYPE)?.immutable()
            || attached(c.heap, dst)? < len
        {
            return Err(TYPE);
        }
        dst
    } else if shared {
        c.heap.shared_buffer(proto, len, None)?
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
