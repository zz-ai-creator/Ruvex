use crate::{Bin, Error, Scratch};

const UNIT: usize = size_of::<Word>();
const SMALL: usize = 16 / UNIT;
const MIN: usize = 32 / UNIT;
const MAX: usize = 256 / UNIT;

pub type Block = crate::Block<Word>;

/// Hosts may discard an idle block, including during teardown or reentry.
/// The returning thread can differ from the allocating thread. Requests
/// count native words. The recycle callback runs in Drop and must not panic.
pub trait BlockStorage {
    fn take(words: usize) -> Option<Block>;
    fn recycle(block: Block);
}

/// Compact default for short overlapping lifetimes, independent of element width.
pub type Blocks = BlockCache<24, 12, 8, 3>;
/// Explicit host-selected live window. Each class can retain up to N returns.
pub type Window<const N: usize> = BlockCache<N, N, N, N>;

/// Host-selected limits on idle slots in the 32, 64, 128 and 256 byte bins.
/// Each slot costs one pointer. Active results never consume the idle budget.
pub struct BlockCache<const A: usize, const B: usize, const C: usize, const D: usize> {
    a: Bin<Word, MIN, A>,
    b: Bin<Word, { 2 * MIN }, B>,
    c: Bin<Word, { 4 * MIN }, C>,
    d: Bin<Word, MAX, D>,
}

impl<const A: usize, const B: usize, const C: usize, const D: usize> Default
    for BlockCache<A, B, C, D>
{
    fn default() -> Self {
        Self::new()
    }
}

impl<const A: usize, const B: usize, const C: usize, const D: usize> BlockCache<A, B, C, D> {
    pub const fn new() -> Self {
        Self {
            a: Bin::new(),
            b: Bin::new(),
            c: Bin::new(),
            d: Bin::new(),
        }
    }
    pub fn clear(&mut self) {
        *self = Self::new();
    }
    pub fn retained_bytes(&self) -> usize {
        self.a.bytes() + self.b.bytes() + self.c.bytes() + self.d.bytes()
    }
    pub fn take(&mut self, words: usize) -> Option<Block> {
        if words <= MIN {
            self.a.take()
        } else if words <= 2 * MIN {
            self.b.take()
        } else if words <= 4 * MIN {
            self.c.take()
        } else if words <= MAX {
            self.d.take()
        } else {
            None
        }
    }
    pub fn recycle(&mut self, block: Block) {
        match block.as_slice().len() {
            MIN => self.a.put(block),
            MAX => self.d.put(block),
            n if n == 2 * MIN => self.b.put(block),
            n if n == 4 * MIN => self.c.put(block),
            _ => {}
        }
    }
}

pub struct Uncached;
impl BlockStorage for Uncached {
    fn take(_: usize) -> Option<Block> {
        None
    }
    fn recycle(_: Block) {}
}

// The callback is bound by the new owner on every acquisition. An operand
// has no reference to the host. Spare words are private even after reuse.
enum Payload {
    Inline([Word; SMALL]),
    Heap(Block, fn(Block)),
}

/// Unpublished storage. Only the initialized logical prefix belongs to the caller.
pub struct Storage(Payload);
impl Storage {
    #[inline]
    pub fn acquire<H: BlockStorage>(size: usize) -> Result<Self, Error> {
        if size <= SMALL {
            return Ok(Self(Payload::Inline([0; SMALL])));
        }
        if size <= MAX
            && let Some(block) = H::take(size)
            && block.as_slice().len() >= size
        {
            return Ok(Self(Payload::Heap(block, H::recycle)));
        }
        Self::allocate(size, H::recycle)
    }

    #[inline(never)]
    fn allocate(size: usize, release: fn(Block)) -> Result<Self, Error> {
        let (capacity, release) = if size <= MAX {
            (size.next_power_of_two().max(MIN), release)
        } else {
            (size, drop::<Block> as fn(Block))
        };
        let block = Block::try_new(capacity).map_err(|_| Error::Allocation)?;
        Ok(Self(Payload::Heap(block, release)))
    }

    /// The writer has already initialized the whole requested slice.
    /// For a cancellation that fits inline, simply move the first full
    /// inline block. Only the canonical prefix can ever be read.
    #[inline]
    pub fn compact(&mut self, requested: usize, used: usize) {
        if requested > SMALL && used <= SMALL {
            self.move_inline();
        }
    }

    #[inline(never)]
    fn move_inline(&mut self) {
        *self = Self(Payload::Inline(
            *self.read().first_chunk::<SMALL>().unwrap(),
        ));
    }

    pub fn retained_bytes(&self) -> usize {
        match &self.0 {
            Payload::Inline(_) => 0,
            Payload::Heap(block, _) => block.as_slice().len() * UNIT,
        }
    }

    #[inline]
    pub fn read(&self) -> &[Word] {
        match &self.0 {
            Payload::Inline(data) => data,
            Payload::Heap(block, _) => block.as_slice(),
        }
    }

    #[inline]
    pub fn write(&mut self, size: usize) -> &mut [Word] {
        match &mut self.0 {
            Payload::Inline(data) => &mut data[..size],
            Payload::Heap(block, _) => &mut block.as_mut_slice()[..size],
        }
    }
}

impl Drop for Storage {
    #[inline]
    fn drop(&mut self) {
        if let Payload::Heap(block, release) = &mut self.0 {
            release(block.take());
        }
    }
}

/// Temporary storage does not evict independently owned results.
#[inline]
pub fn temporary<R, E: From<Error>>(
    n: usize,
    run: impl FnOnce(&mut [Word]) -> Result<R, E>,
) -> Result<R, E> {
    Scratch::<Word, MAX>::exact(n, run)
}
