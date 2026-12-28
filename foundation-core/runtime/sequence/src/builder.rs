//! Unknown-length construction. One exclusive lease covers all writes.
//! A pooled block holds initialized slots. Only its written prefix is visible.
use super::{Direct, Error, Inline, Pool, Repr, ReusePolicy, Storage};
use alloc::boxed::Box;
use core::{marker::PhantomData, mem};
use ruvex_memory::StdVec;

impl<T: Copy + Default, B: Storage<T>> Pool<'_, T, B> {
    #[inline(always)]
    pub(super) fn take_stage(&mut self) -> Option<B> {
        let shell = self.holder.take()?;
        Some(B::attach(mem::take(&mut self.stage), shell))
    }

    #[inline(always)]
    pub(super) fn install(&mut self, b: B) {
        debug_assert!(self.holder.is_none());
        debug_assert!(self.stage.is_empty());
        let (block, shell) = b.split();
        self.stage = block;
        self.holder = Some(shell);
    }

    #[inline(always)]
    fn seal(&mut self) -> B {
        let b = self.take_stage().expect("missing staged block");
        let bytes = Self::bytes(&b);
        self.idle -= bytes;
        self.live += bytes;
        self.active += 1;
        #[cfg(feature = "telemetry")]
        self.observe();
        b
    }

    #[inline]
    fn park(&mut self, b: B) {
        if self.policy == ReusePolicy::SizeClasses {
            self.reserve_stage_slot();
        }
        let bytes = Self::bytes(&b);
        self.live -= bytes;
        self.active -= 1;
        self.idle += bytes;
        self.install(b);
        #[cfg(feature = "telemetry")]
        self.observe();
    }

    #[inline(always)]
    pub(super) fn clear_abandoned(&mut self) {
        if self.limits.idle_slots == 0 && self.holder.is_some() {
            self.discard_stage()
        }
    }
    #[cold]
    fn discard_stage(&mut self) {
        #[cfg(feature = "telemetry")]
        self.stats.evict(1, mem::size_of_val(self.stage.as_ref()));
        self.idle -= mem::size_of_val(self.stage.as_ref());
        self.holder = None;
        self.stage = Box::default();
    }
}

// Only the lease needs cleanup. The write cursor stays out of the
// destructor's state and can remain in a register across successful pushes.
struct Lease<'p, 'id, T: Copy + Default, B: Storage<T>>(&'p mut Pool<'id, T, B>);

/// Build a sequence without knowing its final length. Finishing a short
/// sequence leaves the writable block in place. Longer sequences take ownership
/// of its allocation. Drop cancels construction.
#[must_use = "Call finish to transfer the sequence"]
pub struct Builder<'p, 'id, T: Copy + Default, const N: usize, B: Storage<T> = Direct<T>> {
    lease: Lease<'p, 'id, T, B>,
    cursor: usize,
    local: Option<[T; N]>,
}
impl<'p, 'id, T: Copy + Default, const N: usize, B: Storage<T>> Builder<'p, 'id, T, N, B> {
    const STARTER: usize = (if N < 2 { 4 } else { N * 2 }).next_power_of_two();

    #[inline(always)]
    pub fn new(pool: &'p mut Pool<'id, T, B>) -> Self {
        const { assert!(N <= u8::MAX as usize) };
        pool.clear_abandoned();
        if pool.active < pool.limits.live_spills {
            if pool.policy == ReusePolicy::SizeClasses {
                pool.prepare_stage(Self::STARTER);
            } else if pool.holder.is_none()
                && let Some(b) = pool.spare.pop()
            {
                pool.install(b);
            }
        }
        #[cfg(feature = "telemetry")]
        if pool.holder.is_some() {
            pool.stats.hit();
        }
        debug_assert!(pool.holder.is_none() || pool.active < pool.limits.live_spills);
        Self {
            lease: Lease(pool),
            cursor: 0,
            local: None,
        }
    }
    /// Consume an iterator one element at a time, ignoring its size hint.
    #[inline(always)]
    pub fn try_collect(
        pool: &'p mut Pool<'id, T, B>,
        source: impl IntoIterator<Item = T>,
    ) -> Result<Inline<'id, T, N, B>, Error> {
        let mut builder = Self::new(pool);
        for item in source {
            builder.push(item)?
        }
        Ok(builder.finish())
    }
    pub fn len(&self) -> usize {
        self.cursor
    }
    pub fn is_empty(&self) -> bool {
        self.cursor == 0
    }
    #[inline]
    pub fn as_slice(&self) -> &[T] {
        if let Some(a) = &self.local {
            &a[..self.cursor]
        } else {
            &self.lease.0.stage[..self.cursor]
        }
    }
    #[inline(always)]
    pub fn push(&mut self, v: T) -> Result<(), Error> {
        let n = self.cursor;
        if let Some(slot) = self.lease.0.stage.get_mut(n) {
            *slot = v;
        } else {
            Self::refill(self.lease.0, &mut self.local, n, v)?;
        }
        self.cursor = n + 1;
        Ok(())
    }
    #[cold]
    #[inline(never)]
    fn refill(
        p: &mut Pool<'id, T, B>,
        local: &mut Option<[T; N]>,
        n: usize,
        v: T,
    ) -> Result<(), Error> {
        if n >= p.limits.max_len {
            return Err(Error::Limit);
        }
        if local.is_some()
            || p.active == p.limits.live_spills
            || n >= (p.limits.payload_bytes - p.live) / size_of::<T>()
        {
            // A quota too small for scratch space must not prevent an inline result.
            if n >= N {
                return Err(Error::Limit);
            }
            if local.is_none() {
                let mut a = [T::default(); N];
                a[..n].copy_from_slice(&p.stage);
                *local = Some(a);
            }
            local.as_mut().unwrap()[n] = v;
            return Ok(());
        }
        // The exclusive lease searched for any eligible starter during
        // checkout. An empty stage at the first push proves that no block
        // can fit, and no other borrower could have returned one since.
        // Do not repeat the same search for a one-element request.
        if n == 0 {
            debug_assert!(p.holder.is_none());
            debug_assert!(p.stage.is_empty());
            let available = p.limits.payload_bytes - p.live;
            let spare = p.descriptors.pop();
            let block = p.allocate(
                (&[][..], core::slice::from_ref(&v)),
                Self::STARTER,
                available,
                0,
                spare,
            )?;
            p.park(block);
            return Ok(());
        }
        // Growing a stream should not consume its successor's cached block.
        // Keep the descriptor whenever the spare set need not be evicted.
        let charge = n * size_of::<T>();
        if p.spare.is_empty()
            || (p.policy == ReusePolicy::Stack
                && charge <= p.limits.payload_bytes - p.live - p.idle)
        {
            let available = (p.limits.payload_bytes - p.live).min(isize::MAX as usize);
            let limit = p.limits.max_len.min(available / size_of::<T>());
            let goal = n.saturating_mul(2).min(limit);
            if goal <= n {
                return Err(Error::Limit);
            }
            debug_assert_eq!(p.stage.len(), n);
            debug_assert!(p.idle >= charge);
            let mut next = StdVec::new();
            next.try_reserve_exact(goal)
                .map_err(|_| Error::Allocation)?;
            #[cfg(feature = "telemetry")]
            p.stats
                .payload(next.capacity() * size_of::<T>(), p.live + p.idle);
            if next.capacity() > limit {
                return Err(Error::Limit);
            }
            next.copy_reserved(&p.stage);
            next.resize_with_reserved(next.capacity(), || v);
            #[cfg(feature = "telemetry")]
            {
                p.stats.descriptor(B::HEADER, true);
                p.stats.evict(1, charge);
                p.stats.copy_growth(charge);
            }
            p.idle = p.idle - charge + mem::size_of_val(next.as_slice());
            p.stage = next.into_boxed_slice();
            #[cfg(feature = "telemetry")]
            p.observe();
            return Ok(());
        }
        // The old charge is credited during growth. A failed allocation
        // restores the original block, including every committed element.
        let old = p.seal();
        let input = old.block();
        match p.fill(
            input,
            core::slice::from_ref(&v),
            n.saturating_mul(2),
            charge,
        ) {
            Ok(b) => {
                p.park(b);
                p.recycle_intermediate(old, Self::STARTER);
                Ok(())
            }
            Err(e) => {
                p.park(old);
                Err(e)
            }
        }
    }
    #[inline(always)]
    pub fn finish(self) -> Inline<'id, T, N, B> {
        let n = self.cursor;
        if n <= N {
            let values = if let Some(a) = self.local {
                a
            } else if let Some(first) = self.lease.0.stage.first_chunk::<N>() {
                // Slots are initialized. The private tail cannot be read:
                // Inline::push always overwrites a slot before exposing it.
                *first
            } else {
                let mut a = [T::default(); N];
                a[..n].copy_from_slice(&self.lease.0.stage[..n]);
                a
            };
            Inline(
                Repr::Local {
                    used: n as u8,
                    values,
                },
                PhantomData,
            )
        } else {
            if self.lease.0.policy == ReusePolicy::SizeClasses {
                self.lease.0.published(n);
            }
            let buf = self.lease.0.seal();
            Inline(
                Repr::Spill {
                    used: n as u32,
                    buf,
                },
                PhantomData,
            )
        }
    }
}
impl<T: Copy + Default, B: Storage<T>> Drop for Lease<'_, '_, T, B> {
    #[inline(always)]
    fn drop(&mut self) {
        self.0.clear_abandoned();
    }
}
