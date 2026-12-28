//! Allocation-free operations on decoded scalars. Callers keep the original
//! operands and validate the lifetime of any references. A fallback reports
//! what remains to be done before any conversion, lookup or observable effect.
//! Conversion order, concatenation, loose equality and BigInt operations
//! belong to the enclosing operator.
use crate::{numeric, value::Scalar};
mod power;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Undefined,
    Null,
    Boolean,
    Number,
    Object,
    String,
    Symbol,
    BigInt,
}

impl Kind {
    pub fn of(value: Scalar<'_>) -> Self {
        match value {
            Scalar::Undefined => Self::Undefined,
            Scalar::Null => Self::Null,
            Scalar::Bool(_) => Self::Boolean,
            Scalar::Number(_) => Self::Number,
            Scalar::Object(_) => Self::Object,
            Scalar::String(_) => Self::String,
            Scalar::Symbol(_) => Self::Symbol,
            Scalar::BigInt { .. } => Self::BigInt,
        }
    }
}

/// Binary operand kinds are always in source order. Equality requests
/// content for two values of the same kind, truth for a single value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fallback {
    Unary(Unary, Kind),
    Binary(Binary, Kind, Kind),
    Relation(Relation, Kind, Kind),
    Equality(Equality, Kind),
    Truth(Kind),
}

/// Truncate a binary64 value toward zero and keep the low 32 integer bits.
/// A saturating cast loses those bits for large, finite operands.
#[inline]
pub fn to_uint32(value: f64) -> u32 {
    let bits = value.to_bits();
    let exponent = ((bits >> 52) & 0x7ff) as i32 - 1023;
    // Smaller magnitudes truncate to zero. From 2^84 onward consecutive
    // finite values are multiples of 2^32. This also excludes NaN and infinity.
    if !(0..84).contains(&exponent) {
        return 0;
    }
    let significand = (1u64 << 52) | (bits & ((1u64 << 52) - 1));
    let low = if exponent < 52 {
        (significand >> (52 - exponent)) as u32
    } else {
        (significand as u32) << (exponent - 52)
    };
    if value.is_sign_negative() {
        low.wrapping_neg()
    } else {
        low
    }
}

#[inline]
pub fn to_int32(value: f64) -> i32 {
    to_uint32(value) as i32
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Unary {
    Plus,
    Negate,
    Increment,
    Decrement,
    BitNot,
}

impl Unary {
    /// Increment and decrement return the new number. Reference evaluation
    /// and selection of the prefix or postfix result are separate.
    #[inline]
    pub fn apply(self, value: f64) -> f64 {
        match self {
            Self::Plus => value,
            Self::Negate => -value,
            Self::Increment => value + 1.0,
            Self::Decrement => value - 1.0,
            Self::BitNot => f64::from(!to_int32(value)),
        }
    }

    #[inline]
    pub fn checked(self, value: Scalar<'_>) -> Result<f64, Fallback> {
        numeric::number(value)
            .map(|n| self.apply(n))
            .ok_or_else(|| Fallback::Unary(self, Kind::of(value)))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Binary {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    And,
    Or,
    Xor,
    Left,
    Right,
    LogicalRight,
    Pow,
}

impl Binary {
    /// Arithmetic stays in binary64 across the signed 32-bit boundary.
    /// Only bitwise operations convert to integers. The wrapping shifts
    /// use the low five bits of the shift count.
    #[inline]
    pub fn apply(self, x: f64, y: f64) -> f64 {
        match self {
            Self::Add => x + y,
            Self::Subtract => x - y,
            Self::Multiply => x * y,
            Self::Divide => x / y,
            Self::Remainder => x % y,
            Self::And => f64::from(to_int32(x) & to_int32(y)),
            Self::Or => f64::from(to_int32(x) | to_int32(y)),
            Self::Xor => f64::from(to_int32(x) ^ to_int32(y)),
            Self::Left => f64::from(to_int32(x).wrapping_shl(to_uint32(y))),
            Self::Right => f64::from(to_int32(x).wrapping_shr(to_uint32(y))),
            Self::LogicalRight => f64::from(to_uint32(x).wrapping_shr(to_uint32(y))),
            Self::Pow => power::pow(x, y),
        }
    }

    #[inline]
    pub fn checked<'d>(self, left: Scalar<'d>, right: Scalar<'d>) -> Result<f64, Fallback> {
        match (numeric::number(left), numeric::number(right)) {
            (Some(x), Some(y)) => Ok(self.apply(x, y)),
            _ => Err(Fallback::Binary(self, Kind::of(left), Kind::of(right))),
        }
    }
}

/// Number predicates observe the input type without converting it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Predicate {
    Nullish,
    Number,
    Finite,
    NaN,
    Integer,
    SafeInteger,
    NegativeZero,
}

// Binary64 has 52 explicit significand bits. At exponent 52 every
// finite value is integral, and the next binade starts at 2^53.
#[inline]
fn integer<const SAFE: bool>(n: f64) -> bool {
    let bits = n.to_bits();
    let exponent = ((bits >> 52) & 0x7ff) as i32 - 1023;
    if exponent >= 52 {
        return if SAFE {
            exponent == 52
        } else {
            exponent < 1024
        };
    }
    if exponent < 0 {
        return bits << 1 == 0;
    }
    // Discard the sign, exponent and integral fraction bits. The shift
    // is in 12..=63, leaving only the fractional remainder.
    bits << (12 + exponent) == 0
}

impl Predicate {
    #[inline]
    pub fn test(self, value: Scalar<'_>) -> bool {
        match self {
            Self::Nullish => numeric::nullish(value),
            Self::Number => numeric::number(value).is_some(),
            Self::Finite => numeric::number(value).is_some_and(f64::is_finite),
            Self::NaN => numeric::number(value).is_some_and(f64::is_nan),
            Self::Integer => numeric::number(value).is_some_and(integer::<false>),
            Self::SafeInteger => numeric::number(value).is_some_and(integer::<true>),
            Self::NegativeZero => {
                numeric::number(value).is_some_and(|n| n.to_bits() == (-0.0f64).to_bits())
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Relation {
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
}

impl Relation {
    #[inline]
    pub fn checked<'d>(self, left: Scalar<'d>, right: Scalar<'d>) -> Result<bool, Fallback> {
        let (Some(x), Some(y)) = (numeric::number(left), numeric::number(right)) else {
            return Err(Fallback::Relation(self, Kind::of(left), Kind::of(right)));
        };
        Ok(match self {
            Self::Less => x < y,
            Self::LessEqual => x <= y,
            Self::Greater => x > y,
            Self::GreaterEqual => x >= y,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Equality {
    Strict,
    SameValue,
    SameValueZero,
}

impl Equality {
    #[inline]
    pub fn numbers(self, x: f64, y: f64) -> bool {
        match self {
            Self::Strict => x == y,
            Self::SameValue => x.to_bits() == y.to_bits() || x.is_nan() && y.is_nan(),
            Self::SameValueZero => x == y || x.is_nan() && y.is_nan(),
        }
    }

    /// Objects and symbols have identity. Strings and BigInts require their
    /// owners to compare contents, even when the handles happen to coincide.
    #[inline]
    pub fn checked<'d>(self, left: Scalar<'d>, right: Scalar<'d>) -> Result<bool, Fallback> {
        use Scalar::*;
        match (left, right) {
            (Undefined, Undefined) | (Null, Null) => Ok(true),
            (Bool(x), Bool(y)) => Ok(x == y),
            (Number(x), Number(y)) => Ok(self.numbers(x, y)),
            (Object(x), Object(y)) | (Symbol(x), Symbol(y)) => Ok(x == y),
            (String(_), String(_)) => Err(Fallback::Equality(self, Kind::String)),
            (BigInt { .. }, BigInt { .. }) => Err(Fallback::Equality(self, Kind::BigInt)),
            _ => Ok(false),
        }
    }
}

/// Ordinary objects and symbols are truthy. The owner resolves empty text
/// and zero magnitude without converting or evaluating an object.
#[inline]
pub fn truth(value: Scalar<'_>) -> Result<bool, Fallback> {
    match value {
        Scalar::Undefined | Scalar::Null => Ok(false),
        Scalar::Bool(b) => Ok(b),
        Scalar::Number(n) => Ok(n != 0.0 && !n.is_nan()),
        Scalar::Object(_) | Scalar::Symbol(_) => Ok(true),
        Scalar::String(_) => Err(Fallback::Truth(Kind::String)),
        Scalar::BigInt { .. } => Err(Fallback::Truth(Kind::BigInt)),
    }
}

impl ruvex_value::NumberOp for Binary {
    #[inline]
    fn apply(self, x: f64, y: f64) -> f64 {
        Binary::apply(self, x, y)
    }
}
