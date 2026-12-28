use super::{AdaptivePool, Block, Error};
/// Temporary, initialized slices. Overflow blocks share an idle budget and are reset before use.
pub struct Scratch<T, const N: usize> {
    pool: AdaptivePool<T>,
    max_len: usize,
}
struct Loan<'a, T> {
    block: Block<T>,
    pool: &'a mut AdaptivePool<T>,
}
impl<T> Drop for Loan<'_, T> {
    fn drop(&mut self) {
        self.pool.recycle(self.block.take())
    }
}
impl<T: Copy + Default, const N: usize> Scratch<T, N> {
    /// No idle retention. Overflow is allocated at the exact requested size.
    #[inline]
    pub fn exact<R, E: From<Error>>(
        len: usize,
        run: impl FnOnce(&mut [T]) -> Result<R, E>,
    ) -> Result<R, E> {
        if len <= N {
            run(&mut [T::default(); N][..len])
        } else {
            let mut v = crate::StdVec::new();
            super::Reserve::reserve_additional(&mut v, len)?;
            v.resize_reserved(len, T::default());
            run(&mut v)
        }
    }
    pub const fn new(max_len: usize, idle_bytes: usize) -> Self {
        Self {
            pool: AdaptivePool::new(idle_bytes),
            max_len,
        }
    }
    pub fn retained_bytes(&self) -> usize {
        self.pool.retained_bytes()
    }
    pub fn trim(&mut self) {
        self.pool.clear()
    }
    pub fn with<R>(&mut self, len: usize, run: impl FnOnce(&mut [T]) -> R) -> Result<R, Error> {
        if len > self.max_len {
            return Err(Error::Limit);
        }
        if len <= N {
            return Ok(run(&mut [T::default(); N][..len]));
        }
        Self::overflow(&mut self.pool, len, run)
    }
    fn overflow<R>(
        pool: &mut AdaptivePool<T>,
        len: usize,
        run: impl FnOnce(&mut [T]) -> R,
    ) -> Result<R, Error> {
        let block = if let Some(mut b) = pool.take(len) {
            let init = T::default();
            b.as_mut_slice()[..len].fill(init);
            b
        } else {
            Block::try_new(super::class(len)?)?
        };
        let mut loan = Loan { block, pool };
        Ok(run(&mut loan.block.as_mut_slice()[..len]))
    }
    /// One allocation for two non-overlapping work slices.
    pub fn with_pair<R>(
        &mut self,
        a: usize,
        b: usize,
        run: impl FnOnce(&mut [T], &mut [T]) -> R,
    ) -> Result<R, Error> {
        self.with(a.checked_add(b).ok_or(Error::Limit)?, |s| {
            let (x, y) = s.split_at_mut(a);
            run(x, y)
        })
    }
}
