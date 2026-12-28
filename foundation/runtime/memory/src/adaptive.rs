//! Demand-driven, typed size classes sharing one idle byte limit.
use super::{Block, Error, Footprint, class};
use crate::StdVec;

pub struct AdaptivePool<T> {
    bins: StdVec<StdVec<Block<T>>>,
    bytes: Footprint,
    limit: usize,
}

impl<T> AdaptivePool<T> {
    pub const fn new(idle_bytes: usize) -> Self {
        Self {
            bins: StdVec::new(),
            bytes: Footprint {
                payload: 0,
                metadata: 0,
            },
            limit: idle_bytes,
        }
    }
    pub fn footprint(&self) -> Footprint {
        self.bytes
    }
    pub fn retained_bytes(&self) -> usize {
        self.bytes.bytes()
    }
    pub fn clear(&mut self) {
        *self = Self::new(self.limit);
    }

    /// Only exact classes are returned. A recycled block may contain stale data.
    #[inline]
    pub fn take(&mut self, minimum: usize) -> Option<Block<T>> {
        let k = class(minimum).ok()?.ilog2() as usize;
        let b = self.bins.get_mut(k)?.pop()?;
        self.bytes.payload -= size_of_val(b.as_slice());
        Some(b)
    }

    /// Reuse without allocating on a warm return. A failed cache insertion
    /// releases the block. Live blocks do not borrow this pool.
    #[inline]
    pub fn recycle(&mut self, block: Block<T>) {
        let n = block.as_slice().len();
        let bytes = size_of_val(block.as_slice());
        if !n.is_power_of_two() || bytes > self.limit {
            return;
        }
        let k = n.ilog2() as usize;
        if let Some(bin) = self.bins.get_mut(k)
            && bin.len() < bin.capacity()
            && bytes <= self.limit - self.bytes.bytes()
        {
            bin.push_reserved(block);
            self.bytes.payload += bytes;
            return;
        }
        self.admit(k, bytes, block)
    }

    // Grow metadata lazily. Release whole cold classes under pressure,
    // starting with the largest. Never churn the incoming class to make space.
    #[inline(never)]
    fn admit(&mut self, k: usize, bytes: usize, block: Block<T>) {
        let header = size_of::<StdVec<Block<T>>>();
        let slot = size_of::<Block<T>>();
        let dir = (k + 1).saturating_sub(self.bins.capacity()) * header;
        let grow = self.bins.get(k).map_or(1, |v| {
            if v.len() == v.capacity() {
                v.len().max(1)
            } else {
                0
            }
        });
        let Some(cost) = bytes
            .checked_add(dir)
            .and_then(|n| n.checked_add(grow.saturating_mul(slot)))
        else {
            return;
        };
        if cost > self.limit {
            return;
        }
        if self.bytes.bytes() > self.limit - cost {
            for (i, v) in self.bins.iter_mut().enumerate().rev() {
                if i == k || v.capacity() == 0 {
                    continue;
                }
                self.bytes.payload -= v.len() * (1usize << i) * size_of::<T>();
                self.bytes.metadata -= v.capacity() * slot;
                *v = StdVec::new();
                if self.bytes.bytes() <= self.limit - cost {
                    break;
                }
            }
        }
        if self.bytes.bytes() > self.limit - cost {
            return;
        }
        if self.bins.len() <= k {
            let old = self.bins.capacity();
            if self
                .bins
                .try_reserve_exact(k + 1 - self.bins.len())
                .is_err()
            {
                return;
            }
            self.bins.resize_with_reserved(k + 1, StdVec::new);
            self.bytes.metadata += (self.bins.capacity() - old) * header;
            if self.bytes.bytes() > self.limit {
                self.clear();
                return;
            }
        }
        let bin = &mut self.bins[k];
        if grow > 0 {
            let old = bin.capacity();
            if bin.try_reserve_exact(grow).is_err() {
                return;
            }
            self.bytes.metadata += (bin.capacity() - old) * slot;
        }
        // An allocator may grant more than requested.
        if self.bytes.bytes() > self.limit - bytes {
            self.clear();
            return;
        }
        bin.push_reserved(block);
        self.bytes.payload += bytes;
    }
}
impl<T: Copy + Default> AdaptivePool<T> {
    pub fn acquire(&mut self, len: usize) -> Result<Block<T>, Error> {
        if let Some(b) = self.take(len) {
            return Ok(b);
        }
        Block::try_new(class(len)?)
    }
}
