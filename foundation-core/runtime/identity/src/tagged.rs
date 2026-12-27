//! Opaque words for stores that combine local identities and scalar data.
//! Literal construction cannot create a word in the reference tag range.
use super::{Heap, Local, Table};
use core::{marker::PhantomData, num::NonZeroU64};

#[repr(transparent)]
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Tagged<'d, const FIRST: u64, const HOLE: u64>(NonZeroU64, PhantomData<Local<'d>>);

impl<'d, const FIRST: u64, const HOLE: u64> Tagged<'d, FIRST, HOLE> {
    const fn encode(bits: u64) -> Self {
        Self(
            NonZeroU64::new(bits ^ HOLE).expect("reserved word"),
            PhantomData,
        )
    }
    /// Panics if the literal uses a reserved tag or the niche.
    pub const fn literal(bits: u64) -> Self {
        assert!(bits >> 48 < FIRST);
        Self::encode(bits)
    }
    /// Panics if the reference tag is outside the declared range.
    #[inline]
    pub fn reference(tag: u64, key: Local<'d>) -> Self {
        assert!(tag >= FIRST && tag <= u16::MAX as u64);
        Self::encode(tag << 48 | key.payload())
    }
    #[inline]
    pub fn bits(self) -> u64 {
        self.0.get() ^ HOLE
    }
    #[inline]
    pub fn handle(self) -> Option<Local<'d>> {
        let bits = self.bits();
        if bits >> 48 < FIRST {
            return None;
        }
        Local::recover(bits & ((1 << 48) - 1))
    }
}
impl<'d> Tagged<'d, 0, 0> {
    /// Only tag zero can match an untagged live identity.
    #[inline]
    pub fn lookup<'a, T>(self, heap: &'a Heap<'d, T>) -> Option<&'a T> {
        heap.read_payload(self.bits())
    }
    #[inline]
    pub fn lookup_table<'a, T>(self, table: &'a Table<'d, T>) -> Option<&'a T> {
        table.read_payload(self.bits())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_key_families_preserve_the_complete_local_payload() {
        for owner in [1_u64, 2, 2048, 4095] {
            for generation in [1_u64, 32768, 65535] {
                for position in [0, 1, (1 << 20) - 1] {
                    let bits = owner << 36 | generation << 20 | position;
                    let id = Local::recover(bits).unwrap();
                    for tag in [0, 1, 65535] {
                        let word = Tagged::<0, 0>::reference(tag, id);
                        assert_eq!(word.bits(), bits | tag << 48);
                        assert_eq!(word.handle(), Some(id));
                    }
                    assert!(Tagged::<1, 0>::literal(bits).handle().is_none());
                }
            }
        }
    }
    #[test]
    #[should_panic]
    fn scalar_cannot_forge_a_reference() {
        let _ = Tagged::<1, 0>::literal(1 << 48 | 1 << 36 | 1 << 20);
    }
}
