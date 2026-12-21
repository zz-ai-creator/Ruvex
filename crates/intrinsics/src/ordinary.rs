//! Ordinary own-property operations. Enumeration inspects descriptors only.
//! No guest getter can run between two steps of an ordinary enumeration.
use alloc::vec::Vec;
use ruvex_heap::{Data, Handle, Heap, LENGTH, PayloadKey, PropertyValue, StorageError};
use ruvex_value::Value;

pub fn decimal(mut n: usize) -> Result<Vec<u16>, StorageError> {
    let mut key = Vec::new();
    key.try_reserve_exact(20)
        .map_err(|_| StorageError::Allocation)?;
    loop {
        key.push(48 + (n % 10) as u16);
        n /= 10;
        if n == 0 {
            break;
        }
    }
    key.reverse();
    Ok(key)
}
pub fn append(heap: &mut Heap, out: Handle, value: PropertyValue) -> Result<(), StorageError> {
    let n = heap.length(out)?.ok_or(StorageError::Kind)?.value;
    if n == u32::MAX
        || !heap.define(out, decimal(n as usize)?, Data::ordinary(value), |_, _| {
            false
        })?
    {
        return Err(StorageError::Kind);
    }
    Ok(())
}
pub fn is_array(heap: &Heap, v: PropertyValue) -> Result<bool, StorageError> {
    Ok(match v {
        Value::Object(h) => heap.length(h)?.is_some(),
        _ => false,
    })
}

/// The caller checks nullish receivers before computing the property key.
/// String wrappers expose canonical decimal indices and a hidden length.
pub fn has_own(
    heap: &Heap,
    target: PropertyValue,
    string_length: Option<usize>,
    key: &[u16],
) -> Result<bool, StorageError> {
    if let Value::Object(h) = target {
        return Ok(heap.member(h, key)?.is_some());
    }
    let Some(n) = string_length else {
        return Ok(false);
    };
    if key == LENGTH {
        return Ok(true);
    }
    Ok(string_index(key, n).is_some())
}

pub fn string_index(key: &[u16], n: usize) -> Option<usize> {
    if key.is_empty() || (key.len() > 1 && key[0] == 48) {
        return None;
    }
    let mut index = 0usize;
    for &digit in key {
        if !(48..=57).contains(&digit) {
            return None;
        }
        index = index.checked_mul(10)?.checked_add((digit - 48) as usize)?;
        if index >= n {
            return None;
        }
    }
    Some(index)
}

/// Return true after visiting one field, including a hidden field.
pub fn copy_key(
    heap: &mut Heap,
    target: PropertyValue,
    string_length: Option<usize>,
    cursor: usize,
    out: Handle,
    include_hidden: bool,
) -> Result<bool, StorageError> {
    let text = if let Value::Object(h) = target {
        if include_hidden && let Some(name) = heap.namespace_key(h, cursor)? {
            let mut key = heap.buffer(name.len())?;
            key.extend_from_slice(name);
            let id = heap.insert(key)?;
            append(heap, out, Value::String(PayloadKey::Dynamic(id)))?;
            return Ok(true);
        }
        let Some((name, d)) = heap.field(h, cursor)? else {
            return Ok(false);
        };
        if !include_hidden && !d.attributes.enumerable {
            return Ok(true);
        }
        let mut key = heap.buffer(name.len())?;
        key.extend_from_slice(&name);
        key
    } else if cursor < string_length.unwrap_or(0) {
        decimal(cursor)?
    } else if include_hidden && string_length == Some(cursor) {
        let mut key = heap.buffer(LENGTH.len())?;
        key.extend_from_slice(LENGTH);
        key
    } else {
        return Ok(false);
    };
    let key = heap.insert(text)?;
    append(heap, out, Value::String(PayloadKey::Dynamic(key)))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn string_own_indices_are_canonical_and_bounded() {
        let heap = Heap::new(0);
        for (key, expected) in [
            ("00", false),
            ("0", true),
            ("01", false),
            ("1", true),
            ("-0", false),
            ("2", false),
            ("length", true),
            ("", false),
        ] {
            let v = Value::String(PayloadKey::Literal(0));
            assert_eq!(
                has_own(&heap, v, Some(2), &key.encode_utf16().collect::<Vec<_>>()),
                Ok(expected)
            );
        }
    }
}
