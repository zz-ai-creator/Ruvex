//! Domain-local values preserve raw numbers and all 48 identity bits.
//!
//! [`Wide`] keeps explicit tags in memory and registers. [`Packed`] reserves
//! seven negative NaN prefixes for tags in both places. [`Mixed`] decodes
//! packed memory into explicit registers and encodes it again on store.
//! These layouts share the same operations through [`Column`]. Nothing in a
//! value word depends on a machine address or can serve as a portable image.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;
use ruvex_identity as identity;
pub mod numeric;
/// Static operation boundary. Callers supply arithmetic without coupling
/// slot ownership to any operator implementation.
pub trait NumberOp {
    fn apply(self, x: f64, y: f64) -> f64;
}
mod column;
mod storage;
pub use column::{Column, Layout, Mixed, Packed, Wide};
pub use storage::{CellRef, Escapes, Input, Slot};

use crate::identity::{Heap, Local};
#[cfg(test)]
use core::num::NonZeroU64;

/// A decoded, copyable value. A reference remains subject to owner and
/// generation checks in its destination heap.
#[repr(u8, align(8))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scalar<'d> {
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    Object(Local<'d>),
    String(Local<'d>),
    Symbol(Local<'d>),
    BigInt { negative: bool, words: Local<'d> },
}
const _: () = assert!(size_of::<Scalar>() == 16);

impl<'d> Scalar<'d> {
    pub fn validate_root<O, S, Y, I>(
        self,
        key: Local<'d>,
        objects: &Heap<'d, O>,
        strings: &Heap<'d, S>,
        symbols: &Heap<'d, Y>,
        words: &Heap<'d, I>,
    ) -> Result<(), crate::identity::Error> {
        let valid = match self {
            Scalar::Object(_) => objects.get(key).is_some(),
            Scalar::String(_) => strings.get(key).is_some(),
            Scalar::Symbol(_) => symbols.get(key).is_some(),
            Scalar::BigInt { .. } => words.get(key).is_some(),
            _ => false,
        };
        if !valid {
            return Err(crate::identity::Error::Invalid);
        }
        Ok(())
    }

    pub fn reference(self) -> Option<Local<'d>> {
        match self {
            Self::Object(id) | Self::String(id) | Self::Symbol(id) => Some(id),
            Self::BigInt { words, .. } => Some(words),
            Self::Undefined | Self::Null | Self::Bool(_) | Self::Number(_) => None,
        }
    }
}

const BASE: u64 = 0xfff9 << 48;
#[cfg(test)]
const MASK: u64 = (1 << 48) - 1;
const OBJ: u64 = 0xfffa;
const STR: u64 = 0xfffb;
const SYM: u64 = 0xfffc;
const POS: u64 = 0xfffd;
const NEG: u64 = 0xfffe;
const NAN: u64 = 0xffff;
/// Never serialize the word. Reference payloads are tied to a local domain.
/// The original bits of conflicting NaNs live in a separately bounded heap.
#[repr(transparent)]
#[derive(Debug, Clone, Copy)]
pub struct Boxed<'d>(ruvex_identity::Tagged<'d, OBJ, { BASE | 4 }>);
const _: () = assert!(size_of::<Boxed>() == 8 && size_of::<Option<Boxed>>() == 8);
impl<'d> Boxed<'d> {
    #[inline(always)]
    const fn from_bits(bits: u64) -> Self {
        Self(ruvex_identity::Tagged::literal(bits))
    }
    #[inline(always)]
    fn bits(self) -> u64 {
        self.0.bits()
    }
    #[inline(always)]
    fn tagged(tag: u64, id: Local<'d>) -> Self {
        Self(ruvex_identity::Tagged::reference(tag, id))
    }
    #[inline(always)]
    pub fn object(h: Local<'d>) -> Self {
        Self::tagged(OBJ, h)
    }
    #[inline(always)]
    pub fn object_key(self) -> Option<Local<'d>> {
        let bits = self.bits();
        if bits >> 48 == OBJ {
            self.0.handle()
        } else {
            None
        }
    }
    #[inline(always)]
    pub fn read_object<'a, T>(self, store: &'a Heap<'d, T>) -> Option<&'a T> {
        let v = self.bits();
        if v >> 48 != OBJ {
            return None;
        }
        store.get(self.0.handle()?)
    }
    #[inline(always)]
    pub fn nullish(self) -> bool {
        self.bits().wrapping_sub(BASE) < 2
    }
    /// Conflicting numeric payloads must first acquire an escape root.
    #[inline]
    fn inline(v: Scalar<'d>) -> Result<Self, u64> {
        use Scalar::*;
        Ok(match v {
            Null => Self::from_bits(BASE + 1),
            Undefined => Self::from_bits(BASE),
            Bool(b) => Self::from_bits(BASE + 2 + b as u64),
            Number(x) if x.to_bits() >= BASE => return Err(x.to_bits()),
            Number(x) => Self::from_bits(x.to_bits()),
            Object(h) => Self::object(h),
            String(h) => Self::tagged(STR, h),
            Symbol(h) => Self::tagged(SYM, h),
            BigInt { negative, words } => Self::tagged(if negative { NEG } else { POS }, words),
        })
    }
    #[inline]
    fn escape(self) -> Option<Local<'d>> {
        let bits = self.bits();
        if bits >> 48 == NAN {
            self.0.handle()
        } else {
            None
        }
    }
    #[inline]
    fn decode(self, escapes: &storage::Escapes<'d>) -> Option<Scalar<'d>> {
        self.decode_in(Some(escapes))
    }
    #[inline]
    fn decode_in(self, escapes: Option<&storage::Escapes<'d>>) -> Option<Scalar<'d>> {
        use Scalar::*;
        let v = self.bits();
        if v < BASE {
            return Some(Number(f64::from_bits(v)));
        }
        // Singleton codes are adjacent and carry no local identity.
        if v < BASE + 4 {
            return Some(match v as u8 {
                0 => Undefined,
                1 => Null,
                _ => Bool(v & 1 != 0),
            });
        }
        if v >> 48 == NAN {
            return self.decode_escape(escapes);
        }
        let id = self.0.handle()?;
        Some(match v >> 48 {
            OBJ => Object(id),
            STR => String(id),
            SYM => Symbol(id),
            POS | NEG => BigInt {
                negative: v >> 48 == NEG,
                words: id,
            },

            _ => return None,
        })
    }

    #[cold]
    #[inline(never)]
    fn decode_escape(self, escapes: Option<&storage::Escapes<'d>>) -> Option<Scalar<'d>> {
        Some(Scalar::Number(f64::from_bits(
            escapes?.bits(self.0.handle()?)?,
        )))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::{Error, with_domain};
    use storage::{Escapes, Input, Slot};
    fn numeric<'d>(v: Boxed<'d>, t: &Escapes<'d>) -> Option<u64> {
        match v.decode(t)? {
            Scalar::Number(n) => Some(n.to_bits()),
            _ => None,
        }
    }
    #[test]
    fn numerics() {
        with_domain(NonZeroU64::MIN, |d| {
            let mut t = Escapes::new(d, 1, true).unwrap();
            let mut b = Boxed::EMPTY;
            let mut count = 0;
            for hi in 0..=65535u64 {
                for lo in [0, 1, 4, 0x8000_0000_1234, MASK] {
                    let bits = hi << 48 | lo;
                    b.write(Input::Wide(Scalar::Number(f64::from_bits(bits))), &mut t)
                        .unwrap();
                    assert_eq!(numeric(b, &t), Some(bits));
                    assert!(!b.nullish() && b.object_key().is_none());
                    assert!(Some(b).is_some());
                    count += t.len();
                    b.write(Input::Wide(Scalar::Undefined), &mut t).unwrap();
                    assert_eq!(t.len(), 0);
                }
            }
            assert_eq!(count, 35)
        })
    }
    #[test]
    fn stale_collision() {
        with_domain(NonZeroU64::MIN, |d| {
            let mut t = Escapes::new(d, 1, true).unwrap();
            let mut other = Escapes::new(d, 1, true).unwrap();
            let mut a = Boxed::EMPTY;
            let mut b = Boxed::EMPTY;
            let mut c = Boxed::EMPTY;
            let value = Input::Wide(Scalar::Number(f64::from_bits(!0)));
            let next = Input::Wide(Scalar::Number(f64::from_bits(BASE | 4)));
            a.write(value, &mut t).unwrap();
            c.write(value, &mut other).unwrap();
            assert!(a.decode(&other).is_none());
            assert_eq!(b.write(value, &mut t), Err(Error::Limit));
            b.write(a.input(), &mut t).unwrap();
            assert_eq!(a.write(next, &mut t), Err(Error::Limit));
            let old = a;
            a.write(Input::Wide(Scalar::Null), &mut t).unwrap();
            assert_eq!(numeric(old, &t), Some(!0));
            b.write(next, &mut t).unwrap();
            assert!(old.decode(&t).is_none());
            assert_eq!(b.write(old.input(), &mut t), Err(Error::Invalid));
            assert_eq!(numeric(b, &t), Some(BASE | 4));
            b.write(Input::Wide(Scalar::Null), &mut t).unwrap();
            assert_eq!(t.len(), 0);
            b.write(value, &mut t).unwrap();
            assert!(old.decode(&t).is_none());
            assert_eq!(numeric(b, &t), Some(!0));
        })
    }
    #[test]
    fn singleton_range_is_checked_before_the_low_byte() {
        for (i, v) in [
            Scalar::Undefined,
            Scalar::Null,
            Scalar::Bool(false),
            Scalar::Bool(true),
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(Boxed::from_bits(BASE + i as u64).decode_in(None), Some(v));
            assert_eq!(
                Boxed::from_bits(BASE + 256 + i as u64).decode_in(None),
                None
            );
        }
        let Some(Scalar::Number(n)) = Boxed::from_bits(BASE - 1).decode_in(None) else {
            panic!("expected inline NaN");
        };
        assert_eq!(n.to_bits(), BASE - 1);
        assert_eq!(Boxed::from_bits(BASE + 5).decode_in(None), None);
    }

    #[test]
    fn typed_variants_and_reuse() {
        with_domain(NonZeroU64::MIN, |d| {
            let mut a = d.heap(1).unwrap();
            let mut b = d.heap(1).unwrap();
            let t = Escapes::new(d, 0, true).unwrap();
            let x = a.insert(17).unwrap();
            b.insert(11).unwrap();
            use Scalar::*;
            for v in [
                Null,
                Undefined,
                Bool(true),
                Bool(false),
                Object(x),
                String(x),
                Symbol(x),
                BigInt {
                    words: x,
                    negative: true,
                },
                BigInt {
                    words: x,
                    negative: false,
                },
            ] {
                let z = Boxed::inline(v).unwrap();
                assert_eq!(z.decode(&t), Some(v));
                assert_eq!(z.nullish(), matches!(v, Null | Undefined));
                assert_eq!(
                    z.read_object(&a).copied(),
                    matches!(v, Object(_)).then_some(17)
                );
                assert!(z.read_object(&b).is_none());
            }
            let empty = [None, Some(Boxed::inline(Undefined).unwrap())];
            assert!(empty[0].is_none() && empty[1].is_some());
            let old = Boxed::object(x);
            a.remove(x).unwrap();
            let fresh = a.insert(3).unwrap();
            assert!(old.read_object(&a).is_none());
            assert_eq!(Boxed::object(fresh).read_object(&a), Some(&3))
        })
    }
}
