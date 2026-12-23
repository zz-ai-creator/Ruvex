use super::window::{Key, Slot};
use alloc::vec::Vec;

use ruvex_heap::{Heap, StorageError};
use ruvex_value::{Decimal, Value, View};

pub(crate) fn string<'a>(key: Key, program: &'a crate::Code<'a>, store: &'a Heap) -> &'a [u16] {
    match key {
        Key::Empty => &[],
        Key::Literal(id) => program.text(id).expect("verified string constant"),
        Key::Unit(id, i) => core::slice::from_ref(&store.get(id).expect("traced text")[i as usize]),
        Key::Dynamic(id) => store.get(id).expect("task-owned string"),
        Key::Small(_) => unreachable!("integer key as string"),
    }
}

pub(crate) fn view<'a>(slot: &'a Slot, program: &'a crate::Code<'a>, store: &'a Heap) -> View<'a> {
    if let Value::BigInt {
        negative,
        words: Key::Small(words),
    } = slot
    {
        let len = if words[1] == 0 { 1 } else { 2 };
        return Value::BigInt {
            negative: *negative,
            words: &words[..len],
        };
    }
    slot.primitive().expect("primitive operand").map_payloads(
        |key| string(key, program, store),
        |key| match key {
            Key::Empty => &[][..],
            Key::Literal(id) => program.integer(id).expect("verified integer constant"),
            Key::Unit(..) | Key::Small(_) => unreachable!("invalid integer key"),
            Key::Dynamic(id) => store.integer(id).expect("task-owned integer"),
        },
    )
}

pub(crate) fn numeric(value: View<'_>, available: usize) -> Result<f64, StorageError> {
    if let Value::String(units) = value {
        if units.len() > available {
            return Err(StorageError::Limit);
        }
        let mut scratch = [0u8; 128];
        if units.len() <= scratch.len() {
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

pub(super) fn key_units(
    value: View<'_>,
    work: &mut u64,
    available: usize,
) -> Result<Vec<u16>, StorageError> {
    let part = Part::coerce(value, work, available)?;
    let mut units = Vec::new();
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
    let (mut text, reused) = match spare.and_then(ruvex_heap::PreparedText::into_buffer) {
        Some(t) if t.capacity() == n => (t, true),
        _ => (store.buffer(n)?, false),
    };
    a.append(&mut text);
    b.append(&mut text);
    Ok((Joined::Buffer(text), reused))
}
