//! Shared bytes use little-endian lanes within sequentially consistent words.
//! Typed elements are naturally aligned and cannot straddle a word. DataView
//! and bulk copies may span words and do not promise whole-range atomicity.
use super::*;
use alloc::sync::Arc;
use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering::SeqCst};

#[derive(Debug)]
struct Storage {
    queue: Queue,
    words: Vec<AtomicU64>,
    len: AtomicUsize,
    maximum: Option<usize>,
}
#[derive(Clone, Debug)]
pub struct SharedBlock(Arc<Storage>);
impl SharedBlock {
    pub fn new(len: usize, maximum: Option<usize>, limit: usize) -> Result<Self, Error> {
        if len > maximum.unwrap_or(len) {
            return Err(Error::OutOfBounds);
        }
        let mut block = Block::new_shared(0, maximum.or(Some(len)), limit)?;
        let mut shared = block.export(limit)?;
        // A newly allocated handle must be the only owner before publication.
        drop(block);
        let storage = Arc::get_mut(&mut shared.0).ok_or(Error::Allocation)?;
        storage.maximum = maximum;
        storage.len.store(len, SeqCst);
        Ok(shared)
    }

    pub fn same_storage(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
    pub fn byte_length(&self) -> usize {
        self.0.len.load(SeqCst)
    }
    pub fn reserved(&self) -> usize {
        self.0.words.capacity() * 8 + size_of::<Storage>() + 2 * size_of::<usize>()
    }
    pub(super) fn grow(&self, len: usize) -> Result<(), Error> {
        if len > self.0.maximum.ok_or(Error::Fixed)? {
            return Err(Error::OutOfBounds);
        }
        self.0
            .len
            .fetch_update(SeqCst, SeqCst, |old| (old <= len).then_some(len))
            .map(|_| ())
            .map_err(|_| Error::OutOfBounds)
    }
    fn check(&self, start: usize, size: usize) -> Result<(), Error> {
        if start
            .checked_add(size)
            .is_none_or(|end| end > self.byte_length())
        {
            return Err(Error::OutOfBounds);
        }
        Ok(())
    }
    pub fn read(&self, mut pos: usize, mut out: &mut [u8]) -> Result<(), Error> {
        self.check(pos, out.len())?;
        while !out.is_empty() {
            let i = pos % 8;
            let n = out.len().min(8 - i);
            let bytes = self.0.words[pos / 8].load(SeqCst).to_le_bytes();
            out[..n].copy_from_slice(&bytes[i..i + n]);
            pos += n;
            out = &mut out[n..];
        }
        Ok(())
    }
    pub fn write(&self, mut pos: usize, mut input: &[u8]) -> Result<(), Error> {
        self.check(pos, input.len())?;
        while !input.is_empty() {
            let n = input.len().min(8 - pos % 8);
            let mut bytes = [0; 8];
            bytes[..n].copy_from_slice(&input[..n]);
            self.update(pos, n, Update::Exchange(u64::from_le_bytes(bytes)));
            pos += n;
            input = &input[n..];
        }
        Ok(())
    }
    pub(super) fn update(&self, pos: usize, n: usize, op: Update) -> u64 {
        let word = &self.0.words[pos / 8];
        let shift = (pos % 8) * 8;
        let mask = u64::MAX >> (64 - n * 8);
        let mut old = word.load(SeqCst);
        loop {
            let lane = (old >> shift) & mask;
            let Some(next) = op.apply(lane) else {
                return lane;
            };
            let merged = (old & !(mask << shift)) | ((next & mask) << shift);
            match word.compare_exchange_weak(old, merged, SeqCst, SeqCst) {
                Ok(_) => return lane,
                Err(actual) => old = actual,
            }
        }
    }
}
impl Block {
    pub fn exported(&self) -> Option<&SharedBlock> {
        self.external.as_ref()
    }
    /// Reserve the maximum up front. A peer can grow without reallocating
    /// storage or silently increasing the memory charge in another heap.
    pub fn export(&mut self, available: usize) -> Result<SharedBlock, Error> {
        if let Some(handle) = &self.external {
            return Ok(handle.clone());
        }
        if !self.shared {
            return Err(Error::Fixed);
        }
        let count = self.max_byte_length().div_ceil(8);
        let overhead = size_of::<Storage>() + 2 * size_of::<usize>();
        if count > available.saturating_sub(overhead) / 8 || available < overhead {
            return Err(Error::Limit);
        }
        let mut words = Vec::new();
        words
            .try_reserve_exact(count)
            .map_err(|_| Error::Allocation)?;
        if words.capacity() > (available - overhead) / 8 {
            return Err(Error::Limit);
        }
        for chunk in self.bytes()?.chunks(8) {
            let mut bytes = [0; 8];
            bytes[..chunk.len()].copy_from_slice(chunk);
            words.push(AtomicU64::new(u64::from_le_bytes(bytes)));
        }
        words.resize_with(count, || AtomicU64::new(0));
        let handle = SharedBlock(Arc::new(Storage {
            queue: Queue::default(),
            words,
            len: AtomicUsize::new(self.byte_length()),
            maximum: self.maximum,
        }));
        *self = Self::import(handle.clone());
        Ok(handle)
    }
    pub fn import(handle: SharedBlock) -> Self {
        Self {
            data: None,
            shared: true,
            immutable: false,
            maximum: handle.0.maximum,
            external: Some(handle),
        }
    }
}

// The queue contains no heap handles. A ticket belongs to one waiting agent.
// Its owner alone can release the slot, including when the task is dropped.
use core::sync::atomic::AtomicBool;
#[derive(Debug, Default)]
struct Queue {
    busy: AtomicBool,
    next: AtomicU64,
    slots: [Entry; 32],
}
#[derive(Debug, Default)]
struct Entry {
    sequence: AtomicU64,
    offset: AtomicUsize,
    notified: AtomicBool,
    expired: AtomicBool,
}
struct Guard<'a>(&'a AtomicBool);
impl Drop for Guard<'_> {
    fn drop(&mut self) {
        self.0.store(false, SeqCst)
    }
}
impl Queue {
    // Bounded critical sections, without guest, allocator, or host callbacks.
    fn acquire(&self) -> Guard<'_> {
        while self
            .busy
            .compare_exchange_weak(false, true, SeqCst, SeqCst)
            .is_err()
        {
            core::hint::spin_loop()
        }
        Guard(&self.busy)
    }
}
pub struct Ticket {
    block: SharedBlock,
    index: usize,
}
impl Ticket {
    /// Serialize expiration against notification. A late notifier cannot
    /// claim a waiter that has already timed out.
    pub fn poll(&self, expire: bool) -> Option<bool> {
        let q = &self.block.0.queue;
        let slot = &q.slots[self.index];
        if !expire {
            return slot
                .notified
                .load(SeqCst)
                .then(|| !slot.expired.load(SeqCst));
        }
        let _guard = q.acquire();
        let ready = slot.notified.load(SeqCst) && !slot.expired.load(SeqCst);
        slot.expired.store(!ready, SeqCst);
        slot.notified.store(true, SeqCst);
        Some(ready)
    }
}
impl Drop for Ticket {
    fn drop(&mut self) {
        let q = &self.block.0.queue;
        let _guard = q.acquire();
        q.slots[self.index].sequence.store(0, SeqCst);
    }
}
impl SharedBlock {
    pub fn subscribe(
        &self,
        offset: usize,
        width: Width,
        expected: u64,
    ) -> Result<Option<Ticket>, Error> {
        let n = width as usize;
        if !matches!(width, Width::Four | Width::Eight) || !offset.is_multiple_of(n) {
            return Err(Error::Misaligned);
        }
        self.check(offset, n)?;
        let q = &self.0.queue;
        let _guard = q.acquire();
        let mut bytes = [0; 8];
        self.read(offset, &mut bytes[..n])?;
        if u64::from_le_bytes(bytes) != expected {
            return Ok(None);
        }
        let index = q
            .slots
            .iter()
            .position(|s| s.sequence.load(SeqCst) == 0)
            .ok_or(Error::Limit)?;
        let id = q.next.load(SeqCst).checked_add(1).ok_or(Error::Limit)?;
        q.next.store(id, SeqCst);
        let entry = &q.slots[index];
        entry.offset.store(offset, SeqCst);
        entry.notified.store(false, SeqCst);
        entry.expired.store(false, SeqCst);
        entry.sequence.store(id, SeqCst);
        Ok(Some(Ticket {
            block: self.clone(),
            index,
        }))
    }
    pub fn notify(&self, offset: usize, count: usize) -> usize {
        let q = &self.0.queue;
        let _guard = q.acquire();
        let mut n = 0;
        while n < count {
            let Some(s) = q
                .slots
                .iter()
                .filter(|s| {
                    s.sequence.load(SeqCst) != 0
                        && s.offset.load(SeqCst) == offset
                        && !s.notified.load(SeqCst)
                })
                .min_by_key(|s| s.sequence.load(SeqCst))
            else {
                break;
            };
            s.notified.store(true, SeqCst);
            n += 1;
        }
        n
    }
}
