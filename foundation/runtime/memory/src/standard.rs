//! Standard allocation backend. Raw vectors cross only this ownership boundary.
use crate::{BulkWrite, Error, Growable, Reservable, Sequence, Transferable};
use alloc::vec::Vec;
use core::ops::{Deref, DerefMut, RangeBounds};

/// No budget or policy word. Where the caller owns a resource budget, reserve
/// under that budget before publishing. For general growth use try_push.
/// Mutation through a borrow exposes only the initialized slice.
#[repr(transparent)]
#[derive(Debug, PartialEq, Eq)]
pub struct StdVec<T>(Vec<T>);

impl<T> Default for StdVec<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> StdVec<T> {
    pub const fn new() -> Self {
        Self(Vec::new())
    }
    pub fn from_vec(data: Vec<T>) -> Self {
        Self(data)
    }
    pub fn into_vec(self) -> Vec<T> {
        self.0
    }
    pub fn take(&mut self) -> Self {
        core::mem::take(self)
    }
    pub fn retained_bytes(&self) -> usize {
        self.capacity() * size_of::<T>()
    }
    #[inline]
    pub fn capacity(&self) -> usize {
        self.0.capacity()
    }
    pub fn as_slice(&self) -> &[T] {
        &self.0
    }
    pub fn as_mut_slice(&mut self) -> &mut [T] {
        &mut self.0
    }
    #[inline]
    pub fn try_reserve_exact(&mut self, n: usize) -> Result<(), Error> {
        self.len().checked_add(n).ok_or(Error::Limit)?;
        self.0.try_reserve_exact(n).map_err(|_| Error::Allocation)
    }
    #[inline]
    pub fn try_reserve(&mut self, n: usize) -> Result<(), Error> {
        self.len().checked_add(n).ok_or(Error::Limit)?;
        self.0.try_reserve(n).map_err(|_| Error::Allocation)
    }
    #[inline]
    pub fn try_push(&mut self, item: T) -> Result<(), Error> {
        if self.0.len() == self.0.capacity() {
            self.try_reserve(1)?;
        }
        self.0.push(item);
        Ok(())
    }
    /// Publish into previously reserved space. Never grow implicitly.
    #[inline]
    pub fn push_reserved(&mut self, item: T) {
        assert!(self.0.len() < self.0.capacity());
        self.0.push(item);
    }
    pub fn insert_reserved(&mut self, i: usize, item: T) {
        assert!(self.0.len() < self.0.capacity());
        self.0.insert(i, item);
    }
    pub fn resize_reserved(&mut self, len: usize, item: T)
    where
        T: Clone,
    {
        assert!(len <= self.capacity());
        self.0.resize(len, item)
    }
    pub fn resize_with_reserved(&mut self, len: usize, f: impl FnMut() -> T) {
        assert!(len <= self.capacity());
        self.0.resize_with(len, f)
    }
    #[inline]
    pub fn copy_reserved(&mut self, src: &[T])
    where
        T: Copy,
    {
        assert!(src.len() <= self.capacity() - self.len());
        self.0.extend_from_slice(src)
    }
    pub fn extend_reserved(&mut self, src: impl IntoIterator<Item = T>) {
        for item in src {
            self.push_reserved(item);
        }
    }
    pub fn append_reserved(&mut self, other: &mut Self) {
        assert!(other.len() <= self.capacity() - self.len());
        self.0.append(&mut other.0)
    }
    pub fn pop(&mut self) -> Option<T> {
        self.0.pop()
    }
    pub fn remove(&mut self, i: usize) -> T {
        self.0.remove(i)
    }
    pub fn swap_remove(&mut self, i: usize) -> T {
        self.0.swap_remove(i)
    }
    pub fn clear(&mut self) {
        self.0.clear()
    }
    pub fn truncate(&mut self, n: usize) {
        self.0.truncate(n)
    }
    pub fn retain(&mut self, f: impl FnMut(&T) -> bool) {
        self.0.retain(f)
    }
    pub fn drain(&mut self, range: impl RangeBounds<usize>) -> alloc::vec::Drain<'_, T> {
        self.0.drain(range)
    }
    /// Seal a fully initialized allocation without a shrink allocation.
    /// Panics if a nonzero-sized buffer still has spare capacity.
    pub fn into_boxed_slice(self) -> alloc::boxed::Box<[T]> {
        assert!(size_of::<T>() == 0 || self.len() == self.capacity());
        self.0.into_boxed_slice()
    }
}
impl<T> Deref for StdVec<T> {
    type Target = [T];
    #[inline]
    fn deref(&self) -> &[T] {
        self.as_slice()
    }
}
impl<T> DerefMut for StdVec<T> {
    #[inline]
    fn deref_mut(&mut self) -> &mut [T] {
        self.as_mut_slice()
    }
}
impl<T> AsRef<[T]> for StdVec<T> {
    fn as_ref(&self) -> &[T] {
        self
    }
}
impl<T> AsMut<[T]> for StdVec<T> {
    fn as_mut(&mut self) -> &mut [T] {
        self
    }
}
impl<T> IntoIterator for StdVec<T> {
    type Item = T;
    type IntoIter = alloc::vec::IntoIter<T>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}
impl<'a, T> IntoIterator for &'a StdVec<T> {
    type Item = &'a T;
    type IntoIter = core::slice::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
impl<'a, T> IntoIterator for &'a mut StdVec<T> {
    type Item = &'a mut T;
    type IntoIter = core::slice::IterMut<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}
impl<T> Sequence<T> for StdVec<T> {
    fn len(&self) -> usize {
        self.0.len()
    }
    fn limit(&self) -> usize {
        usize::MAX
    }
    fn capacity(&self) -> usize {
        self.capacity()
    }
    fn get(&self, i: usize) -> Option<&T> {
        self.0.get(i)
    }
    fn get_mut(&mut self, i: usize) -> Option<&mut T> {
        self.0.get_mut(i)
    }
}
impl<T> Growable<T> for StdVec<T> {
    #[inline]
    fn try_push(&mut self, x: T) -> Result<(), Error> {
        self.try_push(x)
    }
    fn pop(&mut self) -> Option<T> {
        self.pop()
    }
    fn truncate(&mut self, n: usize) {
        self.truncate(n)
    }
}
impl<T> Reservable<T> for StdVec<T> {
    fn try_reserve(&mut self, n: usize) -> Result<(), Error> {
        self.try_reserve(n)
    }
}
impl<T> BulkWrite<T> for StdVec<T> {
    fn try_extend_from_slice(&mut self, src: &[T]) -> Result<(), Error>
    where
        T: Copy,
    {
        self.try_reserve(src.len())?;
        self.copy_reserved(src);
        Ok(())
    }
}
impl<T> Transferable<T> for StdVec<T> {
    fn try_into_vec(self) -> Result<Self, Error> {
        Ok(self)
    }
}

pub trait Writable<T>: Reservable<T> {
    /// Reserve space for at most `additional` items. Failure publishes nothing.
    fn try_writer(&mut self, additional: usize) -> Result<BatchWriter<'_, T>, Error>;
}

enum Storage<'a, T> {
    Heap(&'a mut StdVec<T>),
    Local(&'a mut [T], &'a mut usize),
}

/// A non-growing append window. A short write needs no explicit commit.
/// If a generator panics, only successfully initialized items are visible.
pub struct BatchWriter<'a, T> {
    storage: Storage<'a, T>,
    end: usize,
}

impl<'a, T> BatchWriter<'a, T> {
    /// Borrow space already reserved by the owner's growth policy.
    /// Never grow implicitly or expose spare capacity beyond the quota.
    #[inline]
    pub fn reserved(data: &'a mut StdVec<T>, additional: usize) -> Result<Self, Error> {
        if additional > data.capacity() - data.len() {
            return Err(Error::Limit);
        }
        let end = data.len() + additional;
        Ok(Self {
            storage: Storage::Heap(data),
            end,
        })
    }
    /// Open an initialized local array with an independently tracked live length.
    pub fn local(data: &'a mut [T], len: &'a mut usize, additional: usize) -> Result<Self, Error>
    where
        T: Copy,
    {
        let end = len
            .checked_add(additional)
            .filter(|&n| n <= data.len())
            .ok_or(Error::Limit)?;
        Ok(Self {
            storage: Storage::Local(data, len),
            end,
        })
    }
    pub fn remaining(&self) -> usize {
        self.end
            - match &self.storage {
                Storage::Heap(v) => v.len(),
                Storage::Local(_, len) => **len,
            }
    }
    #[inline]
    pub fn try_push(&mut self, item: T) -> Result<(), Error> {
        if self.remaining() == 0 {
            return Err(Error::Limit);
        }
        match &mut self.storage {
            Storage::Heap(v) => v.0.push(item),
            Storage::Local(data, len) => {
                data[**len] = item;
                **len += 1;
            }
        }
        Ok(())
    }
    /// Generate the remaining items with one storage decision per batch.
    #[inline]
    pub fn fill_with(self, mut next: impl FnMut() -> T) {
        match self.storage {
            Storage::Heap(v) => v.0.resize_with(self.end, next),
            Storage::Local(data, len) => {
                let start = *len;
                for (i, slot) in data[start..self.end].iter_mut().enumerate() {
                    *slot = next();
                    *len = start + i + 1;
                }
            }
        }
    }
}

impl<T> Writable<T> for StdVec<T> {
    #[inline]
    fn try_writer(&mut self, additional: usize) -> Result<BatchWriter<'_, T>, Error> {
        self.try_reserve(additional)?;
        BatchWriter::reserved(self, additional)
    }
}
