//! Primitive semantics. The text and integer payloads change between a register key,
//! a temporary borrowed view and an owned host result.
#![no_std]
extern crate alloc;
use alloc::vec::Vec;
/// ECMAScript ToUint32, including non-finite and negative inputs.
#[inline]
pub fn to_uint32(n: f64) -> u32 {
    // Truncation to i64 followed by narrowing is exact below 2^63.
    // Larger inputs are already integral, but a direct cast saturates.
    if n.abs() < 9223372036854775808.0 {
        (n as i64) as u32
    } else {
        large_uint32(n.to_bits())
    }
}

// At exponent e >= 63 the significand is shifted left by e - 52.
// Only its low word contributes. At e >= 84 even the lowest bit is
// outside the result, and the same zero covers infinities and NaNs.
#[cold]
fn large_uint32(bits: u64) -> u32 {
    let exponent = ((bits >> 52) & 0x7ff) as u32;
    if exponent >= 1023 + 84 {
        return 0;
    }
    let low = (bits as u32) << (exponent - (1023 + 52));
    if bits >> 63 == 0 {
        low
    } else {
        low.wrapping_neg()
    }
}

mod half;
pub use half::{f16round, half_bits, half_value};
mod index;
pub use index::canonical_numeric_index;
mod number;
mod power;
mod sum;
pub use number::{Decimal, parse_number, trim_char};
pub use power::{elementary, exponentiate};
pub use sum::ExactSum;

/// Opaque identity of a live symbol. Only the originating heap can resolve it.
/// The words identify a heap, an entry and a generation, never a pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Symbol(pub [u32; 3]);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value<S = Vec<u16>, I = Vec<u32>, O = core::convert::Infallible> {
    Undefined,
    Null,
    Boolean(bool),
    Number(f64),
    String(S),
    Object(O),
    Symbol(Symbol),
    BigInt { negative: bool, words: I },
}

pub type View<'a> = Value<&'a [u16], &'a [u32]>;

impl<S, I, O> Value<S, I, O> {
    pub fn primitive(self) -> Option<Value<S, I>> {
        Some(match self {
            Self::Undefined => Value::Undefined,
            Self::Null => Value::Null,
            Self::Boolean(b) => Value::Boolean(b),
            Self::Number(n) => Value::Number(n),
            Self::String(s) => Value::String(s),
            Self::BigInt { negative, words } => Value::BigInt { negative, words },
            Self::Symbol(id) => Value::Symbol(id),
            Self::Object(_) => return None,
        })
    }
    pub fn map_payloads<T, J>(
        self,
        f: impl FnOnce(S) -> T,
        g: impl FnOnce(I) -> J,
    ) -> Value<T, J, O> {
        match self {
            Self::Undefined => Value::Undefined,
            Self::Null => Value::Null,
            Self::Boolean(v) => Value::Boolean(v),
            Self::Number(v) => Value::Number(v),
            Self::String(t) => Value::String(f(t)),
            Self::Object(h) => Value::Object(h),
            Self::Symbol(id) => Value::Symbol(id),
            Self::BigInt { negative, words } => Value::BigInt {
                negative,
                words: g(words),
            },
        }
    }
}

impl<S: AsRef<[u16]>, I: AsRef<[u32]>, O> Value<S, I, O> {
    pub fn truthy(&self) -> bool {
        match self {
            Self::Undefined | Self::Null => false,
            Self::Boolean(v) => *v,
            Self::Object(_) | Self::Symbol(_) => true,
            Self::Number(n) => *n != 0.0 && !n.is_nan(),
            Self::String(s) => !s.as_ref().is_empty(),
            Self::BigInt { words, .. } => !words.as_ref().is_empty(),
        }
    }
    pub fn same_value(&self, other: Self) -> bool
    where
        S: PartialEq,
        I: PartialEq,
        O: PartialEq,
    {
        match (self, &other) {
            (Self::Number(x), Self::Number(y)) => {
                (x.is_nan() && y.is_nan()) || x.to_bits() == y.to_bits()
            }
            (x, y) => x == y,
        }
    }
    /// The caller provides scratch space of at least one byte per input unit.
    pub fn numeric(&self, scratch: &mut [u8]) -> Option<f64> {
        Some(match self {
            Self::BigInt { .. } | Self::Symbol(_) | Self::Object(_) => return None,
            Self::Undefined => f64::NAN,
            Self::Null => 0.0,
            Self::Boolean(b) => u8::from(*b) as f64,
            Self::Number(n) => *n,
            Self::String(s) => parse_number(s.as_ref(), scratch)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::View;
    #[test]
    fn equality_relations() {
        assert!(!View::Number(-0.0).same_value(View::Number(0.0)));
        assert!(View::Number(-0.0) == View::Number(0.0));
        assert!(View::Number(f64::NAN).same_value(View::Number(-f64::NAN)));
        assert!(!View::Number(f64::NAN).truthy());
        assert_eq!(View::Null.numeric(&mut []), Some(0.0));
        assert!(View::Undefined.numeric(&mut []).unwrap().is_nan());
        assert!(!View::String(&[]).truthy());
        assert!(View::String(&[0]).truthy());
    }
}
