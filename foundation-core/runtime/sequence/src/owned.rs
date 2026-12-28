//! A standard StdVec with checked growth and optional bounded retention.
use super::{
    BulkWrite, Error, Growable, Reservable, Sequence, Transferable,
    api::{required, slice_traits},
};
use core::ops::{Deref, DerefMut};
use ruvex_memory::StdVec;

/// Length-bounded owner. Clearing keeps capacity.
pub type BoundedVec<T> = Vector<T, Keep>;
/// Single-owner scratch. Clearing discards capacity over the idle byte cap.
pub type ReusableVec<T> = Vector<T, IdleBytes>;

pub struct Keep;
pub struct IdleBytes(usize);
pub struct Vector<T, P> {
    data: StdVec<T>,
    limit: usize,
    policy: P,
}

impl<T> BoundedVec<T> {
    pub const fn new(limit: usize) -> Self {
        Self {
            data: StdVec::new(),
            limit,
            policy: Keep,
        }
    }
    /// Reject an oversized length without consuming the caller's allocation.
    pub fn from_standard(data: StdVec<T>, limit: usize) -> Result<Self, StdVec<T>> {
        if data.len() > limit {
            return Err(data);
        }
        Ok(Self {
            data,
            limit,
            policy: Keep,
        })
    }
}

impl<T> ReusableVec<T> {
    pub const fn new(limit: usize, idle_bytes: usize) -> Self {
        Self {
            data: StdVec::new(),
            limit,
            policy: IdleBytes(idle_bytes),
        }
    }
}

trait Retention {
    fn keep(&self, bytes: usize) -> bool;
}
impl Retention for Keep {
    fn keep(&self, _: usize) -> bool {
        true
    }
}
impl Retention for IdleBytes {
    fn keep(&self, bytes: usize) -> bool {
        bytes <= self.0
    }
}

impl<T, P> Vector<T, P> {
    pub fn retained_bytes(&self) -> usize {
        self.data.capacity() * size_of::<T>()
    }
    pub fn into_vec(self) -> StdVec<T> {
        self.data
    }
    /// Transfer the live allocation, leaving the original owner empty.
    pub fn take(&mut self) -> StdVec<T> {
        core::mem::take(&mut self.data)
    }
    /// Release spare capacity when empty, without a shrink allocation.
    pub fn trim(&mut self) {
        if self.data.is_empty() {
            self.data = StdVec::new();
        }
    }
}
impl<T, P> Deref for Vector<T, P> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        &self.data
    }
}
impl<T, P> DerefMut for Vector<T, P> {
    fn deref_mut(&mut self) -> &mut [T] {
        &mut self.data
    }
}
slice_traits!([T,P] Vector<T,P>);

impl<T, P: Retention> Sequence<T> for Vector<T, P> {
    fn len(&self) -> usize {
        self.data.len()
    }
    fn capacity(&self) -> usize {
        self.data.capacity().min(self.limit)
    }
    fn limit(&self) -> usize {
        self.limit
    }
    fn get(&self, i: usize) -> Option<&T> {
        self.data.get(i)
    }
    fn get_mut(&mut self, i: usize) -> Option<&mut T> {
        self.data.get_mut(i)
    }
}
impl<T, P: Retention> Growable<T> for Vector<T, P> {
    #[inline]
    fn try_push(&mut self, item: T) -> Result<(), Error> {
        if self.data.len() == self.limit {
            return Err(Error::Limit);
        }
        self.data.try_push(item)
    }
    fn pop(&mut self) -> Option<T> {
        self.data.pop()
    }
    fn truncate(&mut self, n: usize) {
        self.data.truncate(n);
    }
    fn clear(&mut self) {
        if self.policy.keep(self.retained_bytes()) {
            self.data.clear();
        } else {
            self.data = StdVec::new();
        }
    }
}
impl<T, P: Retention> Reservable<T> for Vector<T, P> {
    fn try_reserve(&mut self, n: usize) -> Result<(), Error> {
        required(self.data.len(), n, self.limit)?;
        self.data.try_reserve(n)
    }
}
impl<T, P: Retention> BulkWrite<T> for Vector<T, P> {
    fn try_extend_from_slice(&mut self, src: &[T]) -> Result<(), Error>
    where
        T: Copy,
    {
        self.try_reserve(src.len())?;
        self.data.copy_reserved(src);
        Ok(())
    }
}
impl<T, P: Retention> Transferable<T> for Vector<T, P> {
    fn try_into_vec(self) -> Result<StdVec<T>, Error> {
        Ok(self.data)
    }
}

impl<T> ReusableVec<T> {
    /// Replace a complete batch without discarding an active allocation.
    /// Check and reserve before dropping any live item.
    pub fn try_refill(&mut self, source: &[T]) -> Result<(), Error>
    where
        T: Copy,
    {
        if source.len() > self.limit {
            return Err(Error::Limit);
        }
        if source.len() > self.data.capacity() {
            self.data.try_reserve(source.len() - self.data.len())?;
        }
        self.data.clear();
        self.data.copy_reserved(source);
        Ok(())
    }
    /// Lend an empty buffer and enforce the idle budget on return,
    /// including early errors and unwinding.
    #[inline]
    pub fn with_scratch<R>(&mut self, run: impl FnOnce(&mut Self) -> R) -> R {
        struct Reset<'a, T>(&'a mut ReusableVec<T>);
        impl<T> Drop for Reset<'_, T> {
            fn drop(&mut self) {
                self.0.clear();
            }
        }
        self.clear();
        let guard = Reset(self);
        run(guard.0)
    }
}

impl<T> super::Reusable<T> for ReusableVec<T> {
    fn retained_bytes(&self) -> usize {
        self.retained_bytes()
    }
    fn trim(&mut self) {
        self.trim()
    }
}
