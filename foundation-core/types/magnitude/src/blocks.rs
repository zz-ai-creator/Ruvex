//! Small, independently owned magnitude buffers. The host only owns idle blocks.
use super::{BigInt, Digits, Error};
use alloc::{boxed::Box, vec::Vec};
use core::{fmt, mem::size_of_val};

#[repr(C)]
struct Payload<const N: usize> {
    // Keep the callback with its allocation. The result stores only the
    // size class and an owning pointer, with no reference to a pool.
    release: fn(Block),
    len: u32,
    data: [u32; N],
}

type Slot<const N: usize> = Box<[Payload<N>; 1]>;

fn new_slot<const N: usize>(release: fn(Block)) -> Result<Slot<N>, Error> {
    // Use fallible reservation before converting the single record into
    // a thin owning pointer. There is no second allocation for the limbs.
    let mut v = Vec::new();
    v.try_reserve_exact(1).map_err(|_| Error::Allocation)?;
    v.push(Payload {
        release,
        len: 0,
        data: [0; N],
    });
    Ok(v.into_boxed_slice()
        .try_into()
        .unwrap_or_else(|_| unreachable!()))
}

struct Free<const N: usize, const S: usize> {
    buffer: [Option<Slot<N>>; S],
    len: usize,
}
impl<const N: usize, const S: usize> Free<N, S> {
    const fn new() -> Self {
        Self {
            buffer: [const { None }; S],
            len: 0,
        }
    }
    fn bytes(&self) -> usize {
        self.len * size_of::<Payload<N>>()
    }
    fn pop(&mut self) -> Option<Slot<N>> {
        self.len = self.len.checked_sub(1)?;
        self.buffer[self.len].take()
    }
    fn push(&mut self, slot: Slot<N>) {
        if self.len < S {
            self.buffer[self.len] = Some(slot);
            self.len += 1;
        }
    }
}

enum Storage {
    Words8(Slot<8>),
    Words16(Slot<16>),
    Words32(Slot<32>),
    Words64(Slot<64>),
}
/// A uniquely owned allocation. Its previous contents cannot be observed by a host.
pub struct Block(Storage);

/// A bounded cache of idle allocations. The four bins store at most
/// 4 KiB in total on 32-bit and 64-bit hosts, excluding fixed headers.
/// The default limits are 24, 12, 8 and 3 idle blocks in ascending order.
/// Active results do not consume this allowance.
pub type Blocks = BlockCache<24, 12, 8, 3>;

/// Host-selected idle block counts for the 8, 16, 32 and 64 word classes.
/// A zero count disables retention for that class. Slots cost one pointer
/// each even when empty. A block is allocated only when a result needs it.
/// For example, `BlockCache<32, 32, 0, 0>` keeps only the two smaller classes.
pub struct BlockCache<const A: usize, const B: usize, const C: usize, const D: usize> {
    a: Free<8, A>,
    b: Free<16, B>,
    c: Free<32, C>,
    d: Free<64, D>,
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
            a: Free::new(),
            b: Free::new(),
            c: Free::new(),
            d: Free::new(),
        }
    }
    /// Retained idle allocation bytes, including each block header.
    pub fn retained_bytes(&self) -> usize {
        self.a.bytes() + self.b.bytes() + self.c.bytes() + self.d.bytes()
    }
    pub fn clear(&mut self) {
        *self = Self::new();
    }
    #[inline]
    pub fn take(&mut self, words: usize) -> Option<Block> {
        Some(Block(match words {
            3..=8 => Storage::Words8(self.a.pop()?),
            9..=16 => Storage::Words16(self.b.pop()?),
            17..=32 => Storage::Words32(self.c.pop()?),
            33..=64 => Storage::Words64(self.d.pop()?),
            _ => return None,
        }))
    }
    #[inline]
    pub fn recycle(&mut self, block: Block) {
        match block.0 {
            Storage::Words8(a) => self.a.push(a),
            Storage::Words16(a) => self.b.push(a),
            Storage::Words32(a) => self.c.push(a),
            Storage::Words64(a) => self.d.push(a),
        }
    }
}

/// Host access to idle storage. Either callback can run during teardown
/// or reentry. Recycle may run on a different thread and must not panic.
/// Return None or drop the block when the cache is unavailable.
pub trait BlockStorage {
    fn take(words: usize) -> Option<Block>;
    fn recycle(block: Block);
}
pub(super) struct Lease(Option<Block>);
impl Lease {
    /// The new owner must overwrite all visible words before publication.
    /// Only unpublished, uniquely owned digits may use this mutable view.
    #[inline]
    pub(super) fn acquire<A: Policy>(size: usize) -> Result<Self, Error> {
        Self::initialize::<A, _>(size, |_| (size, ())).map(|(lease, _)| lease)
    }

    // Bind every incoming owner, including storage returned from another
    // provider. Dispatch its capacity once for both binding and filling.
    #[inline(always)]
    pub(super) fn initialize<A: Policy, R>(
        size: usize,
        fill: impl FnOnce(&mut [u32]) -> (usize, R),
    ) -> Result<(Self, R), Error> {
        let mut block = A::acquire(size)?;
        fn bind<const N: usize>(p: &mut Payload<N>, release: fn(Block)) -> (&mut u32, &mut [u32]) {
            p.release = release;
            (&mut p.len, &mut p.data)
        }
        let (len, words) = match &mut block.0 {
            Storage::Words8(a) => bind(&mut a[0], A::recycle),
            Storage::Words16(a) => bind(&mut a[0], A::recycle),
            Storage::Words32(a) => bind(&mut a[0], A::recycle),
            Storage::Words64(a) => bind(&mut a[0], A::recycle),
        };
        // A writer can omit an unused carry word. Publish only the range
        // it initialized, keeping all spare words private to the lease.
        let (used, result) = fill(&mut words[..size]);
        debug_assert!((3..=size).contains(&used));
        *len = used as u32;
        Ok((Self(Some(block)), result))
    }

    #[inline]
    pub(super) fn parts(&mut self) -> (&mut u32, &mut [u32]) {
        fn split<const N: usize>(s: &mut Payload<N>) -> (&mut u32, &mut [u32]) {
            (&mut s.len, &mut s.data)
        }
        match &mut self.0.as_mut().expect("live block").0 {
            Storage::Words8(a) => split(&mut a[0]),
            Storage::Words16(a) => split(&mut a[0]),
            Storage::Words32(a) => split(&mut a[0]),
            Storage::Words64(a) => split(&mut a[0]),
        }
    }

    #[inline]
    pub(super) fn buffer(&mut self) -> &mut [u32] {
        let (len, data) = self.parts();
        &mut data[..*len as usize]
    }

    fn slot(&self) -> &Storage {
        &self.0.as_ref().expect("live block").0
    }
    pub(super) fn words(&self) -> &[u32] {
        fn read<const N: usize>(s: &Payload<N>) -> &[u32] {
            &s.data[..s.len as usize]
        }
        match self.slot() {
            Storage::Words8(a) => read(&a[0]),
            Storage::Words16(a) => read(&a[0]),
            Storage::Words32(a) => read(&a[0]),
            Storage::Words64(a) => read(&a[0]),
        }
    }
    pub(super) fn bytes(&self) -> usize {
        match self.slot() {
            Storage::Words8(a) => size_of_val(&**a),
            Storage::Words16(a) => size_of_val(&**a),
            Storage::Words32(a) => size_of_val(&**a),
            Storage::Words64(a) => size_of_val(&**a),
        }
    }
}
impl Drop for Lease {
    #[inline]
    fn drop(&mut self) {
        if let Some(block) = self.0.take() {
            let release = match &block.0 {
                Storage::Words8(a) => a[0].release,
                Storage::Words16(a) => a[0].release,
                Storage::Words32(a) => a[0].release,
                Storage::Words64(a) => a[0].release,
            };
            release(block);
        }
    }
}
impl fmt::Debug for Lease {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Block").field(&self.words()).finish()
    }
}

pub(super) trait Policy {
    const ENABLED: bool;
    fn acquire(words: usize) -> Result<Block, Error>;
    fn recycle(block: Block);
}
pub(super) struct Plain;
impl Policy for Plain {
    const ENABLED: bool = false;
    fn acquire(_: usize) -> Result<Block, Error> {
        unreachable!()
    }
    fn recycle(_: Block) {
        unreachable!()
    }
}
pub(super) struct Cached<A>(core::marker::PhantomData<A>);
impl<A: BlockStorage> Policy for Cached<A> {
    const ENABLED: bool = true;
    #[inline]
    fn acquire(words: usize) -> Result<Block, Error> {
        // A custom provider can return a block from another size class.
        // Check its capacity before use and rebind the release callback.
        if let Some(block) = A::take(words)
            && block.capacity() >= words
        {
            return Ok(block);
        }
        Block::new(words, A::recycle)
    }
    fn recycle(block: Block) {
        A::recycle(block);
    }
}
impl Block {
    fn capacity(&self) -> usize {
        match self.0 {
            Storage::Words8(_) => 8,
            Storage::Words16(_) => 16,
            Storage::Words32(_) => 32,
            Storage::Words64(_) => 64,
        }
    }
    #[inline(never)]
    fn new(words: usize, release: fn(Block)) -> Result<Block, Error> {
        Ok(Block(match words {
            3..=8 => Storage::Words8(new_slot(release)?),
            9..=16 => Storage::Words16(new_slot(release)?),
            17..=32 => Storage::Words32(new_slot(release)?),
            33..=64 => Storage::Words64(new_slot(release)?),
            _ => unreachable!(),
        }))
    }
}

#[inline(always)]
pub(super) fn fits<A: Policy>(size: usize) -> bool {
    A::ENABLED && (3..=64).contains(&size)
}
#[inline(always)]
pub(super) fn finish<A: Policy>(
    size: usize,
    negative: bool,
    write: impl FnOnce(&mut [u32]) -> usize,
) -> Result<BigInt, Error> {
    let (lease, ()) = Lease::initialize::<A, _>(size, |out| (write(out), ()))?;
    Ok(BigInt {
        negative,
        digits: Digits::Block(lease),
    })
}
