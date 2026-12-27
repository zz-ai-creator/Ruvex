//! Ownership and bounded idle storage. No arithmetic or operand inspection.
use crate::{Error, Word};
use alloc::{boxed::Box, vec::Vec};

const UNIT: usize = size_of::<Word>();
const SMALL: usize = 16 / UNIT;
const MIN: usize = 32 / UNIT;
const MAX: usize = 256 / UNIT;

pub struct Block(Box<[Word]>);

/// Hosts may discard an idle block, including during teardown or reentry.
/// The returning thread can differ from the allocating thread. Requests
/// count native words. The recycle callback runs in Drop and must not panic.
pub trait BlockStorage {
    fn take(words: usize) -> Option<Block>;
    fn recycle(block: Block);
}

struct Bin<const WIDTH: usize, const COUNT: usize> {
    idle: [Option<Box<[Word; WIDTH]>>; COUNT],
    len: usize,
}

impl<const W: usize, const N: usize> Bin<W, N> {
    const fn new() -> Self {
        Self {
            idle: [const { None }; N],
            len: 0,
        }
    }
    fn take(&mut self) -> Option<Block> {
        self.len = self.len.checked_sub(1)?;
        Some(Block(self.idle[self.len].take()?))
    }
    fn put(&mut self, b: Block) {
        if self.len < N
            && let Ok(slot) = b.0.try_into()
        {
            self.idle[self.len] = Some(slot);
            self.len += 1;
        }
    }
    fn bytes(&self) -> usize {
        self.len * W * UNIT
    }
}

/// Same four payload capacities and retention counts for either word width.
pub type Blocks = BlockCache<24, 12, 8, 3>;

/// Host-selected limits on idle slots in the 32, 64, 128 and 256 byte bins.
/// Each slot costs one pointer. Active results never consume the idle budget.
pub struct BlockCache<const A: usize, const B: usize, const C: usize, const D: usize> {
    a: Bin<MIN, A>,
    b: Bin<{ 2 * MIN }, B>,
    c: Bin<{ 4 * MIN }, C>,
    d: Bin<MAX, D>,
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
        match block.0.len() {
            MIN => self.a.put(block),
            MAX => self.d.put(block),
            n if n == 2 * MIN => self.b.put(block),
            n if n == 4 * MIN => self.c.put(block),
            _ => {}
        }
    }
}

pub(super) struct Uncached;
impl BlockStorage for Uncached {
    fn take(_: usize) -> Option<Block> {
        None
    }
    fn recycle(_: Block) {}
}

// The callback is bound by the new owner on every acquisition. An operand
// has no reference to the host. Spare words are private even after reuse.
pub(super) enum Storage {
    Inline([Word; SMALL]),
    Heap(Block, fn(Block)),
}

impl Storage {
    #[inline]
    pub(super) fn acquire<H: BlockStorage>(size: usize) -> Result<Self, Error> {
        if size <= SMALL {
            return Ok(Self::Inline([0; SMALL]));
        }
        if size <= MAX
            && let Some(block) = H::take(size)
            && block.0.len() >= size
        {
            return Ok(Self::Heap(block, H::recycle));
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
        let mut data = Vec::new();
        data.try_reserve_exact(capacity)
            .map_err(|_| Error::Allocation)?;
        data.resize(capacity, 0);
        Ok(Self::Heap(Block(data.into_boxed_slice()), release))
    }

    /// The writer has already initialized the whole requested slice.
    /// For a cancellation that fits inline, simply move the first full
    /// inline block. Only the canonical prefix can ever be read.
    #[inline]
    pub(super) fn compact(&mut self, requested: usize, used: usize) {
        if requested > SMALL && used <= SMALL {
            self.move_inline();
        }
    }

    #[inline(never)]
    fn move_inline(&mut self) {
        *self = Self::Inline(*self.read().first_chunk::<SMALL>().unwrap());
    }

    pub(super) fn retained_bytes(&self) -> usize {
        match self {
            Self::Inline(_) => 0,
            Self::Heap(block, _) => block.0.len() * UNIT,
        }
    }

    #[inline]
    pub(super) fn read(&self) -> &[Word] {
        match self {
            Self::Inline(data) => data,
            Self::Heap(block, _) => &block.0,
        }
    }

    #[inline]
    pub(super) fn write(&mut self, size: usize) -> &mut [Word] {
        match self {
            Self::Inline(data) => &mut data[..size],
            Self::Heap(block, _) => &mut block.0[..size],
        }
    }
}

impl Drop for Storage {
    #[inline]
    fn drop(&mut self) {
        if let Self::Heap(block, release) = self {
            let owned = core::mem::take(&mut block.0);
            release(Block(owned));
        }
    }
}

/// Small division temporaries are stack-local. The uncommon overflow case
/// uses exactly the requested capacity and does not evict live result blocks.
pub(super) fn temporary<T>(
    n: usize,
    use_words: impl FnOnce(&mut [Word]) -> Result<T, Error>,
) -> Result<T, Error> {
    const LOCAL: usize = 256 / UNIT;
    if n <= LOCAL {
        use_words(&mut [0; LOCAL][..n])
    } else {
        let mut v = Vec::new();
        v.try_reserve_exact(n).map_err(|_| Error::Allocation)?;
        v.resize(n, 0);
        use_words(&mut v)
    }
}
