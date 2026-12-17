use super::*;
use ruvex_heap::PayloadKey;
use standard::math::{half_bits, half_value};

pub(super) fn call(
    c: &mut Invocation<'_>,
    first: Slot,
    method: Method,
    h: Handle,
    b: Handle,
) -> Step {
    let (write, width) = match method {
        GetInt8 | GetUint8 => (false, 1),
        GetInt16 | GetUint16 | GetFloat16 => (false, 2),
        GetInt32 | GetUint32 | GetFloat32 => (false, 4),
        GetBigInt64 | GetBigUint64 | GetFloat64 => (false, 8),
        SetInt8 | SetUint8 => (true, 1),
        SetInt16 | SetUint16 | SetFloat16 => (true, 2),
        SetInt32 | SetUint32 | SetFloat32 => (true, 4),
        SetBigInt64 | SetBigUint64 | SetFloat64 => (true, 8),
        _ => return Err(UNKNOWN),
    };
    if c.cursor == 0 {
        let Some(n) = index(c, first)? else {
            return Ok(None);
        };
        c.length = n;
        c.cursor = 1;
        c.phase = 0;
        if write {
            return Ok(None);
        }
    }
    let value = if write {
        let input = c.argument(1)?;
        let Some(bits) = bits_step(c, input, method)? else {
            return Ok(None);
        };
        bits
    } else {
        0
    };
    let little = width == 1 || c.truthy(c.argument(if write { 2 } else { 1 })?);
    let view = c.heap.view_range(h)?.ok_or(TYPE)?;
    let offset = size(c.length)?;
    if offset > view.len().saturating_sub(width) || width > view.len() {
        return Err(RANGE);
    }
    let start = view.start + offset;
    let range = start..start + width;
    if write {
        let mut bytes = value.to_le_bytes();
        if !little {
            bytes[..width].reverse()
        }
        c.heap.buffer_bytes_mut(b)?[range].copy_from_slice(&bytes[..width]);
        return Ok(Some(Value::Undefined));
    }
    let mut bytes = [0; 8];
    let block = c.heap.block(b)?.ok_or(TYPE)?;
    bytes[..width].copy_from_slice(&block.bytes().map_err(|_| TYPE)?[range]);
    if !little {
        bytes[..width].reverse()
    }
    let value = u64::from_le_bytes(bytes);
    let x = match method {
        GetInt8 => f64::from(value as i8),
        GetUint8 => f64::from(value as u8),
        GetInt16 => f64::from(value as i16),
        GetUint16 => f64::from(value as u16),
        GetInt32 => f64::from(value as i32),
        GetUint32 => f64::from(value as u32),
        GetFloat16 => half_value(value as u16),
        GetFloat32 => f64::from(f32::from_bits(value as u32)),
        GetFloat64 => f64::from_bits(value),
        GetBigInt64 | GetBigUint64 => return bigint(c.heap, value, method == GetBigInt64),
        _ => return Err(UNKNOWN),
    };
    Ok(Some(Value::Number(x)))
}

fn bits_step(c: &mut Invocation<'_>, input: Slot, method: Method) -> Result<Option<u64>, Failure> {
    match method {
        SetBigInt64 | SetBigUint64 => c.bigint_bits_step(input),
        SetFloat16 | SetFloat32 | SetFloat64 => Ok(c.number_step(input)?.map(|n| match method {
            SetFloat16 => u64::from(half_bits(n)),
            SetFloat32 => u64::from((n as f32).to_bits()),
            _ => n.to_bits(),
        })),
        _ => Ok(c.uint32_step(input)?.map(u64::from)),
    }
}

fn bigint(heap: &mut Heap, n: u64, signed: bool) -> Step {
    let negative = signed && (n as i64) < 0;
    let magnitude = if negative { n.wrapping_neg() } else { n };
    let words = if magnitude == 0 {
        PayloadKey::Empty
    } else {
        let mut words = alloc::vec::Vec::new();
        words.try_reserve_exact(2).map_err(StorageError::from)?;
        words.push(magnitude as u32);
        if magnitude > u64::from(u32::MAX) {
            words.push((magnitude >> 32) as u32)
        }
        PayloadKey::Dynamic(heap.insert_integer(words)?)
    };
    Ok(Some(Value::BigInt { negative, words }))
}
