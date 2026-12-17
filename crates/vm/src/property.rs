//! Read own properties of primitive receivers. Any possible prototype
//! lookup outside the supported key classes must fail explicitly.
use super::{Exception, Failure, Feature, Key, Slot};
use ruvex_heap::Heap;
use ruvex_value::{Value, View};

enum Property {
    Length,
    Unit(usize),
    Absent,
    Prototype,
}

fn text_key(units: &[u16]) -> Property {
    const ZERO: u16 = b'0' as u16;
    const NINE: u16 = b'9' as u16;
    if units.iter().copied().eq("length".encode_utf16()) {
        return Property::Length;
    }
    let Some(&first) = units.first() else {
        return Property::Absent;
    };
    if !(ZERO..=NINE).contains(&first) {
        // No numeric-looking keys on the pristine primitive prototypes.
        return if [b'+', b'-', b'.'].map(u16::from).contains(&first) {
            Property::Absent
        } else {
            Property::Prototype
        };
    }
    if first == ZERO && units.len() > 1 {
        return Property::Absent;
    }
    // In-range String indexes have a unique unsigned decimal spelling.
    // Larger values cannot select a unit on this host.
    let mut at = 0usize;
    for &unit in units {
        if !(ZERO..=NINE).contains(&unit) {
            return Property::Absent;
        }
        let Some(next) = at
            .checked_mul(10)
            .and_then(|n| n.checked_add(usize::from(unit - ZERO)))
        else {
            return Property::Absent;
        };
        at = next;
    }
    Property::Unit(at)
}

fn key(value: View<'_>) -> Property {
    match value {
        Value::String(s) => text_key(s),
        // A numeric -0 converts to "0", unlike the literal string "-0".
        Value::Number(n) if n >= 0.0 && (n as usize) as f64 == n => Property::Unit(n as usize),
        Value::BigInt {
            negative: false,
            words,
        } => match words {
            [] => Property::Unit(0),
            [a] => Property::Unit(*a as usize),
            [a, b] => usize::try_from((u64::from(*b) << 32) | u64::from(*a))
                .map_or(Property::Absent, Property::Unit),
            _ => Property::Absent,
        },
        _ => Property::Absent,
    }
}

pub(super) enum Read {
    Length(usize),
    Unit(u16),
    Absent,
}

pub(super) fn get(base: View<'_>, index: View<'_>) -> Result<Read, Failure> {
    if matches!(base, Value::Undefined | Value::Null) {
        return Err(Failure::Thrown(Exception::TypeError));
    }
    Ok(match (base, key(index)) {
        (Value::String(text), Property::Length) => Read::Length(text.len()),
        (Value::String(text), Property::Unit(i)) => {
            text.get(i).copied().map_or(Read::Absent, Read::Unit)
        }
        (_, Property::Prototype) => return Err(Failure::Unsupported(Feature::PrimitivePrototype)),
        _ => Read::Absent,
    })
}

impl Read {
    pub(super) fn publish(self, heap: &mut Heap) -> Result<Slot, Failure> {
        Ok(match self {
            Self::Length(n) => Value::Number(n as f64),
            Self::Absent => Value::Undefined,
            Self::Unit(u) => {
                let mut text = heap.buffer(1)?;
                text.push(u);
                Value::String(Key::Dynamic(heap.insert(text)?))
            }
        })
    }
}
