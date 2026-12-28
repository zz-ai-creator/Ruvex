//! Private storage for value sequences with one checked heap owner.
use crate::{Handle, PropertyValue as Slot, StorageError};
use alloc::vec::Vec;
use ruvex_value::Value;

#[derive(Default, Debug)]
pub struct SavedSlots {
    pub(crate) owner: u32,
    cells: Vec<Slot>,
}
impl SavedSlots {
    pub fn len(&self) -> usize {
        self.cells.len()
    }
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }
    pub fn capacity_bytes(&self) -> usize {
        self.cells.capacity() * size_of::<Slot>()
    }
    pub fn truncate(&mut self, n: usize) {
        self.cells.truncate(n);
        if n == 0 {
            self.owner = 0;
        }
    }
    pub fn get(&self, i: usize) -> Option<Slot> {
        self.cells.get(i).copied()
    }
    pub fn roots(&self) -> impl Iterator<Item = Handle> + '_ {
        self.cells
            .iter()
            .filter_map(|v| crate::environment::root(Some(*v)))
    }
    pub(crate) fn edge(&self, i: usize) -> Option<Option<Handle>> {
        Some(crate::environment::root(Some(*self.cells.get(i)?)))
    }
    pub fn reserve(&mut self, n: usize) -> Result<(), StorageError> {
        self.cells.try_reserve(n)?;
        Ok(())
    }
    pub fn check(&self, values: &[Slot]) -> Result<(), StorageError> {
        let mut owner = self.owner;
        for &v in values {
            if matches!(
                crate::payloads(v),
                Value::String(crate::PayloadKind::Small(_))
                    | Value::BigInt {
                        words: crate::PayloadKind::Unit(..) | crate::PayloadKind::Small([0, 0]),
                        ..
                    }
                    | Value::Symbol(crate::Symbol([_, _, 0]))
            ) {
                return Err(StorageError::Kind);
            }
            if let Some(h) = crate::environment::root(Some(v)) {
                if h.owner == 0 || (owner != 0 && owner != h.owner) {
                    return Err(StorageError::InvalidHandle);
                }
                owner = h.owner;
            }
        }
        Ok(())
    }
    pub fn append(&mut self, values: &[Slot]) -> Result<(), StorageError> {
        self.check(values)?;
        if self.cells.capacity() - self.len() < values.len() {
            return Err(StorageError::Limit);
        }
        self.extend_checked(values);
        Ok(())
    }
    pub(crate) fn extend_checked(&mut self, values: &[Slot]) {
        if self.owner == 0
            && let Some(h) = values
                .iter()
                .find_map(|&v| crate::environment::root(Some(v)))
        {
            self.owner = h.owner;
        }
        self.cells.extend_from_slice(values);
    }
    pub(crate) fn capture(values: &[Slot]) -> Result<Self, StorageError> {
        let mut slots = Self::default();
        slots.cells.try_reserve_exact(values.len())?;
        slots.append(values)?;
        Ok(slots)
    }
    pub fn copy_to(&self, dst: &mut [Slot]) {
        dst.copy_from_slice(&self.cells);
    }
}
#[cfg(test)]
impl<const N: usize> PartialEq<&[Slot; N]> for &SavedSlots {
    fn eq(&self, other: &&[Slot; N]) -> bool {
        self.len() == N
            && other
                .iter()
                .enumerate()
                .all(|(i, v)| self.get(i) == Some(*v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PayloadKey as Key;
    use Value::*;
    #[test]
    fn payload_domains_are_disjoint() {
        use crate::PayloadKind;
        assert_eq!(size_of::<Key>(), 12);
        assert_eq!(size_of::<Slot>(), 16);
        for u in [0, 1, 0xd800, 0xdc00, u16::MAX] {
            assert_eq!(Key::Unit(u).kind(), PayloadKind::Unit(u));
            assert_eq!(Key::Literal(u).kind(), PayloadKind::Literal(u));
            assert_ne!(Key::Unit(u), Key::Literal(u));
            assert_eq!(Key::Unit(u).dynamic(), None);
            assert_eq!(Key::Literal(u).small(), None);
        }
        let raw = Key::Small([u32::MAX; 2]);
        assert_eq!(raw.small(), Some(&[u32::MAX; 2]));
        assert!(raw.dynamic().is_none());
        let malformed = Key::Dynamic(Handle::from(crate::Symbol([0, 1, 2])));
        assert!(malformed.small().is_none());
        let heap = crate::Heap::new(1024);
        assert!(heap.validate_member(String(malformed)).is_err());
        assert_eq!(Key::Empty.kind(), PayloadKind::Empty);
    }
    #[test]
    fn exact_roundtrip_and_edges() {
        let h = Handle {
            owner: 3,
            index: u32::MAX,
            generation: core::num::NonZeroU32::MAX,
        };
        let values = [
            Undefined,
            Null,
            Boolean(true),
            Number(-0.),
            Object(h),
            Symbol(crate::Symbol([3, u32::MAX, u32::MAX])),
            String(Key::Empty),
            String(Key::Literal(u16::MAX)),
            String(Key::Dynamic(h)),
            String(Key::Unit(u16::MAX)),
            BigInt {
                negative: false,
                words: Key::Empty,
            },
            BigInt {
                negative: true,
                words: Key::Literal(42),
            },
            BigInt {
                negative: true,
                words: Key::Small([0, u32::MAX]),
            },
            BigInt {
                negative: true,
                words: Key::Dynamic(h),
            },
        ];
        let mut s = SavedSlots::capture(&values).unwrap();
        let mut out = [Undefined; 14];
        s.copy_to(&mut out);
        assert_eq!(out, values);
        assert!(matches!(out[3],Number(x) if x.is_sign_negative()));
        assert!(s.roots().eq([h; 4]));
        s.reserve(2).unwrap();
        assert!(s.append(&[Null, Object(Handle { owner: 2, ..h })]).is_err());
        assert!(s.append(&[String(Key::Small([0; 2]))]).is_err());
        assert!(
            s.append(&[BigInt {
                negative: true,
                words: Key::Unit(0)
            }])
            .is_err()
        );
        assert!(s.append(&[Symbol(crate::Symbol([3, 0, 0]))]).is_err());
        assert_eq!(s.len(), 14);
        s.truncate(0);
        assert_eq!(s.roots().count(), 0);
        let bits = 0xfff8000000000055;
        s.append(&[Number(f64::from_bits(bits))]).unwrap();
        assert!(matches!(s.get(0),Some(Number(x)) if x.to_bits()==bits));
    }
}
