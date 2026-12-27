//! Bounded append and indexed reads. Contiguity is an extra capability.
use super::{Error, PooledVec};
use alloc::vec::Vec;
use ruvex_memory::{grow_to, reserve_to};

pub trait Sequence<T> {
    fn try_push(&mut self, item: T) -> Result<(), Error>;
    fn at(&self, index: usize) -> Option<&T>;
}
impl<T> Sequence<T> for PooledVec<'_, T> {
    fn try_push(&mut self, item: T) -> Result<(), Error> {
        self.push(item)
    }
    fn at(&self, i: usize) -> Option<&T> {
        self.get(i)
    }
}

pub struct FixedVec<T, const N: usize> {
    data: [T; N],
    len: usize,
}
impl<T: Copy + Default, const N: usize> Default for FixedVec<T, N> {
    fn default() -> Self {
        Self {
            data: [T::default(); N],
            len: 0,
        }
    }
}
impl<T, const N: usize> FixedVec<T, N> {
    pub fn as_slice(&self) -> &[T] {
        &self.data[..self.len]
    }
}
impl<T, const N: usize> Sequence<T> for FixedVec<T, N> {
    fn try_push(&mut self, item: T) -> Result<(), Error> {
        *self.data.get_mut(self.len).ok_or(Error::Limit)? = item;
        self.len += 1;
        Ok(())
    }
    fn at(&self, i: usize) -> Option<&T> {
        self.as_slice().get(i)
    }
}
enum Backing<T, const N: usize> {
    Local(FixedVec<T, N>),
    Heap(Vec<T>),
}
pub struct InlineVec<T, const N: usize> {
    storage: Backing<T, N>,
    limit: usize,
}
impl<T: Copy + Default, const N: usize> InlineVec<T, N> {
    pub fn new(limit: usize) -> Self {
        Self {
            storage: Backing::Local(FixedVec::default()),
            limit,
        }
    }
    pub fn as_slice(&self) -> &[T] {
        match &self.storage {
            Backing::Local(v) => v.as_slice(),
            Backing::Heap(v) => v,
        }
    }
    /// Transfer a spill unchanged, copying only the inline case.
    pub fn freeze(self) -> Result<FrozenSlice<T>, Error> {
        Ok(FrozenSlice(match self.storage {
            Backing::Local(v) => {
                let mut out = Vec::new();
                reserve_to(&mut out, v.len, self.limit).map_err(convert)?;
                out.extend_from_slice(v.as_slice());
                out
            }
            Backing::Heap(v) => v,
        }))
    }
}
fn convert(e: ruvex_memory::Error) -> Error {
    match e {
        ruvex_memory::Error::Limit => Error::Limit,
        ruvex_memory::Error::Invalid => Error::Invalid,
        ruvex_memory::Error::Allocation => Error::Allocation,
    }
}
impl<T: Copy + Default, const N: usize> Sequence<T> for InlineVec<T, N> {
    #[inline]
    fn try_push(&mut self, item: T) -> Result<(), Error> {
        let n = self.as_slice().len();
        if n >= self.limit {
            return Err(Error::Limit);
        }
        match &mut self.storage {
            Backing::Local(v) if n < N => return v.try_push(item),
            Backing::Heap(v) if n < v.capacity() => {
                v.push(item);
                return Ok(());
            }
            _ => {}
        }
        let target = grow_to::<T>(n, n + 1, self.limit).map_err(convert)?;
        match &mut self.storage {
            Backing::Local(v) => {
                let mut next = Vec::new();
                reserve_to(&mut next, target, self.limit).map_err(convert)?;
                next.extend_from_slice(v.as_slice());
                next.push(item);
                self.storage = Backing::Heap(next);
            }
            Backing::Heap(v) => {
                reserve_to(v, target, self.limit).map_err(convert)?;
                v.push(item);
            }
        }
        Ok(())
    }
    fn at(&self, i: usize) -> Option<&T> {
        self.as_slice().get(i)
    }
}

/// Read-only without an implicit shrink allocation.
pub struct FrozenSlice<T>(Vec<T>);
impl<T> FrozenSlice<T> {
    pub fn as_slice(&self) -> &[T] {
        &self.0
    }
    pub fn into_vec(self) -> Vec<T> {
        self.0
    }
}
impl<T> From<Vec<T>> for FrozenSlice<T> {
    fn from(v: Vec<T>) -> Self {
        Self(v)
    }
}

/// Fixed power-of-two pages. The directory can grow without copying live items.
pub struct PagedVec<T, const N: usize> {
    pages: Vec<Vec<T>>,
    len: usize,
    limit: usize,
}
impl<T, const N: usize> PagedVec<T, N> {
    pub fn new(limit: usize) -> Self {
        const { assert!(N.is_power_of_two()) }
        Self {
            pages: Vec::new(),
            len: 0,
            limit,
        }
    }
    pub fn chunks(&self) -> impl Iterator<Item = &[T]> {
        self.pages.iter().map(Vec::as_slice)
    }
}
impl<T, const N: usize> Sequence<T> for PagedVec<T, N> {
    fn try_push(&mut self, item: T) -> Result<(), Error> {
        if self.len >= self.limit {
            return Err(Error::Limit);
        }
        if self.len & (N - 1) == 0 {
            let mut page = Vec::new();
            reserve_to(&mut page, N.min(self.limit - self.len), N).map_err(convert)?;
            self.pages.try_reserve(1).map_err(|_| Error::Allocation)?;
            self.pages.push(page);
        }
        self.pages.last_mut().unwrap().push(item);
        self.len += 1;
        Ok(())
    }
    fn at(&self, i: usize) -> Option<&T> {
        self.pages.get(i >> N.trailing_zeros())?.get(i & (N - 1))
    }
}
