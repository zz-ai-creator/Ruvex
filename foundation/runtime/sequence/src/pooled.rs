//! Temporary growable storage. The result may be transferred out of the pool.
use super::{
    Buffers, BulkWrite, Error, Growable, Reservable, Sequence, Transferable,
    api::{required, reserve_end, slice_traits},
};
use core::ops::{Deref, DerefMut};
use ruvex_memory::StdVec;

pub struct PooledVec<'p, T> {
    pool: &'p mut Buffers<T>,
    data: StdVec<T>,
    limit: usize,
}
impl<'p, T> PooledVec<'p, T> {
    pub fn new(pool: &'p mut Buffers<T>, hint: usize, limit: usize) -> Result<Self, Error> {
        if hint > limit {
            return Err(Error::Limit);
        }
        let data = pool.take(hint)?;
        Ok(Self { pool, data, limit })
    }
    /// Rent once with the final length as a hint. A normal drop returns
    /// the buffer. Use into_vec to transfer it without recycling.
    pub fn copy_in(pool: &'p mut Buffers<T>, src: &[T], limit: usize) -> Result<Self, Error>
    where
        T: Copy,
    {
        let mut v = Self::new(pool, src.len(), limit)?;
        v.data.copy_reserved(src);
        Ok(v)
    }
    pub fn push(&mut self, item: T) -> Result<(), Error> {
        if self.data.len() == self.capacity() {
            self.try_reserve(1)?;
        }
        self.data.push_reserved(item);
        Ok(())
    }
    /// Transfer the allocation unchanged. The caller now owns the capacity.
    pub fn into_vec(mut self) -> StdVec<T> {
        core::mem::take(&mut self.data)
    }
}
impl<T> Deref for PooledVec<'_, T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        &self.data
    }
}
impl<T> DerefMut for PooledVec<'_, T> {
    fn deref_mut(&mut self) -> &mut [T] {
        &mut self.data
    }
}
impl<T> Drop for PooledVec<'_, T> {
    fn drop(&mut self) {
        self.pool.recycle(core::mem::take(&mut self.data))
    }
}

impl<T: Copy + Default> PooledVec<'_, T> {
    /// Finish in a branded sequence. Short values stay inline. A larger
    /// allocation moves without copying when the destination can charge its
    /// full capacity. Otherwise only the written prefix is copied.
    pub fn finish<'id, const N: usize, B: super::Storage<T>>(
        self,
        pool: &mut super::Pool<'id, T, B>,
    ) -> Result<super::Inline<'id, T, N, B>, Error> {
        let n = self.len();
        let available = pool.limits.payload_bytes - pool.live;
        if n <= N
            || self.data.capacity() > pool.limits.max_len
            || self.data.capacity() > available / size_of::<T>()
        {
            return super::Inline::join(&self, &[], pool);
        }
        if pool.active == pool.limits.live_spills {
            return Err(Error::Limit);
        }
        pool.clear_abandoned();
        pool.unstage();
        let shell = pool.descriptors.pop();
        let buf = pool.adopt(self.into_vec(), available, 0, shell)?;
        Ok(super::Inline(
            super::Repr::Spill {
                used: n as u32,
                buf,
            },
            core::marker::PhantomData,
        ))
    }
}

slice_traits!(['p,T] PooledVec<'p,T>);
impl<T> Sequence<T> for PooledVec<'_, T> {
    fn len(&self) -> usize {
        self.data.len()
    }
    fn limit(&self) -> usize {
        self.limit
    }
    fn capacity(&self) -> usize {
        self.data.capacity().min(self.limit)
    }
    fn get(&self, i: usize) -> Option<&T> {
        self.data.get(i)
    }
    fn get_mut(&mut self, i: usize) -> Option<&mut T> {
        self.data.get_mut(i)
    }
}
impl<T> Growable<T> for PooledVec<'_, T> {
    fn try_push(&mut self, item: T) -> Result<(), Error> {
        self.push(item)
    }
    fn pop(&mut self) -> Option<T> {
        self.data.pop()
    }
    fn truncate(&mut self, n: usize) {
        self.data.truncate(n)
    }
}
impl<T> Reservable<T> for PooledVec<'_, T> {
    fn try_reserve(&mut self, extra: usize) -> Result<(), Error> {
        let need = required(self.data.len(), extra, self.limit)?;
        if need > 0 && self.data.capacity() == 0 {
            self.data = self.pool.take(need.max(self.limit.min(4)))?;
            return Ok(());
        }
        reserve_end(&mut self.data, need, self.limit)
    }
}
impl<T> BulkWrite<T> for PooledVec<'_, T> {
    fn try_extend_from_slice(&mut self, src: &[T]) -> Result<(), Error>
    where
        T: Copy,
    {
        self.try_reserve(src.len())?;
        self.data.copy_reserved(src);
        Ok(())
    }
}
impl<T> Transferable<T> for PooledVec<'_, T> {
    fn try_into_vec(self) -> Result<StdVec<T>, Error> {
        Ok(self.into_vec())
    }
}

impl<T> super::Writable<T> for PooledVec<'_, T> {
    fn try_writer(&mut self, additional: usize) -> Result<super::BatchWriter<'_, T>, Error> {
        self.try_reserve(additional)?;
        super::BatchWriter::reserved(&mut self.data, additional)
    }
}
