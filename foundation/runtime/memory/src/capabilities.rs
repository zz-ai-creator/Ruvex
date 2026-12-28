//! Minimal capability bounds for reusable storage algorithms.
use crate::{Error, StdVec};

/// Capacity is the live length reachable without allocation, capped by limit.
pub trait Sequence<T> {
    fn len(&self) -> usize;
    fn capacity(&self) -> usize;
    fn limit(&self) -> usize;
    fn get(&self, index: usize) -> Option<&T>;
    fn get_mut(&mut self, index: usize) -> Option<&mut T>;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn at(&self, index: usize) -> Option<&T> {
        self.get(index)
    }
}

/// A failed push preserves the live prefix.
pub trait Growable<T>: Sequence<T> {
    fn try_push(&mut self, item: T) -> Result<(), Error>;
    fn pop(&mut self) -> Option<T>;
    fn truncate(&mut self, len: usize);
    fn clear(&mut self) {
        self.truncate(0)
    }
}
pub trait Contiguous<T>: Sequence<T> + AsRef<[T]> + AsMut<[T]> {
    fn as_slice(&self) -> &[T] {
        self.as_ref()
    }
    fn as_mut_slice(&mut self) -> &mut [T] {
        self.as_mut()
    }
}
impl<T, S: Sequence<T> + AsRef<[T]> + AsMut<[T]>> Contiguous<T> for S {}

/// Reservation counts additional elements, not total capacity.
pub trait Reservable<T>: Growable<T> {
    fn try_reserve(&mut self, additional: usize) -> Result<(), Error>;
}
/// Commit the entire batch or leave the live prefix unchanged.
pub trait BulkWrite<T>: Growable<T> {
    fn try_extend_from_slice(&mut self, src: &[T]) -> Result<(), Error>
    where
        T: Copy;
}
/// Move a heap allocation or copy a local prefix into an independent owner.
pub trait Transferable<T>: Sequence<T> + Sized {
    fn try_into_vec(self) -> Result<StdVec<T>, Error>;
}
pub trait Reusable<T>: Growable<T> {
    fn retained_bytes(&self) -> usize;
    fn trim(&mut self);
}
pub trait Segmented<T>: Sequence<T> {
    fn chunks<'a>(&'a self) -> impl Iterator<Item = &'a [T]>
    where
        T: 'a;
    fn chunks_mut<'a>(&'a mut self) -> impl Iterator<Item = &'a mut [T]>
    where
        T: 'a;
}
pub trait Freezable<T>: Sequence<T> + Sized {
    type Frozen: AsRef<[T]>;
    fn freeze(self) -> Result<Self::Frozen, Error>;
}
