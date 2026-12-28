//! Insertion-ordered index for externally owned records. Hashes are
//! supplied by the owner and a candidate match always checks equality.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;
mod bitmap;
mod cache;
pub mod compact;
pub mod edits;
pub mod positions;
pub use bitmap::Bitmap;
pub use cache::Cache;
use ruvex_memory::StdVec;
// The entry budget fits u32. Multiply-high also handles partial
// final capacities without rounding the caller's limit.
#[inline]
fn bucket(hash: u32, count: usize) -> usize {
    debug_assert!(count != 0 && u32::try_from(count).is_ok());
    ((u64::from(hash) * count as u64) >> 32) as usize
}

const END: u32 = u32::MAX;

// Row i holds the head of bucket i independently of its entry.
// A vacant row may still anchor a nonempty bucket.
#[derive(Clone, Copy)]
struct Link {
    head: u32,
    hash: u64,
    // Hash bucket successor while occupied, free list successor otherwise.
    chain: u32,
    previous: u32,
    next: u32,
}

impl Link {
    const EMPTY: Self = Self {
        head: END,
        hash: u64::MAX,
        chain: END,
        previous: END,
        next: END,
    };
}

const _: () = assert!(size_of::<Link>() == 24);

pub const ROW_BYTES: usize = size_of::<Link>();
pub struct OrderedIndex {
    // One initialized row per bucket, including unused positions.
    links: StdVec<Link>,
    len: usize,
    free: u32,
    first: u32,
    last: u32,
    // Lower bound on the initial run whose insertion positions match
    // their row numbers. Reusing the last free row does not prove order.
    prefix: u32,
}
impl Default for OrderedIndex {
    fn default() -> Self {
        Self::new()
    }
}
impl OrderedIndex {
    pub const fn new() -> Self {
        Self {
            links: StdVec::new(),
            len: 0,
            free: END,
            first: END,
            last: END,
            prefix: 0,
        }
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn retained_bytes(&self) -> usize {
        self.links.capacity() * ROW_BYTES
    }
    pub fn is_full(&self) -> bool {
        self.len == self.links.len()
    }
    pub fn extent(&self) -> usize {
        if self.free == END {
            self.len
        } else {
            self.links.len()
        }
    }
    /// Grow only when full so there are no vacant rows to rehash.
    /// Failure leaves the logical table untouched.
    pub fn grow(&mut self, target: u32) -> Result<(), GrowError> {
        let n = self.len;
        let target = target as usize;
        if !self.is_full() || target <= n {
            return Err(GrowError::Invalid);
        }
        self.links
            .try_reserve_exact(target - n)
            .map_err(|_| GrowError::Allocation)?;
        // Only rebuild after all fallible growth is complete.
        for row in &mut self.links {
            row.head = END;
        }
        self.links.resize_reserved(target, Link::EMPTY);
        for slot in 0..n {
            let index = bucket(self.links[slot].hash as u32, target);
            self.links[slot].chain = self.links[index].head;
            self.links[index].head = slot as u32;
        }

        Ok(())
    }
    #[inline]
    fn locate<E>(
        &self,
        hash: u64,
        mut matches: impl FnMut(u32) -> Result<bool, E>,
    ) -> Result<Option<(u32, u32)>, E> {
        if self.is_empty() {
            return Ok(None);
        }
        let mut slot = self.links[bucket(hash as u32, self.links.len())].head;
        let mut previous = END;
        while slot != END {
            let link = &self.links[slot as usize];
            if link.hash == hash && matches(slot)? {
                return Ok(Some((slot, previous)));
            }
            previous = slot;
            slot = link.chain;
        }
        Ok(None)
    }

    #[inline]
    pub fn find<E>(
        &self,
        hash: u64,
        matches: impl FnMut(u32) -> Result<bool, E>,
    ) -> Result<Option<u32>, E> {
        Ok(self.locate(hash, matches)?.map(|v| v.0))
    }
    /// Call after checking uniqueness and ensuring spare space.
    #[inline]
    pub fn append<E>(
        &mut self,
        hash: u64,
        store: impl FnOnce(u32) -> Result<(), E>,
    ) -> Result<Option<u32>, E> {
        if self.is_full() {
            return Ok(None);
        }
        let slot = if self.free != END {
            self.free
        } else {
            self.len as u32
        };
        store(slot)?;
        let bucket = bucket(hash as u32, self.links.len());
        // Read the old head before publishing: the row may itself own
        // this bucket or the head of a completely unrelated chain.
        let head = self.links[bucket].head;
        let row = &mut self.links[slot as usize];
        if self.free != END {
            self.free = row.chain;
        }
        row.hash = hash;
        row.chain = head;
        row.previous = self.last;
        row.next = END;
        self.links[bucket].head = slot;
        if self.last == END {
            self.first = slot;
        } else {
            self.links[self.last as usize].next = slot;
        }
        self.last = slot;
        if self.len == self.prefix as usize && slot == self.prefix {
            self.prefix += 1;
        }
        self.len += 1;

        Ok(Some(slot))
    }
    /// The owner may clear its matched cell before returning true.
    #[inline]
    pub fn remove<E>(
        &mut self,
        hash: u64,
        matches: impl FnMut(u32) -> Result<bool, E>,
    ) -> Result<bool, E> {
        let Some((slot, predecessor)) = self.locate(hash, matches)? else {
            return Ok(false);
        };
        let Link {
            chain,
            previous,
            next,
            ..
        } = self.links[slot as usize];
        if predecessor == END {
            let bucket = bucket(hash as u32, self.links.len());
            self.links[bucket].head = chain;
        } else {
            self.links[predecessor as usize].chain = chain;
        }
        if previous == END {
            self.first = next;
        } else {
            self.links[previous as usize].next = next;
        }
        if next == END {
            self.last = previous;
        } else {
            self.links[next as usize].previous = previous;
        }
        self.links[slot as usize].chain = self.free;
        self.free = slot;
        // All earlier prefix positions remain valid. Later positions
        // may shift even when the next insertion reuses this same row.
        self.prefix = self.prefix.min(slot);
        self.len -= 1;

        Ok(true)
    }
    pub fn clear(&mut self) {
        for row in &mut self.links {
            row.head = END;
        }
        self.first = END;
        self.last = END;
        self.free = END;
        self.prefix = 0;
        self.len = 0;
    }
    #[inline]
    pub fn indices(&self) -> impl Iterator<Item = usize> + '_ {
        let n = self.prefix as usize;
        let mut slot = if n == self.len {
            END
        } else if n == 0 {
            self.first
        } else {
            self.links[n - 1].next
        };
        (0..n).chain(core::iter::from_fn(move || {
            if slot == END {
                return None;
            }
            let index = slot as usize;
            slot = self.links[index].next;
            Some(index)
        }))
    }
}
#[derive(Debug, PartialEq, Eq)]
pub enum GrowError {
    Invalid,
    Allocation,
}
#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;
    #[test]
    fn bucket_endpoints_cover_arbitrary_entry_budgets() {
        for count in [1, 2, 3, 7, 33, 4093, u32::MAX as usize] {
            assert_eq!(bucket(0, count), 0);
            assert_eq!(bucket(u32::MAX, count), count - 1);
            assert_eq!(bucket(1 << 31, count), count >> 1);
        }
    }

    #[test]
    fn collisions_and_failed_publish() {
        let mut t = OrderedIndex::new();
        t.grow(3).unwrap();
        let put = |_: u32| Ok::<_, ()>(());
        assert_eq!(t.append(9, |_| Err(42)), Err(42));
        for i in 0..3 {
            assert_eq!(t.append(9, put), Ok(Some(i)))
        }
        assert!(t.remove(9, |i| Ok::<_, ()>(i == 1)).unwrap());
        assert_eq!(t.grow(6), Err(GrowError::Invalid));
        assert_eq!(t.append(3, put), Ok(Some(1)));
        t.grow(6).unwrap();
        assert_eq!(t.indices().collect::<Vec<_>>(), [0, 2, 1]);
        assert_eq!(t.find(3, |_| Ok::<_, ()>(true)), Ok(Some(1)));
        t.clear();
        assert!(t.is_empty());
    }
}
