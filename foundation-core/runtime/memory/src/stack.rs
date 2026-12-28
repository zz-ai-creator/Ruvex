use super::Error;
use crate::StdVec;
/// Bounded LIFO of released vectors. Active results remain independently owned.
pub struct BufferStack<T, const N: usize> {
    free: [StdVec<T>; N],
    len: usize,
    words: usize,
    budget: usize,
}
impl<T, const N: usize> BufferStack<T, N> {
    /// Limit spare storage to N buffers and a total capacity of budget
    /// elements. This excludes owned results and the fixed array of headers.
    pub fn new(budget: usize) -> Self {
        Self {
            free: core::array::from_fn(|_| StdVec::new()),
            len: 0,
            words: 0,
            budget,
        }
    }
    pub fn count(&self) -> usize {
        self.len
    }
    #[inline]
    pub fn last_mut(&mut self) -> Option<&mut [T]> {
        self.free
            .get_mut(self.len.checked_sub(1)?)
            .map(StdVec::as_mut_slice)
    }
    /// Release spare allocations without invalidating live results.
    pub fn clear(&mut self) {
        while self.len != 0 {
            drop(self.take());
        }
    }
    /// Current capacity of idle allocations in elements.
    pub fn retained_words(&self) -> usize {
        self.words
    }
    #[inline]
    pub fn put_buffer(&mut self, v: StdVec<T>) {
        if self.len < N && v.capacity() <= self.budget - self.words {
            self.words += v.capacity();
            self.free[self.len] = v;
            self.len += 1;
        }
    }
    /// Move the smallest fitting spare to the top for the next allocation.
    /// A miss leaves the stack unchanged. This optional hint is useful
    /// when different result widths share a tight budget. It scans at most
    /// N buffers, allocates nothing, and does not reserve the selected slot.
    pub fn prefer_capacity(&mut self, words: usize) -> bool {
        if self.len == 0 || words == 0 {
            return false;
        }
        let last = self.len - 1;
        if self.free[last].capacity() == words {
            return true;
        }
        let mut best = None;
        let mut limit = usize::MAX;
        for (i, v) in self.free[..self.len].iter().enumerate().rev() {
            let cap = v.capacity();
            if cap >= words && cap < limit {
                best = Some(i);
                if cap == words {
                    break;
                }
                limit = cap;
            }
        }
        if let Some(index) = best {
            self.free.swap(last, index);
            true
        } else {
            false
        }
    }
    #[inline]
    pub fn take(&mut self) -> StdVec<T> {
        let mut buf = self.take_initialized();
        buf.clear();
        buf
    }
    #[inline]
    // Retain the previous length only for callers that overwrite the entire slice.
    pub fn take_initialized(&mut self) -> StdVec<T> {
        if self.len == 0 {
            return StdVec::new();
        }
        self.len -= 1;
        let buf = core::mem::take(&mut self.free[self.len]);
        self.words -= buf.capacity();
        buf
    }
}

/// Reusable initialized workspace. One local slice, with optional overflow
/// borrowed from a bounded stack. Writers initialize all observable elements.
pub struct Workspace<T, const LOCAL: usize> {
    pub local: [T; LOCAL],
    pub heap: StdVec<T>,
}
impl<T: Default + Copy, const LOCAL: usize> Default for Workspace<T, LOCAL> {
    fn default() -> Self {
        Self {
            local: [T::default(); LOCAL],
            heap: StdVec::new(),
        }
    }
}
impl<T: Default + Copy, const LOCAL: usize> Workspace<T, LOCAL> {
    pub fn recycle<const N: usize>(&mut self, pool: &mut BufferStack<T, N>) {
        if self.heap.capacity() != 0 {
            pool.put_buffer(core::mem::take(&mut self.heap));
        }
    }
    pub fn space<const N: usize>(
        &mut self,
        len: usize,
        pool: &mut BufferStack<T, N>,
    ) -> Result<&mut [T], Error> {
        if len <= LOCAL {
            return Ok(&mut self.local[..len]);
        }
        if self.heap.capacity() == 0 {
            self.heap = pool.take_initialized();
        }
        super::reserve_to(&mut self.heap, len, usize::MAX)?;
        self.heap.resize_reserved(len, T::default());
        Ok(&mut self.heap)
    }
    pub fn words(&self, len: usize) -> &[T] {
        if len <= LOCAL {
            &self.local[..len]
        } else {
            &self.heap[..len]
        }
    }
}
