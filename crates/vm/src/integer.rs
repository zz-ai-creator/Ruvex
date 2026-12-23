//! BigInt branches share the ordinary register instruction stream.
use super::{
    Exception, Failure,
    window::{Key, Slot},
};
use alloc::string::String;
use core::cmp::Ordering;
use ruvex_bytecode::Op;
use ruvex_heap::{Heap, StorageError};
use ruvex_integer::{BitOp, Budget, Error, Integer, Ref};
use ruvex_value::{Value, View};

pub(super) fn storage(e: Error) -> StorageError {
    match e {
        Error::Allocation => StorageError::Allocation,
        Error::Work => StorageError::Work,
        Error::Limit => StorageError::Limit,
        Error::Syntax | Error::NegativeExponent | Error::DivisionByZero => StorageError::Kind,
    }
}

/// Produce a host-owned decimal representation, without the literal suffix.
pub fn format_integer(negative: bool, words: &[u32]) -> Result<String, StorageError> {
    let mut work = ruvex_integer::DEFAULT_WORK;
    Ref::new(negative, words)
        .decimal(&mut Budget::new(&mut work, 8 << 20))
        .map_err(storage)
}

pub(super) fn reference(view: View<'_>) -> Option<Ref<'_>> {
    match view {
        Value::BigInt { negative, words } => Some(Ref::new(negative, words)),
        _ => None,
    }
}

/// Reduce a ToBigInt operand without losing precision through a Number.
/// Parsing text consumes the same work budget as explicit BigInt conversion.
pub(super) fn bits64(value: View<'_>, work: &mut u64, available: usize) -> Result<u64, Failure> {
    let parsed;
    let (negative, words) = match value {
        Value::BigInt { negative, words } => (negative, words),
        Value::Boolean(flag) => return Ok(u64::from(flag)),
        Value::String(text) => {
            parsed =
                Integer::from_text(text, &mut Budget::new(work, available)).map_err(
                    |e| match e {
                        Error::Syntax => Failure::Thrown(Exception::SyntaxError),
                        _ => Failure::Storage(storage(e)),
                    },
                )?;
            (parsed.negative, &parsed.words[..])
        }
        _ => return Err(Failure::Thrown(Exception::TypeError)),
    };
    Ok(low_bits(negative, words))
}

pub(super) fn low_bits(negative: bool, words: &[u32]) -> u64 {
    let magnitude = u64::from(words.first().copied().unwrap_or(0))
        | (u64::from(words.get(1).copied().unwrap_or(0)) << 32);
    if negative {
        magnitude.wrapping_neg()
    } else {
        magnitude
    }
}

pub(super) fn arithmetic(
    op: Op,
    x: Slot,
    y: Slot,
    program: &crate::Code<'_>,
    heap: &mut Heap,
    work: &mut u64,
) -> Result<Slot, Failure> {
    let (Some(a), Some(b)) = (
        reference(super::view(&x, program, heap)),
        reference(super::view(&y, program, heap)),
    ) else {
        return Err(Failure::Thrown(Exception::TypeError));
    };
    let mut budget = Budget::new(work, heap.available());
    let result = match op {
        Op::Increment => a.add(Ref::new(false, &[1]), &mut budget),
        Op::Decrement => a.subtract(Ref::new(false, &[1]), &mut budget),
        Op::Plus => a.add(b, &mut budget),
        Op::Minus => a.subtract(b, &mut budget),
        Op::Power => a.power(b, &mut budget),
        Op::Times => a.multiply(b, &mut budget),
        Op::Quotient => a.div_rem(b, &mut budget).map(|v| v.0),
        Op::Rem => a.div_rem(b, &mut budget).map(|v| v.1),
        Op::BitAnd => a.bitwise(b, BitOp::And, &mut budget),
        Op::BitOr => a.bitwise(b, BitOp::Or, &mut budget),
        Op::BitXor => a.bitwise(b, BitOp::Xor, &mut budget),
        Op::BitNot => a.bitwise(Ref::new(true, &[1]), BitOp::Xor, &mut budget),
        Op::ShiftLeft | Op::ShiftRight => a.shift(b, op == Op::ShiftLeft, &mut budget),
        Op::LogicalRight => return Err(Failure::Thrown(Exception::TypeError)),
        _ => unreachable!("arithmetic operation"),
    }
    .map_err(|e| {
        if matches!(e, Error::DivisionByZero | Error::NegativeExponent) {
            Failure::Thrown(Exception::RangeError)
        } else {
            Failure::Storage(storage(e))
        }
    })?;
    let key = heap.insert_integer(result.words)?;
    Ok(Value::BigInt {
        negative: result.negative,
        words: Key::Dynamic(key),
    })
}

pub(super) fn compare(
    a: Ref<'_>,
    b: View<'_>,
    work: &mut u64,
    bytes: usize,
) -> Result<Option<Ordering>, StorageError> {
    if let Some(other) = reference(b) {
        return Ok(Some(a.compare(other)));
    }
    if let Value::String(text) = b {
        return match Integer::from_text(text, &mut Budget::new(work, bytes)) {
            Ok(other) => Ok(Some(a.compare(other.borrow()))),
            Err(Error::Syntax) => Ok(None),
            Err(e) => Err(storage(e)),
        };
    }
    Ok(a.compare_float(b.numeric(&mut []).expect("primitive numeric conversion")))
}

/// Integral powers of two have an empty significand fraction. Narrow
/// only exact magnitudes and restore the dividend sign, including -0.
#[inline]
pub(super) fn remainder(x: f64, y: f64) -> f64 {
    let bits = y.abs().to_bits();
    if bits & ((1 << 52) - 1) == 0 && (1023..1055).contains(&(bits >> 52)) {
        let n = x.abs() as u32;
        if f64::from(n) == x.abs() {
            let mask = (1u32 << ((bits >> 52) - 1023)) - 1;
            return f64::from(n & mask).copysign(x);
        }
    }
    x % y
}

pub(super) use ruvex_value::to_uint32 as unsigned;

/// Both primitive register inputs and the results of observable conversions
/// use this same ToInt32/ToUint32 operation. BigInts never pass through it.
#[inline]
pub(super) fn bitwise(op: Op, a: f64, b: f64) -> f64 {
    let a = unsigned(a);
    let b = unsigned(b);
    match op {
        Op::BitAnd => f64::from((a & b) as i32),
        Op::BitOr => f64::from((a | b) as i32),
        Op::BitXor => f64::from((a ^ b) as i32),
        Op::ShiftLeft => f64::from((a << (b & 31)) as i32),
        Op::ShiftRight => f64::from((a as i32) >> (b & 31)),
        Op::LogicalRight => f64::from(a >> (b & 31)),
        _ => unreachable!("binary bitwise operation"),
    }
}

pub(super) fn equal(
    a: View<'_>,
    b: View<'_>,
    work: &mut u64,
    bytes: usize,
) -> Result<bool, StorageError> {
    match (a, b) {
        (Value::Symbol(_), _) | (_, Value::Symbol(_)) => Ok(a == b),
        (Value::Undefined | Value::Null, Value::Undefined | Value::Null) => Ok(true),
        (Value::Undefined | Value::Null, _) | (_, Value::Undefined | Value::Null) => Ok(false),
        (a @ Value::BigInt { .. }, b) | (b, a @ Value::BigInt { .. }) => {
            Ok(compare(reference(a).unwrap(), b, work, bytes)? == Some(Ordering::Equal))
        }
        (Value::String(x), Value::String(y)) => Ok(x == y),
        _ => Ok(super::numeric(a, bytes)? == super::numeric(b, bytes)?),
    }
}

#[cfg(test)]
mod tests {
    use super::unsigned;

    #[test]
    fn masked_remainders_preserve_number_semantics() {
        for exp in 0u64..=2047 {
            let y = f64::from_bits(exp << 52);
            for x in [
                0.,
                0.5,
                1.,
                17.,
                65535.,
                u32::MAX as f64,
                4294967296.,
                f64::MAX,
                f64::INFINITY,
                f64::NAN,
            ] {
                for a in [x, -x] {
                    for b in [y, -y, y + 0.5, 7.] {
                        let result = super::remainder(a, b);
                        let expected = a % b;
                        assert!(
                            result.to_bits() == expected.to_bits()
                                || (result.is_nan() && expected.is_nan())
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn to_uint32_matches_modulo_for_all_exponents() {
        for exponent in 0..=2047u64 {
            for sign in [0, 1u64 << 63] {
                for fraction in [0, 1, (1 << 20) - 1, 1 << 31, 0x123456789abcd, (1 << 52) - 1] {
                    let n = f64::from_bits(sign | (exponent << 52) | fraction);
                    let reference = ((n % 4294967296.0) as i64) as u32;
                    assert_eq!(unsigned(n), reference, "{n:?}");
                }
            }
        }
    }
}
