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
                (
                    Scalar::Number(n),
                    Method::NumberFixed | Method::NumberPrecision | Method::NumberExponential,
                ) => {
                    let default = matches!(first, Value::Undefined);
                    let Some(input) = c.number_step(first)? else {
                        return Ok(None);
                    };
                    let digits = input as i32;
                    let fixed = method == Method::NumberFixed;
                    let precision = method == Method::NumberPrecision;
                    if (precision && default) || (!fixed && !n.is_finite()) {
                        c.property_key(data.value())?
                    } else if !(i32::from(precision)..=100).contains(&digits) {
                        return Err(Failure::Thrown(Exception::RangeError));
                    } else if !n.is_finite() || (fixed && n.abs() >= 1e21) {
                        c.property_key(data.value())?
                    } else {
                        decimal(c, n, method, digits, default)?
                    }
                }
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

// Binary64 has at most 768 significant decimal digits (53 bits times
// 5^1074). Keep an exact guard digit so decimal ties round away from zero.
fn decimal(
    c: &mut Invocation<'_>,
    n: f64,
    method: Method,
    digits: i32,
    default: bool,
) -> Result<alloc::vec::Vec<u16>, Failure> {
    use core::fmt::Write;
    let mut text = alloc::string::String::new();
    text.try_reserve_exact(800)
        .map_err(|_| StorageError::Allocation)?;
    let shortest = method == Method::NumberExponential && default;
    if shortest {
        for u in c.property_key(Value::Number(n.abs()))? {
            text.push(u as u8 as char);
        }
    } else {
        write!(text, "{:.767e}", n.abs()).map_err(|_| StorageError::Kind)?;
    }
    let (mantissa, power) = text.split_once('e').unwrap_or((&text, "0"));
    let point = mantissa.find('.').unwrap_or(mantissa.len());
    let mut buffer = [0u8; 768];
    let mut count = 0;
    let mut exponent = power.parse::<i32>().map_err(|_| StorageError::Kind)? + point as i32 - 1;
    for b in mantissa.bytes().filter(|&b| b != b'.') {
        if b == b'0' && count == 0 {
            exponent -= 1;
            continue;
        }
        buffer[count] = b - b'0';
        count += 1;
    }
    if count == 0 {
        exponent = 0;
        count = 1;
    }
    while count > 1 && buffer[count - 1] == 0 {
        count -= 1;
    }
    let fixed = method == Method::NumberFixed;
    let keep = if fixed {
        exponent + 1 + digits
    } else if shortest {
        count as i32
    } else if method == Method::NumberPrecision {
        digits
    } else {
        digits + 1
    };
    if keep < 0 {
        buffer[0] = 0;
        exponent = 0;
    } else {
        let k = keep as usize;
        let mut carry = buffer[k] >= 5;
        buffer[k] = 0;
        for d in buffer[..k].iter_mut().rev() {
            if !carry {
                break;
            }
            *d = (*d + 1) % 10;
            carry = *d == 0;
        }
        if carry {
            buffer[0] = 1;
            exponent += 1;
        }
    }
    let scientific =
        !fixed && (method == Method::NumberExponential || exponent < -6 || exponent >= keep);
    let start = if scientific { 0 } else { exponent.max(0) };
    let end = if fixed {
        -digits
    } else if scientific {
        1 - keep
    } else {
        (exponent + 1 - keep).min(0)
    };
    text.clear();
    if n < 0. {
        text.push('-');
    }
    for i in (end..=start).rev() {
        if i == -1 {
            text.push('.');
        }
        let index = if scientific { -i } else { exponent - i };
        let d = if index < 0 || index >= keep.max(1) {
            0
        } else {
            buffer[index as usize]
        };
        text.push((b'0' + d) as char);
    }
    if scientific {
        write!(text, "e{exponent:+}").map_err(|_| StorageError::Kind)?;
    }
    let mut units = c.heap.buffer(text.len())?;
    units.extend(text.encode_utf16());
    Ok(units)
}
