//! Small sequences with uniquely owned overflow and a bounded reuse pool.
//! A pool scope is the authority for mutation and recycling. Immutable access
//! borrows only the sequence. There is no arena or host address in a local key.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;
use alloc::{boxed::Box, vec::Vec};
use core::{marker::PhantomData, mem};

mod pooled;
mod reuse;
pub use pooled::PooledVec;
pub use reuse::ReusePolicy;
pub use ruvex_memory::Buffers;
#[cfg(feature = "telemetry")]
mod telemetry;
#[cfg(feature = "telemetry")]
pub use telemetry::PoolStats;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Limit,
    Allocation,
    Invalid,
}
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub live_spills: usize,
    pub max_len: usize,
    pub payload_bytes: usize,
    pub idle_slots: usize,
    /// Number of empty overflow descriptors retained in addition to spare payloads.
    /// Only Compact uses these. A zero idle_slots limit disables both caches.
    pub empty_descriptors: usize,
}

type Brand<'id> = PhantomData<fn(&'id ()) -> &'id ()>;
mod sealed {
    use alloc::boxed::Box;

    pub trait Sealed<T> {
        type Shell;
        fn split(self) -> (Box<[T]>, Self::Shell);
        fn attach(block: Box<[T]>, shell: Self::Shell) -> Self;
    }
}
/// One allocation with a fat pointer stored in the cell.
pub struct Direct<T>(Box<[T]>);
/// One extra, reusable pointer-sized link to keep the cell small.
pub struct Compact<T>(Box<[Box<[T]>; 1]>);
// Only compact storage needs to keep an allocation while the actual
// elements are staged. The pool always owns both parts during construction.
impl<T> sealed::Sealed<T> for Direct<T> {
    type Shell = ();
    #[inline(always)]
    fn split(self) -> (Box<[T]>, ()) {
        (self.0, ())
    }
    #[inline(always)]
    fn attach(block: Box<[T]>, (): ()) -> Self {
        Self(block)
    }
}
impl<T> sealed::Sealed<T> for Compact<T> {
    type Shell = Self;
    #[inline(always)]
    fn split(mut self) -> (Box<[T]>, Self) {
        (core::mem::take(&mut self.0[0]), self)
    }
    #[inline(always)]
    fn attach(block: Box<[T]>, mut shell: Self) -> Self {
        debug_assert!(shell.0[0].is_empty());
        shell.0[0] = block;
        shell
    }
}

#[doc(hidden)]
pub trait Storage<T>: sealed::Sealed<T> {
    const HEADER: usize;
    fn fresh(x: Box<[T]>) -> Result<Self, Error>
    where
        Self: Sized;
    fn block(&self) -> &[T];
    fn block_mut(&mut self) -> &mut Box<[T]>;
}
impl<T> Storage<T> for Direct<T> {
    const HEADER: usize = 0;
    #[inline]
    fn fresh(x: Box<[T]>) -> Result<Self, Error> {
        Ok(Self(x))
    }
    #[inline(always)]
    fn block(&self) -> &[T] {
        &self.0
    }
    #[inline(always)]
    fn block_mut(&mut self) -> &mut Box<[T]> {
        &mut self.0
    }
}
impl<T> Storage<T> for Compact<T> {
    const HEADER: usize = size_of::<Box<[T]>>();
    fn fresh(x: Box<[T]>) -> Result<Self, Error> {
        let mut one = Vec::new();
        one.try_reserve_exact(1).map_err(|_| Error::Allocation)?;
        if one.capacity() != 1 {
            return Err(Error::Allocation);
        }
        one.push(x);
        let b = one
            .into_boxed_slice()
            .try_into()
            .map_err(|_| Error::Allocation)?;
        Ok(Self(b))
    }
    #[inline(always)]
    fn block(&self) -> &[T] {
        &self.0[0]
    }
    #[inline(always)]
    fn block_mut(&mut self) -> &mut Box<[T]> {
        &mut self.0[0]
    }
}

// Only trusted slice-backed producers are allowed to specify an allocation
// length. The mapper sees each element once, after all size checks.
trait Source<T> {
    fn len(&self) -> usize;
    fn write(self, destination: &mut [T]);
    fn append(self, destination: &mut Vec<T>);
}

impl<T: Copy> Source<T> for (&[T], &[T]) {
    #[inline]
    fn len(&self) -> usize {
        self.0.len() + self.1.len()
    }
    #[inline]
    fn write(self, dst: &mut [T]) {
        let (x, y) = dst.split_at_mut(self.0.len());
        x.copy_from_slice(self.0);
        y.copy_from_slice(self.1);
    }
    #[inline]
    fn append(self, dst: &mut Vec<T>) {
        dst.extend_from_slice(self.0);
        dst.extend_from_slice(self.1);
    }
}

struct Converted<'a, U, F>(&'a [U], F);
impl<T, U: Copy, F: FnMut(U) -> T> Source<T> for Converted<'_, U, F> {
    #[inline]
    fn len(&self) -> usize {
        self.0.len()
    }
    #[inline]
    fn write(mut self, dst: &mut [T]) {
        for (slot, &value) in dst.iter_mut().zip(self.0) {
            *slot = (self.1)(value);
        }
    }
    #[inline]
    fn append(self, dst: &mut Vec<T>) {
        dst.extend(self.0.iter().copied().map(self.1))
    }
}

pub struct Pool<'id, T, B: Storage<T> = Direct<T>> {
    limits: Limits,
    policy: ReusePolicy,
    // Largest recently published stream length class, bounded by the
    // representable sequence length. Joins and cancelled builds have no vote.
    stream_class: u32,
    // A shorter first row must not lower the limit for overlapping leases.
    batch_class: u32,
    // Last known-length query and a lower bound on the smallest spare
    // capable of holding it. Removal cannot invalidate a lower bound.
    fit_need: u32,
    fit_floor: u32,
    #[cfg(feature = "telemetry")]
    stats: PoolStats,
    active: usize,
    live: usize,
    idle: usize,
    spare: Vec<B>,
    // An initialized block stays available between short builds. This counts as
    // one idle slot, with its capacity charged to the same payload budget.
    stage: Box<[T]>,
    holder: Option<B::Shell>,
    // Empty metadata only. No elements are kept beyond idle_slots.
    descriptors: Vec<B>,
    _brand: Brand<'id>,
    _elements: PhantomData<T>,
}
/// The owner lifetime is unique even for nested pools with identical limits.
/// A spilled value cannot escape or be returned to another pool.
/// ```compile_fail
/// use inline_storage::{Inline,Direct,Limits,with_pool};
/// let l=Limits{live_spills:8,max_len:256,payload_bytes:1024,idle_slots:2,empty_descriptors:4};
/// with_pool::<u8,Direct<u8>,_>(l,|one|{
///     let item=Inline::<u8,14>::join(&[1;16], &[], one).unwrap();
///     with_pool::<u8,Direct<u8>,_>(l,|other|item.recycle(other)).unwrap()
/// }).unwrap();
/// ```
/// ```compile_fail
/// use inline_storage::{Inline,Direct,Limits,with_pool};
/// let l=Limits{live_spills:8,max_len:256,payload_bytes:1024,idle_slots:2,empty_descriptors:4};
/// let value=with_pool::<u8,Direct<u8>,_>(l,|p|Inline::<u8,14>::new(p)).unwrap();
/// ```
pub fn with_pool<T: Copy + Default, B: Storage<T>, R>(
    limits: Limits,
    run: impl for<'id> FnOnce(&mut Pool<'id, T, B>) -> R,
) -> Result<R, Error> {
    with_pool_policy(limits, ReusePolicy::Stack, run)
}

/// Open an isolated pool using the requested capacity reuse policy.
/// The selection applies to all writers, joins and subsequent growth.
pub fn with_pool_policy<T: Copy + Default, B: Storage<T>, R>(
    limits: Limits,
    policy: ReusePolicy,
    run: impl for<'id> FnOnce(&mut Pool<'id, T, B>) -> R,
) -> Result<R, Error> {
    if size_of::<T>() == 0 || limits.max_len > u32::MAX as usize {
        return Err(Error::Invalid);
    }
    Ok(run(&mut Pool {
        limits,
        policy,
        stream_class: 0,
        batch_class: 0,
        fit_need: 0,
        fit_floor: 0,
        #[cfg(feature = "telemetry")]
        stats: PoolStats::default(),
        active: 0,
        live: 0,
        idle: 0,
        spare: Vec::new(),
        stage: Box::default(),
        holder: None,
        descriptors: Vec::new(),
        _brand: PhantomData,
        _elements: PhantomData,
    }))
}

impl<T: Copy + Default, B: Storage<T>> Pool<'_, T, B> {
    /// Live payload reservations, including any unrecycled drops.
    pub fn live_bytes(&self) -> usize {
        self.live + self.abandoned_bytes()
    }
    pub fn idle_bytes(&self) -> usize {
        self.idle - self.abandoned_bytes()
    }
    /// Reusable payloads, including a staged buffer between builds.
    pub fn idle_slots(&self) -> usize {
        self.spare.len() + usize::from(self.holder.is_some() && self.limits.idle_slots != 0)
    }
    /// Cached Compact descriptors without payloads.
    pub fn empty_descriptors(&self) -> usize {
        self.descriptors.len()
    }
    // With caching disabled the only observable staged allocation belongs
    // to a forgotten lease. It remains charged until trim or the next use.
    fn abandoned_bytes(&self) -> usize {
        if self.limits.idle_slots == 0 {
            self.idle
        } else {
            0
        }
    }
    /// Reserved spill slots, including any unrecycled drops.
    pub fn active(&self) -> usize {
        self.active + usize::from(self.abandoned_bytes() != 0)
    }
    /// Reservation accounting including metadata. Dropped but unrecycled
    /// entries are still charged until the end of the pool scope.
    pub fn retained_bytes(&self) -> usize {
        (self.live + self.idle)
            .saturating_add(self.spare.capacity() * size_of::<B>())
            .saturating_add(
                (self.active + self.spare.len() + usize::from(self.holder.is_some()))
                    .saturating_mul(B::HEADER),
            )
            .saturating_add(self.descriptors.capacity() * size_of::<B>())
            .saturating_add(self.descriptors.len() * B::HEADER)
    }
    /// Release idle payloads and empty descriptors. The backing array of
    /// spare handles stays allocated and included in retained_bytes().
    pub fn trim(&mut self) {
        #[cfg(feature = "telemetry")]
        self.stats.evict(
            self.spare.len() + usize::from(self.holder.is_some()),
            self.idle,
        );
        self.stage = Box::default();
        self.holder = None;
        self.stream_class = 0;
        self.batch_class = 0;
        self.fit_need = 0;
        self.fit_floor = 0;
        self.spare.clear();
        self.descriptors = Vec::new();
        self.idle = 0;
    }
    #[inline(always)]
    fn bytes(buf: &B) -> usize {
        mem::size_of_val(buf.block())
    }
    #[inline]
    fn fill(&mut self, a: &[T], b: &[T], preferred: usize, credit: usize) -> Result<B, Error> {
        // Callers validate the requested length before taking a slot.
        a.len().checked_add(b.len()).ok_or(Error::Limit)?;
        self.fill_from((a, b), preferred, credit)
    }

    #[inline]
    fn fill_from(
        &mut self,
        input: impl Source<T>,
        preferred: usize,
        credit: usize,
    ) -> Result<B, Error> {
        let need = input.len();
        if credit == 0 && self.active == self.limits.live_spills {
            return Err(Error::Limit);
        }
        let available = self.limits.payload_bytes - (self.live - credit);
        if need > available / size_of::<T>() {
            return Err(Error::Limit);
        }
        self.clear_abandoned();
        // An ordinary Inline operation may follow a Builder.
        let mut reuse = match self.policy {
            ReusePolicy::Stack => self.take_stage().or_else(|| self.spare.pop()),
            ReusePolicy::SizeClasses => {
                self.unstage();
                if credit == 0 {
                    self.take_fitting(need, preferred)
                } else {
                    self.take_growth(need, preferred)
                }
            }
        };
        if let Some(mut buf) = reuse {
            let bytes = Self::bytes(&buf);
            self.idle -= bytes;
            // Do not let an oversized cached block eat the last room for
            // an equally sized peer that two fresh allocations could fit.
            let crowded = bytes > preferred.saturating_mul(size_of::<T>())
                && self.active + usize::from(credit == 0) < self.limits.live_spills
                && need * size_of::<T>() <= available / 2
                && available - bytes < need * size_of::<T>();
            if buf.block().len() >= need && !crowded {
                // Publish the live charge only after conversion succeeds.
                // On unwind the checked-out block is simply dropped.
                input.write(&mut buf.block_mut()[..need]);
                self.live = self.live - credit + bytes;
                self.active += usize::from(credit == 0);
                #[cfg(feature = "telemetry")]
                self.record_transfer(credit, true);
                return Ok(buf);
            }
            #[cfg(feature = "telemetry")]
            self.stats.evict(1, bytes);
            reuse = Some(buf);
        } else if B::HEADER != 0 {
            reuse = self.descriptors.pop();
        }
        self.allocate(input, preferred, available, credit, reuse)
    }
    #[inline(never)]
    fn allocate(
        &mut self,
        input: impl Source<T>,
        preferred: usize,
        available: usize,
        credit: usize,
        mut reuse: Option<B>,
    ) -> Result<B, Error> {
        let need = input.len();
        let max = self
            .limits
            .max_len
            .min(available.min(isize::MAX as usize) / size_of::<T>());
        if need > max {
            return Err(Error::Limit);
        }
        let goal = preferred.min(max).max(need);
        if self.idle > available - goal * size_of::<T>() {
            self.make_room(available - goal * size_of::<T>())
        }
        // Keep only the reusable descriptor. During growth the old live
        // payload stays intact until a complete replacement exists.
        if let Some(old) = &mut reuse {
            *old.block_mut() = Box::default();
        }
        let mut raw = Vec::new();
        raw.try_reserve_exact(goal).map_err(|_| Error::Allocation)?;
        #[cfg(feature = "telemetry")]
        self.stats
            .payload(raw.capacity() * size_of::<T>(), self.live + self.idle);
        if raw.capacity() > max {
            return Err(Error::Limit);
        }
        input.append(&mut raw);
        self.adopt(raw, available, credit, reuse)
    }

    // Both allocation and ownership transfer commit here. The caller has
    // checked the spill limit, available bytes and maximum element count.
    fn adopt(
        &mut self,
        mut raw: Vec<T>,
        available: usize,
        credit: usize,
        mut reuse: Option<B>,
    ) -> Result<B, Error> {
        // Every spill has a nonempty prefix. Keep the tail private and
        // initialized without invoking user Default while a charge is in flight.
        if raw.len() != raw.capacity() {
            let pad = raw[0];
            raw.resize_with(raw.capacity(), || pad);
        }
        let block = raw.into_boxed_slice();
        let b = if let Some(mut old) = reuse.take() {
            #[cfg(feature = "telemetry")]
            self.stats.descriptor(B::HEADER, true);
            *old.block_mut() = block;
            old
        } else {
            let fresh = B::fresh(block)?;
            #[cfg(feature = "telemetry")]
            self.stats.descriptor(B::HEADER, false);
            fresh
        };
        let bytes = Self::bytes(&b);
        if self.idle > available - bytes {
            self.make_room(available - bytes)
        }
        self.live = self.live - credit + bytes;
        self.active += usize::from(credit == 0);
        #[cfg(feature = "telemetry")]
        self.record_transfer(credit, false);
        Ok(b)
    }
}

#[repr(u8)]
enum Repr<T, const N: usize, B> {
    Local { used: u8, values: [T; N] },
    Spill { used: u32, buf: B },
}
/// Move-only sequence. Return it with recycle to make capacity reusable.
/// An ordinary drop frees the block but conservatively retains its budget
/// reservation until the end of the pool scope.
#[must_use = "Recycle the sequence into its pool before discarding it"]
pub struct Inline<'id, T, const N: usize, B = Direct<T>>(Repr<T, N, B>, Brand<'id>);

impl<'id, T: Copy + Default, const N: usize, B: Storage<T>> Inline<'id, T, N, B> {
    pub fn new(_: &Pool<'id, T, B>) -> Self {
        const { assert!(N <= u8::MAX as usize) };
        Self(
            Repr::Local {
                used: 0,
                values: [T::default(); N],
            },
            PhantomData,
        )
    }
    #[inline(always)]
    pub fn as_slice(&self) -> &[T] {
        match &self.0 {
            Repr::Local { used, values } => &values[..*used as usize],
            Repr::Spill { used, buf } => &buf.block()[..*used as usize],
        }
    }
    #[inline]
    pub fn into_parts(self) -> Parts<'id, T, N, B> {
        match self.0 {
            Repr::Local { used, values } => Parts::Local(used, values),
            Repr::Spill { used, buf } => {
                Parts::Block(Overflow(used, buf, PhantomData, PhantomData))
            }
        }
    }
    pub fn is_inline(&self) -> bool {
        matches!(self.0, Repr::Local { .. })
    }
    #[inline(always)]
    pub fn join(a: &[T], b: &[T], pool: &mut Pool<'id, T, B>) -> Result<Self, Error> {
        const { assert!(N <= u8::MAX as usize) };
        let n = a.len().checked_add(b.len()).ok_or(Error::Limit)?;
        if n > pool.limits.max_len {
            return Err(Error::Limit);
        }
        if n <= N {
            let mut values = [T::default(); N];
            values[..a.len()].copy_from_slice(a);
            values[a.len()..n].copy_from_slice(b);
            Ok(Self(
                Repr::Local {
                    used: n as u8,
                    values,
                },
                PhantomData,
            ))
        } else {
            let buf = pool.fill(a, b, n, 0)?;
            Ok(Self(
                Repr::Spill {
                    used: n as u32,
                    buf,
                },
                PhantomData,
            ))
        }
    }
    /// Convert a known-length slice directly into its final block.
    /// No iterator hint, scratch Vec or observable tail is required.
    #[inline]
    pub fn map_slice<U: Copy>(
        source: &[U],
        convert: impl FnMut(U) -> T,
        pool: &mut Pool<'id, T, B>,
    ) -> Result<Self, Error> {
        const { assert!(N <= u8::MAX as usize) };
        let n = source.len();
        if n > pool.limits.max_len {
            return Err(Error::Limit);
        }
        let input = Converted(source, convert);
        let repr = if n <= N {
            let mut values = [T::default(); N];
            input.write(&mut values[..n]);
            Repr::Local {
                used: n as u8,
                values,
            }
        } else {
            let buf = pool.fill_from(input, n, 0)?;
            Repr::Spill {
                used: n as u32,
                buf,
            }
        };
        Ok(Self(repr, PhantomData))
    }

    #[cold]
    #[inline(never)]
    fn grow(src: &[T], x: T, credit: usize, pool: &mut Pool<'id, T, B>) -> Result<B, Error> {
        let n = src.len();
        if n >= pool.limits.max_len {
            return Err(Error::Limit);
        }
        let target = if credit == 0 {
            (n * 2).max(4)
        } else {
            n.saturating_mul(2)
        };
        pool.fill(src, core::slice::from_ref(&x), target, credit)
    }
    #[inline(always)]
    pub fn push(&mut self, x: T, pool: &mut Pool<'id, T, B>) -> Result<(), Error> {
        match &mut self.0 {
            Repr::Local { used, values } => {
                let n = *used as usize;
                if n >= pool.limits.max_len {
                    return Err(Error::Limit);
                }
                if n < N {
                    values[n] = x;
                    *used += 1;
                } else {
                    let buf = Self::grow(values, x, 0, pool)?;
                    self.0 = Repr::Spill {
                        used: (N + 1) as u32,
                        buf,
                    }
                }
            }
            Repr::Spill { used, buf } => {
                let n = *used as usize;
                // Every block, including a borrowed spare, is bounded by this
                // pool's immutable max_len. Recheck only on actual growth.
                if let Some(slot) = buf.block_mut().get_mut(n) {
                    *slot = x
                } else {
                    let new = Self::grow(buf.block(), x, Pool::<T, B>::bytes(buf), pool)?;
                    pool.recycle(mem::replace(buf, new));
                }
                *used += 1
            }
        }
        Ok(())
    }
    #[inline]
    pub fn recycle(self, pool: &mut Pool<'id, T, B>) {
        if let Repr::Spill { buf, .. } = self.0 {
            pool.recycle_live(buf);
        }
    }
}

/// A single incremental construction. No final length or size hint is needed.
/// The cursor remains separate from the eventual cell until finish. Dropping
/// an unfinished writer automatically recycles its overflow.
pub struct Writer<'p, 'id, T: Copy + Default, const N: usize, B: Storage<T> = Direct<T>> {
    pool: &'p mut Pool<'id, T, B>,
    prefix: [T; N],
    used: usize,
    overflow: Option<Inline<'id, T, N, B>>,
}
impl<'p, 'id, T: Copy + Default, const N: usize, B: Storage<T>> Writer<'p, 'id, T, N, B> {
    pub fn new(pool: &'p mut Pool<'id, T, B>) -> Self {
        const { assert!(N <= u8::MAX as usize) };
        Self {
            pool,
            prefix: [T::default(); N],
            used: 0,
            overflow: None,
        }
    }
    #[inline(always)]
    pub fn push(&mut self, x: T) -> Result<(), Error> {
        if self.used < N {
            if self.used >= self.pool.limits.max_len {
                return Err(Error::Limit);
            }
            self.prefix[self.used] = x;
            self.used += 1;
            Ok(())
        } else {
            self.append_overflow(x)
        }
    }
    #[inline(never)]
    fn append_overflow(&mut self, x: T) -> Result<(), Error> {
        if let Some(v) = self.overflow.as_mut() {
            return v.push(x, self.pool);
        }
        let buf = Inline::<T, N, B>::grow(&self.prefix, x, 0, self.pool)?;
        self.overflow = Some(Inline(
            Repr::Spill {
                used: (N + 1) as u32,
                buf,
            },
            PhantomData,
        ));
        Ok(())
    }
    #[inline]
    pub fn finish(mut self) -> Inline<'id, T, N, B> {
        if let Some(x) = self.overflow.take() {
            return x;
        }
        Inline(
            Repr::Local {
                used: self.used as u8,
                values: self.prefix,
            },
            PhantomData,
        )
    }
}
impl<T: Copy + Default, const N: usize, B: Storage<T>> Drop for Writer<'_, '_, T, N, B> {
    fn drop(&mut self) {
        if let Some(v) = self.overflow.take() {
            v.recycle(self.pool)
        }
    }
}

mod builder;
pub use builder::Builder;

/// Owned sequence components for consumers embedding the tag in another enum.
pub enum Parts<'id, T, const N: usize, B = Direct<T>> {
    Local(u8, [T; N]),
    Block(Overflow<'id, T, B>),
}
/// Branded pooled storage with a private logical length.
#[must_use = "Recycle the block into its pool when finished"]
pub struct Overflow<'id, T, B = Direct<T>>(u32, B, Brand<'id>, core::marker::PhantomData<T>);
impl<'id, T: Copy + Default, B: Storage<T>> Overflow<'id, T, B> {
    #[inline(always)]
    pub fn as_slice(&self) -> &[T] {
        &self.1.block()[..self.0 as usize]
    }
    #[inline]
    pub fn recycle(self, pool: &mut Pool<'id, T, B>) {
        pool.recycle_live(self.1);
    }
}

impl<'id, T: Copy + Default, B: Storage<T>> Pool<'id, T, B> {
    #[inline]
    pub fn copy_block(&mut self, src: &[T]) -> Result<Overflow<'id, T, B>, Error> {
        if src.len() > self.limits.max_len || src.is_empty() {
            return Err(Error::Limit);
        }
        let buf = self.fill(src, &[], src.len(), 0)?;
        Ok(Overflow(src.len() as u32, buf, PhantomData, PhantomData))
    }
}
