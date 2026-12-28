//! Bounded typed storage. Hosts choose the lifetime of each pool.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;
use alloc::boxed::Box;

mod capabilities;
mod standard;
pub use capabilities::{
    BulkWrite, Contiguous, Freezable, Growable, Reservable, Reusable, Segmented, Sequence,
    Transferable,
};
pub use standard::{BatchWriter, StdVec, Writable};
mod adaptive;
mod allocation;
mod profile;
pub use profile::{Balanced, Compact, Profile, Throughput};
mod output;
pub use output::{Output, OutputData, Snapshot};
mod pages;
mod scratch;
/// Fixed byte classes with 32-bit elements.
pub mod words32 {
    type Word = u32;
    include!("owned.rs");
}
/// Fixed byte classes with 64-bit elements.
pub mod words64 {
    type Word = u64;
    include!("owned.rs");
}
pub mod compact;
mod stack;
pub use adaptive::AdaptivePool;
pub use allocation::*;
pub use pages::{PagePool, Slot, with_pages};
pub use scratch::Scratch;
pub use stack::{BufferStack, Workspace};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Limit,
    Allocation,
    Invalid,
}

/// Payload and directory bytes owned by a pool, excluding its fixed header.
/// Account for the capacity actually granted before publishing storage.
#[derive(Debug)]
pub struct Budget {
    limit: usize,
    used: usize,
}
impl Budget {
    pub const fn new(limit: usize) -> Self {
        Self { limit, used: 0 }
    }
    pub const fn used(&self) -> usize {
        self.used
    }
    pub const fn remaining(&self) -> usize {
        self.limit - self.used
    }
    fn charge(&mut self, n: usize) -> Result<(), Error> {
        if n > self.remaining() {
            return Err(Error::Limit);
        }
        self.used += n;
        Ok(())
    }
    fn release(&mut self, n: usize) {
        self.used -= n
    }
}

/// Smallest power-of-two class covering a positive number of elements.
pub fn class(len: usize) -> Result<usize, Error> {
    if len == 0 {
        return Err(Error::Invalid);
    }
    len.checked_next_power_of_two().ok_or(Error::Limit)
}

/// Independently owned initialized data with no borrow of a cache.
pub struct Block<T>(Box<[T]>);
impl<T> Block<T> {
    pub fn as_slice(&self) -> &[T] {
        &self.0
    }
    pub fn as_mut_slice(&mut self) -> &mut [T] {
        &mut self.0
    }
    pub fn take(&mut self) -> Self {
        Self(core::mem::take(&mut self.0))
    }
}
impl<T: Copy + Default> Block<T> {
    pub fn try_new(n: usize) -> Result<Self, Error> {
        if size_of::<T>() == 0 {
            return Err(Error::Invalid);
        }
        let mut data = StdVec::new();
        data.try_reserve_exact(n).map_err(|_| Error::Allocation)?;
        data.resize_reserved(n, T::default());
        if data.capacity() != n {
            return Err(Error::Allocation);
        }
        Ok(Self(data.into_boxed_slice()))
    }
}
/// A fixed-width LIFO bin for independent allocations. A failed return
/// releases its allocation. No allocation or resizing occurs on return.
pub struct Bin<T, const WIDTH: usize, const COUNT: usize> {
    idle: [Option<Box<[T; WIDTH]>>; COUNT],
    len: usize,
}
impl<T, const W: usize, const N: usize> Default for Bin<T, W, N> {
    fn default() -> Self {
        Self::new()
    }
}
impl<T, const W: usize, const N: usize> Bin<T, W, N> {
    pub const fn new() -> Self {
        Self {
            idle: [const { None }; N],
            len: 0,
        }
    }
    #[inline]
    pub fn take(&mut self) -> Option<Block<T>> {
        self.len = self.len.checked_sub(1)?;
        Some(Block(self.idle[self.len].take()?))
    }
    #[inline]
    pub fn put(&mut self, b: Block<T>) {
        if self.len < N
            && let Ok(slot) = b.0.try_into()
        {
            self.idle[self.len] = Some(slot);
            self.len += 1;
        }
    }
    pub fn bytes(&self) -> usize {
        self.len * W * size_of::<T>()
    }
}

/// One optional spare per capacity class. The byte limit covers the
/// dynamically allocated directory and the retained capacities.
pub struct Buffers<T> {
    bins: StdVec<Option<StdVec<T>>>,
    occupied: usize,
    budget: Budget,
}
impl<T> Buffers<T> {
    pub const fn new(max_bytes: usize) -> Self {
        Self {
            bins: StdVec::new(),
            occupied: 0,
            budget: Budget::new(max_bytes),
        }
    }
    pub fn retained_bytes(&self) -> usize {
        self.budget.used()
    }
    pub fn clear(&mut self) {
        *self = Self::new(self.budget.limit);
    }
    pub fn take(&mut self, len: usize) -> Result<StdVec<T>, Error> {
        if size_of::<T>() == 0 {
            return Err(Error::Invalid);
        }
        if len == 0 {
            return Ok(StdVec::new());
        }
        let n = class(len)?;
        // A growing builder may have returned a larger class than its hint.
        let available = self.occupied & (usize::MAX << n.ilog2());
        if available != 0 {
            let k = available.trailing_zeros() as usize;
            self.occupied &= !(1usize << k);
            let v = self.bins[k].take().expect("occupied class");
            self.budget.release(v.retained_bytes());
            return Ok(v);
        }
        let mut v = StdVec::new();
        v.try_reserve_exact(n).map_err(|_| Error::Allocation)?;
        if self.bins.is_empty() {
            self.prepare();
        }
        Ok(v)
    }
    #[cold]
    fn prepare(&mut self) {
        let max = self.budget.remaining() / size_of::<T>();
        if max == 0 {
            return;
        }
        let n = max.ilog2() as usize + 1;
        let mut bins = StdVec::new();
        if n * size_of::<Option<StdVec<T>>>() <= self.budget.remaining()
            && bins.try_reserve_exact(n).is_ok()
            && self.budget.charge(bins.retained_bytes()).is_ok()
        {
            bins.resize_with_reserved(n, || None);
            self.bins = bins;
        }
    }
    pub fn recycle(&mut self, mut buffer: StdVec<T>) {
        let n = buffer.capacity();
        if n == 0 || size_of::<T>() == 0 {
            return;
        }
        if let Some(bin @ None) = self.bins.get_mut(n.ilog2() as usize) {
            buffer.clear();
            if self.budget.charge(buffer.retained_bytes()).is_ok() {
                self.occupied |= 1usize << n.ilog2();
                *bin = Some(buffer);
            }
        }
    }
}
