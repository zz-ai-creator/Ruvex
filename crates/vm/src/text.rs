// Immutable code units can be borrowed even after their source is reclaimed.
static UNITS: [u16; 65536] = {
    let mut a = [0; 65536];
    let mut i = 0;
    while i < a.len() {
        a[i] = i as u16;
        i += 1;
    }
    a
};
use super::window::{Key, Slot};
use alloc::vec::Vec;

use ruvex_heap::{Heap, StorageError};
use ruvex_value::{Decimal, Value, View};

pub(crate) fn string<'a>(key: Key, program: &'a crate::Code<'a>, store: &'a Heap) -> &'a [u16] {
    match key.kind() {
        ruvex_heap::PayloadKind::Empty => &[],
        ruvex_heap::PayloadKind::Literal(id) => program.text(id).expect("verified string constant"),
        ruvex_heap::PayloadKind::Unit(u) => &UNITS[u as usize..=u as usize],
        ruvex_heap::PayloadKind::Dynamic(id) => store.get(id).expect("task-owned string"),
        ruvex_heap::PayloadKind::Small(_) => unreachable!("integer key as string"),
    }
}

pub(crate) fn view<'a>(slot: &'a Slot, program: &'a crate::Code<'a>, store: &'a Heap) -> View<'a> {
    if let Value::BigInt { negative, words } = slot
        && let Some(words) = words.small()
    {
        let len = if words[1] == 0 { 1 } else { 2 };
        return Value::BigInt {
            negative: *negative,
            words: &words[..len],
        };
    }
    slot.primitive().expect("primitive operand").map_payloads(
        |key| string(key, program, store),
        |key| match key.kind() {
            ruvex_heap::PayloadKind::Empty => &[][..],
            ruvex_heap::PayloadKind::Literal(id) => {
                program.integer(id).expect("verified integer constant")
            }
            ruvex_heap::PayloadKind::Unit(..) | ruvex_heap::PayloadKind::Small(_) => {
                unreachable!("invalid integer key")
            }
            ruvex_heap::PayloadKind::Dynamic(id) => store.integer(id).expect("task-owned integer"),
        },
    )
}

pub(crate) fn numeric(value: View<'_>, available: usize) -> Result<f64, StorageError> {
    if let Value::String(units) = value {
        if units.len() > available {
            return Err(StorageError::Limit);
        }
        let mut scratch = [0u8; 128];
        if !cfg!(feature = "disable-numeric-scratch") && units.len() <= scratch.len() {
            return value.numeric(&mut scratch).ok_or(StorageError::Limit);
        }
        let mut large = Vec::new();
        large
            .try_reserve_exact(units.len())
            .map_err(|_| StorageError::Allocation)?;
        large.resize(units.len(), 0);
        value.numeric(&mut large).ok_or(StorageError::Limit)
    } else {
        Ok(value
            .numeric(&mut [])
            .expect("non-string needs no scratch space"))
    }
}

enum Part<'a> {
    Text(&'a [u16]),
    Word(&'static str),
    Number(Decimal),
    Integer(alloc::string::String),
}
impl<'a> Part<'a> {
    fn coerce(v: View<'a>, work: &mut u64, available: usize) -> Result<Self, StorageError> {
        Ok(match v {
            Value::BigInt { negative, words } => Self::Integer(
                ruvex_integer::Ref::new(negative, words)
                    .decimal(&mut ruvex_integer::Budget::new(work, available))
                    .map_err(super::integer::storage)?,
            ),
            Value::String(s) => Self::Text(s),
            Value::Symbol(_) => return Err(StorageError::Kind),
            Value::Undefined => Self::Word("undefined"),
            Value::Null => Self::Word("null"),
            Value::Boolean(b) => Self::Word(if b { "true" } else { "false" }),
            Value::Number(n) => Self::Number(Decimal::render(n)),
        })
    }
    fn len(&self) -> usize {
        match self {
            Self::Text(t) => t.len(),
            Self::Word(w) => w.len(),
            Self::Number(n) => n.as_bytes().len(),
            Self::Integer(s) => s.len(),
        }
    }
    fn write_short(&self, dst: &mut [u16]) {
        let bytes = match self {
            Self::Text(t) => return dst.copy_from_slice(t),
            Self::Word(w) => w.as_bytes(),
            Self::Number(n) => n.as_bytes(),
            Self::Integer(s) => s.as_bytes(),
        };
        debug_assert!(bytes.is_ascii());
        for (unit, byte) in dst.iter_mut().zip(bytes) {
            *unit = u16::from(*byte);
        }
    }
    fn append(&self, text: &mut Vec<u16>) {
        match self {
            Self::Text(t) => text.extend_from_slice(t),
            Self::Word(w) => text.extend(w.encode_utf16()),
            Self::Number(n) => text.extend(n.as_bytes().iter().copied().map(u16::from)),
            Self::Integer(s) => text.extend(s.encode_utf16()),
        }
    }
}

/// Write the full primitive representation without an intermediate UTF-16 allocation.
pub(super) fn append_primitive(
    output: ruvex_heap::Handle,
    value: Slot,
    program: &crate::Code<'_>,
    heap: &mut Heap,
    work: &mut u64,
) -> Result<(), StorageError> {
    match ruvex_heap::payloads(value) {
        Value::String(ruvex_heap::PayloadKind::Dynamic(h)) => {
            return heap.push_stored_text(output, h, None);
        }
        Value::String(ruvex_heap::PayloadKind::Unit(u)) => {
            return heap.push_fragments(output, &[&[u]]);
        }
        Value::String(ruvex_heap::PayloadKind::Literal(id)) => {
            return heap.push_fragments(output, &[program.text(id).ok_or(StorageError::Kind)?]);
        }
        Value::String(ruvex_heap::PayloadKind::Empty) => return heap.push_fragments(output, &[]),
        _ => {}
    }
    match Part::coerce(view(&value, program, heap), work, heap.available())? {
        Part::Word(w) => heap.push_bytes(output, w.as_bytes()),
        Part::Number(n) => heap.push_bytes(output, n.as_bytes()),
        Part::Integer(n) => heap.push_bytes(output, n.as_bytes()),
        Part::Text(_) => Err(StorageError::Kind),
    }
}

/// Temporary keys cannot borrow heap text across a mutable lookup.
pub(super) fn temporary_key<'a>(
    value: View<'_>,
    work: &mut u64,
    available: usize,
    scratch: &'a mut [u16],
    spare: &mut Vec<u16>,
) -> Result<alloc::borrow::Cow<'a, [u16]>, StorageError> {
    let part = Part::coerce(value, work, available)?;
    if !cfg!(feature = "disable-key-scratch")
        && let Some(dst) = scratch.get_mut(..part.len())
    {
        part.write_short(dst);
        return Ok(alloc::borrow::Cow::Borrowed(dst));
    }
    fill_key(part, core::mem::take(spare)).map(alloc::borrow::Cow::Owned)
}

pub(super) fn key_units(
    value: View<'_>,
    work: &mut u64,
    available: usize,
) -> Result<Vec<u16>, StorageError> {
    owned_key(Part::coerce(value, work, available)?)
}

fn owned_key(part: Part<'_>) -> Result<Vec<u16>, StorageError> {
    fill_key(part, Vec::new())
}

fn fill_key(part: Part<'_>, mut units: Vec<u16>) -> Result<Vec<u16>, StorageError> {
    debug_assert!(units.is_empty());
    units
        .try_reserve_exact(part.len())
        .map_err(|_| StorageError::Allocation)?;
    part.append(&mut units);
    Ok(units)
}

pub(crate) enum Joined {
    Inline(ruvex_heap::PreparedText),
    Buffer(Vec<u16>),
}

pub(crate) fn joined(
    x: View<'_>,
    y: View<'_>,
    store: &Heap,
    mut spare: Option<ruvex_heap::PreparedText>,
    take: impl FnOnce(usize) -> Option<Vec<u16>>,
    prefix: impl Fn(usize) -> bool,
    work: &mut u64,
) -> Result<(Joined, bool), StorageError> {
    let (a, b) = (
        Part::coerce(x, work, store.available())?,
        Part::coerce(y, work, store.available())?,
    );
    let n = a.len().checked_add(b.len()).ok_or(StorageError::Limit)?;
    if let Some((text, reused)) = ruvex_heap::PreparedText::inline(n, &mut spare, |dst| {
        let (left, right) = dst.split_at_mut(a.len());
        a.write_short(left);
        b.write_short(right);
    }) {
        return Ok((Joined::Inline(text), reused));
    }
    // A published prefix needs capacity for subsequent writes. Request
    // the same capacity from the pool as the collector will return.
    let extra = (n >> 3).clamp(32, 256);
    let capacity = if prefix(n)
        && store.available() >= ruvex_heap::text_charge(n + extra)?.saturating_mul(2)
    {
        n + extra
    } else {
        n
    };
    let (mut text, reused) = match spare.and_then(ruvex_heap::PreparedText::into_buffer) {
        Some(t) if t.capacity() == n => (t, true),
        _ => {
            let v = if ruvex_heap::text_charge(capacity)? <= store.available()
                && let Some(v) = take(capacity)
            {
                v
            } else if capacity > n {
                store.buffer(capacity).or_else(|_| store.buffer(n))?
            } else {
                store.buffer(n)?
            };
            (v, false)
        }
    };
    a.append(&mut text);
    b.append(&mut text);
    Ok((Joined::Buffer(text), reused))
}

#[cfg(test)]
mod key_tests {
    use super::*;
    use alloc::borrow::Cow;

    #[test]
    fn numeric_text_storage_preserves_budget_and_conversion() {
        for len in [127, 128, 129] {
            let mut units = alloc::vec![u16::from(b' '); len];
            units[len - 2..].copy_from_slice(&[45, 48]);
            let value = Value::String(units.as_slice());
            assert_eq!(numeric(value, len - 1), Err(StorageError::Limit));
            assert_eq!(numeric(value, len).unwrap().to_bits(), (-0.0f64).to_bits());
            units[len - 1] = 0xd800;
            assert!(numeric(Value::String(&units), len).unwrap().is_nan());
        }
        assert_eq!(numeric(Value::String(&[]), 0), Ok(0.0));
        assert_eq!(numeric(Value::Boolean(true), 0), Ok(1.0));
    }

    #[test]
    fn temporary_keys_match_owned_units_and_budget() {
        let units = [0xd800; 33];
        let words = [0xffff_ffff; 6];
        for input in [
            Value::Null,
            Value::Undefined,
            Value::Boolean(true),
            Value::Number(-0.),
            Value::Number(f64::INFINITY),
            Value::Number(f64::MIN_POSITIVE),
            Value::String(&units[..32]),
            Value::String(&units[..]),
            Value::BigInt {
                negative: true,
                words: &words[..],
            },
        ] {
            let mut scratch = [0u16; 32];
            let (mut a, mut b) = (100_000, 100_000);
            let owned = key_units(input, &mut a, 65536).unwrap();
            let key = temporary_key(input, &mut b, 65536, &mut scratch, &mut Vec::new()).unwrap();
            assert_eq!(key.as_ref(), owned.as_slice());
            assert_eq!(
                matches!(key, Cow::Borrowed(_)),
                !cfg!(feature = "disable-key-scratch") && owned.len() <= 32
            );
            assert_eq!(a, b);
        }
    }
}
