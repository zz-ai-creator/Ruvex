//! Temporary growable storage. The result may be transferred out of the pool.
use super::{Buffers, Error};
use alloc::vec::Vec;
use core::ops::{Deref, DerefMut};

pub struct PooledVec<'p, T> {
    pool: &'p mut Buffers<T>,
    data: Vec<T>,
    limit: usize,
}
impl<'p, T> PooledVec<'p, T> {
    pub fn new(pool: &'p mut Buffers<T>, hint: usize, limit: usize) -> Result<Self, Error> {
        if hint > limit {
            return Err(Error::Limit);
        }
        let data = pool.take(hint).map_err(|e| match e {
            ruvex_memory::Error::Invalid => Error::Invalid,
            ruvex_memory::Error::Allocation => Error::Allocation,
            ruvex_memory::Error::Limit => Error::Limit,
        })?;
        Ok(Self { pool, data, limit })
    }
    pub fn push(&mut self, item: T) -> Result<(), Error> {
        if self.data.len() == self.limit {
            return Err(Error::Limit);
        }
        if self.data.capacity() == 0 {
            self.data = self
                .pool
                .take(self.limit.min(4))
                .map_err(|_| Error::Allocation)?;
        }
        if self.data.len() == self.data.capacity() {
            let add = self.data.len().min(self.limit - self.data.len());
            self.data
                .try_reserve_exact(add)
                .map_err(|_| Error::Allocation)?;
        }
        self.data.push(item);
        Ok(())
    }
    /// Transfer the allocation unchanged. The caller now owns the capacity.
    pub fn into_vec(mut self) -> Vec<T> {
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
