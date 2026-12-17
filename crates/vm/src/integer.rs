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

pub(super) fn arithmetic(
    op: Op,
    x: Slot,
    y: Slot,
    program: &ruvex_bytecode::Program,
    heap: &mut Heap,
    work: &mut u64,
) -> Result<Slot, Failure> {
    let (Some(a), Some(b)) = (
        reference(super::view(x, program, heap)),
        reference(super::view(y, program, heap)),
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

/// ECMAScript ToUint32, including non-finite and negative inputs.
pub(super) fn unsigned(n: f64) -> u32 {
    ((n % 4294967296.0) as i64) as u32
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
