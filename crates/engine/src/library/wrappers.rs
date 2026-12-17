//! Explicit primitive conversion and branded receiver operations.
use super::*;
use ruvex_heap::{PayloadKey, Scalar};

pub(super) fn wrap(c: &mut Invocation<'_>, value: Slot) -> Step {
    if let Value::String(key) = value {
        return Ok(Some(c.string_object(key)?));
    }
    let data =
        Scalar::from_value(value).ok_or(Failure::Unsupported(Feature::PrimitivePrototype))?;
    let proto = standard::scalar_prototype(c.heap, data)?;
    Ok(Some(Value::Object(c.heap.scalar_object(data, proto)?)))
}

pub(super) fn call(c: &mut Invocation<'_>, first: Slot, method: Method) -> Step {
    match method {
        Method::Number | Method::Boolean => {
            let value = if method == Method::Boolean {
                Value::Boolean(c.truthy(first))
            } else if c.count == 0 {
                Value::Number(0.)
            } else {
                let Some(n) = c.explicit_number_step(first)? else {
                    return Ok(None);
                };
                Value::Number(n)
            };
            if c.construct {
                wrap(c, value)
            } else {
                Ok(Some(value))
            }
        }
        Method::IsFinite | Method::IsInteger | Method::IsNaN | Method::IsSafeInteger => {
            let yes = match first {
                Value::Number(n) => match method {
                    Method::IsFinite => n.is_finite(),
                    Method::IsNaN => n.is_nan(),
                    Method::IsInteger => n % 1. == 0.,
                    _ => n.abs() <= 9007199254740991. && n % 1. == 0.,
                },
                _ => false,
            };
            Ok(Some(Value::Boolean(yes)))
        }
        _ => {
            let data = match c.receiver {
                Value::Object(h) => c.heap.scalar_data(h)?,
                _ => Scalar::from_value(c.receiver),
            }
            .ok_or(TYPE)?;
            let units = match (data, method) {
                (Scalar::Number(_), Method::NumberValue)
                | (Scalar::Boolean(_), Method::BooleanValue) => return Ok(Some(data.value())),
                (Scalar::Boolean(_), Method::BooleanToString) => c.property_key(data.value())?,
                (Scalar::Number(n), Method::NumberToString) => {
                    let radix = if matches!(first, Value::Undefined) {
                        10
                    } else {
                        let Some(r) = c.number_step(first)? else {
                            return Ok(None);
                        };
                        let base = r as u32;
                        if !(2..=36).contains(&base) {
                            return Err(Failure::Thrown(Exception::RangeError));
                        }
                        base
                    };
                    if radix == 10 || !n.is_finite() || n == 0. {
                        c.property_key(data.value())?
                    } else {
                        radix_digits(c, n, radix)?
                    }
                }
                _ => return Err(TYPE),
            };
            Ok(Some(Value::String(PayloadKey::Dynamic(
                c.heap.insert(units)?,
            ))))
        }
    }
}

// A finite binary64 has at most 1024 integer and 1074 fractional bits.
// Keep the entire integer in limbs so division by odd radices never rounds.
fn radix_digits(c: &Invocation<'_>, n: f64, radix: u32) -> Result<alloc::vec::Vec<u16>, Failure> {
    const DIGITS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut fraction = n.abs() % 1.;
    if fraction != 0. && !radix.is_power_of_two() {
        return Err(UNKNOWN);
    }
    let bits = n.abs().to_bits();
    let exponent = (bits >> 52) as i32 - 1023;
    let mantissa = bits & ((1 << 52) - 1) | (1 << 52);
    let mut limbs = [0u32; 32];
    let mut count = 0;
    for i in 0..=52 {
        let bit = exponent - 52 + i;
        if bit >= 0 && (mantissa >> i) & 1 != 0 {
            let at = bit as usize / 32;
            limbs[at] |= 1 << (bit % 32);
            count = at + 1;
        }
    }
    let mut bytes = [0u8; 1078];
    let mut len = 0;
    if n < 0. {
        bytes[0] = b'-';
        len = 1;
    }
    let start = len;
    loop {
        let mut rem = 0u64;
        for word in limbs[..count].iter_mut().rev() {
            let full = rem << 32 | u64::from(*word);
            *word = (full / u64::from(radix)) as u32;
            rem = full % u64::from(radix);
        }
        bytes[len] = DIGITS[rem as usize];
        len += 1;
        while count > 0 && limbs[count - 1] == 0 {
            count -= 1;
        }
        if count == 0 {
            break;
        }
    }
    bytes[start..len].reverse();
    if fraction != 0. {
        bytes[len] = b'.';
        len += 1;
        while fraction != 0. {
            fraction *= f64::from(radix);
            bytes[len] = DIGITS[fraction as usize];
            len += 1;
            fraction %= 1.;
        }
    }
    let mut units = c.heap.buffer(len)?;
    units.extend(bytes[..len].iter().copied().map(u16::from));
    Ok(units)
}

pub(super) fn bigint(c: &mut Invocation<'_>, first: Slot, method: Method) -> Step {
    match method {
        Method::BigInt => c.bigint_step(first, None),
        Method::AsIntN | Method::AsUintN => {
            if c.cursor == 0 {
                let Some(width) = c.number_step(first)? else {
                    return Ok(None);
                };
                // ToIndex truncates toward zero, including negative fractions.
                if width <= -1. || width >= 9007199254740992. {
                    return Err(Failure::Thrown(Exception::RangeError));
                }
                c.length = width as u64;
                c.cursor = 1;
                c.phase = 0;
            }
            let value = c.argument(1)?;
            c.bigint_step(value, Some((c.length, method == Method::AsIntN)))
        }
        _ => {
            let receiver = match c.receiver {
                Value::Object(h) => c.heap.scalar_data(h)?,
                _ => Scalar::from_value(c.receiver),
            };
            let Some(data @ Scalar::BigInt { .. }) = receiver else {
                return Err(TYPE);
            };
            if method == Method::BigIntValue {
                return Ok(Some(data.value()));
            }
            let radix = if method == Method::BigIntLocale || matches!(first, Value::Undefined) {
                10
            } else {
                let Some(n) = c.number_step(first)? else {
                    return Ok(None);
                };
                let radix = n as u32;
                if !(2..=36).contains(&radix) {
                    return Err(Failure::Thrown(Exception::RangeError));
                }
                radix
            };
            Ok(Some(c.bigint_text(data.value(), radix)?))
        }
    }
}
