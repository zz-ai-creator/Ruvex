//! Numeric views always use little-endian storage, independently of the host.
//! A value read from a view is a snapshot, including 64-bit BigInt elements.
use super::*;
use ruvex_value::{half_bits, half_value};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Element {
    Int8,
    Uint8,
    Uint8Clamped,
    Int16,
    Uint16,
    Int32,
    Uint32,
    Float16,
    Float32,
    Float64,
    BigInt64,
    BigUint64,
}

impl Element {
    pub const ALL: [Self; 12] = [
        Self::Int8,
        Self::Uint8,
        Self::Uint8Clamped,
        Self::Int16,
        Self::Uint16,
        Self::Int32,
        Self::Uint32,
        Self::Float16,
        Self::Float32,
        Self::Float64,
        Self::BigInt64,
        Self::BigUint64,
    ];
    pub const fn name(self) -> &'static str {
        match self {
            Self::Int8 => "Int8Array",
            Self::Uint8 => "Uint8Array",
            Self::Uint8Clamped => "Uint8ClampedArray",
            Self::Int16 => "Int16Array",
            Self::Uint16 => "Uint16Array",
            Self::Int32 => "Int32Array",
            Self::Uint32 => "Uint32Array",
            Self::Float16 => "Float16Array",
            Self::Float32 => "Float32Array",
            Self::Float64 => "Float64Array",
            Self::BigInt64 => "BigInt64Array",
            Self::BigUint64 => "BigUint64Array",
        }
    }
    pub const fn tag(self) -> &'static str {
        match self {
            Self::Int8 => "[object Int8Array]",
            Self::Uint8 => "[object Uint8Array]",
            Self::Uint8Clamped => "[object Uint8ClampedArray]",
            Self::Int16 => "[object Int16Array]",
            Self::Uint16 => "[object Uint16Array]",
            Self::Int32 => "[object Int32Array]",
            Self::Uint32 => "[object Uint32Array]",
            Self::Float16 => "[object Float16Array]",
            Self::Float32 => "[object Float32Array]",
            Self::Float64 => "[object Float64Array]",
            Self::BigInt64 => "[object BigInt64Array]",
            Self::BigUint64 => "[object BigUint64Array]",
        }
    }
    pub const fn width(self) -> Width {
        use Element::*;
        match self {
            Int8 | Uint8 | Uint8Clamped => Width::Byte,
            Int16 | Uint16 | Float16 => Width::Two,
            Int32 | Uint32 | Float32 => Width::Four,
            BigInt64 | BigUint64 | Float64 => Width::Eight,
        }
    }
    pub const fn size(self) -> usize {
        self.width() as usize
    }
    pub const fn bigint(self) -> bool {
        matches!(self, Self::BigInt64 | Self::BigUint64)
    }

    pub fn number_bits(self, x: f64) -> Result<u64, StorageError> {
        use Element::*;
        Ok(match self {
            Uint8Clamped => {
                if x.is_nan() || x <= 0. {
                    0
                } else if x >= 255. {
                    255
                } else {
                    let lower = x as u8;
                    let rest = x - f64::from(lower);
                    u64::from(lower) + u64::from(rest > 0.5 || (rest == 0.5 && lower & 1 == 1))
                }
            }
            Int8 | Uint8 => u64::from(ruvex_value::to_uint32(x) as u8),
            Int16 | Uint16 => u64::from(ruvex_value::to_uint32(x) as u16),
            Int32 | Uint32 => u64::from(ruvex_value::to_uint32(x)),
            Float16 => u64::from(half_bits(x)),
            Float32 => u64::from((x as f32).to_bits()),
            Float64 => x.to_bits(),
            BigInt64 | BigUint64 => return Err(StorageError::Kind),
        })
    }
    pub fn decode(self, bits: u64) -> PropertyValue {
        use Element::*;
        Value::Number(match self {
            Int8 => f64::from(bits as i8),
            Uint8 | Uint8Clamped => f64::from(bits as u8),
            Int16 => f64::from(bits as i16),
            Uint16 => f64::from(bits as u16),
            Int32 => f64::from(bits as i32),
            Uint32 => f64::from(bits as u32),
            Float16 => half_value(bits as u16),
            Float32 => f64::from(f32::from_bits(bits as u32)),
            Float64 => f64::from_bits(bits),
            BigInt64 | BigUint64 => {
                let negative = self == BigInt64 && (bits as i64) < 0;
                let magnitude = if negative { bits.wrapping_neg() } else { bits };
                let words = if magnitude == 0 {
                    PayloadKey::Empty
                } else {
                    PayloadKey::Small([magnitude as u32, (magnitude >> 32) as u32])
                };
                return Value::BigInt { negative, words };
            }
        })
    }

    /// A typed store receives an already converted primitive. BigInt inputs
    /// are reduced modulo 2^64 before crossing into heap operations.
    pub fn bits(self, value: PropertyValue) -> Result<u64, StorageError> {
        match value {
            Value::Number(n) => self.number_bits(n),
            Value::BigInt { negative, words } if self.bigint() => {
                let n = match words.kind() {
                    crate::PayloadKind::Empty => 0,
                    crate::PayloadKind::Small([lo, hi]) => u64::from(lo) | (u64::from(hi) << 32),
                    _ => return Err(StorageError::Kind),
                };
                Ok(if negative { n.wrapping_neg() } else { n })
            }
            _ => Err(StorageError::Kind),
        }
    }
}
