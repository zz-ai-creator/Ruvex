use super::{Pool, Storage};
use alloc::boxed::Box;
use ruvex_memory::StdVec;

/// All policies share the same payload, slot and descriptor budgets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReusePolicy {
    /// Take the staged block or the last returned block. On byte pressure
    /// release the idle cache in one pass.
    #[default]
    Stack,
    /// Select the smallest fitting capacity in a power-of-two band for
    /// known lengths. Unhinted builders reuse the most recent eligible
    /// block up to the observed stream class. Recycling and a matching
    /// top-of-stack checkout have amortized constant cost. A class search
    /// scans at most idle_slots handles and moves at most one other handle.
    /// Byte pressure evicts the largest blocks first.
    SizeClasses,
}

// Grow the handle arrays lazily, independently of the caller's upper bound.
fn reserve_handle<B>(handles: &mut StdVec<B>, limit: usize) -> bool {
    let len = handles.len();
    let more = len.max(1).min(limit - len);
    handles.try_reserve_exact(more).is_ok()
}

impl<T: Copy + Default, B: Storage<T>> Pool<'_, T, B> {
    // A cancelled build or an inline finish may leave its stage in place.
    // Include it in the same search before a different request.
    pub(super) fn unstage(&mut self) {
        if let Some(b) = self.take_stage() {
            self.idle -= Self::bytes(&b);
            self.recycle(b);
        }
    }

    pub(super) fn take_fitting(&mut self, need: usize, preferred: usize) -> Option<B> {
        let mut upper = need.checked_next_power_of_two()?.max(preferred);
        let floor = if self.fit_need as usize == need {
            self.fit_floor as usize
        } else {
            need
        };
        let mut best = None;
        for (i, b) in self.spare.iter().enumerate().rev() {
            #[cfg(feature = "telemetry")]
            {
                self.stats.fit_probes = self.stats.fit_probes.saturating_add(1);
            }
            let len = b.block().len();
            if len >= need && len <= upper {
                best = Some(i);
                if len == floor {
                    break;
                }
                upper = len - 1;
            }
        }
        let b = self.spare.swap_remove(best?);
        self.fit_need = need as u32;
        self.fit_floor = b.block().len() as u32;
        Some(b)
    }

    // Growth has no final length either. A previously witnessed larger
    // band can absorb the remaining stream in one transfer. This affects
    // reuse only, leaving fresh allocation targets and budgets unchanged.
    pub(super) fn take_growth(&mut self, need: usize, preferred: usize) -> Option<B> {
        let upper = preferred.max(self.batch_class.max(self.stream_class) as usize);
        let i = self.spare.iter().rposition(|b| {
            let n = b.block().len();
            n >= need && n <= upper
        })?;
        Some(self.spare.swap_remove(i))
    }

    // No hint and no speculative input reads. A published spill is evidence
    // for starting a future stream above the initial allocation class.
    // Learn the actual length, never the excess capacity of a borrowed block.
    #[inline]
    pub(super) fn published(&mut self, len: usize) {
        if len > self.stream_class as usize {
            self.stream_class = (len as u32).checked_next_power_of_two().unwrap_or(u32::MAX);
        }
    }

    #[inline]
    pub(super) fn prepare_stage(&mut self, starter: usize) {
        // Take the previous class for the first row. If every outstanding
        // lease can reach its limit at once, a short first row need not
        // exclude large cached blocks from its concurrent peers. In a
        // constrained pool retain the more conservative per-lease decay.
        let ceiling = if self.active == 0 {
            let previous = self.stream_class;
            let fully_funded = self
                .limits
                .live_spills
                .checked_mul(self.limits.max_len)
                .and_then(|n| n.checked_mul(size_of::<T>()))
                .is_some_and(|bytes| bytes <= self.limits.payload_bytes);
            self.batch_class = if fully_funded { previous } else { 0 };
            self.stream_class >>= 1;
            previous
        } else {
            self.batch_class.max(self.stream_class)
        };
        let upper = starter.max(ceiling as usize);
        if self.stage.len() > upper {
            self.unstage();
        }
        if self.holder.is_some() {
            return;
        }
        if let Some(last) = self.spare.last() {
            let b = if last.block().len() <= upper {
                self.spare.pop().unwrap()
            } else {
                let Some(i) = self.spare.iter().rposition(|b| b.block().len() <= upper) else {
                    return;
                };
                self.spare.swap_remove(i)
            };
            self.install(b);
        }
    }

    // Called with no staged block. On a miss the working buffer must
    // share the slot quota even when every cached capacity is unsuitable.
    pub(super) fn reserve_stage_slot(&mut self) {
        if self.limits.idle_slots != 0 && self.spare.len() == self.limits.idle_slots {
            let i = self
                .spare
                .iter()
                .enumerate()
                .max_by_key(|(_, b)| b.block().len())
                .expect("full spare cache")
                .0;
            let old = self.spare.swap_remove(i);
            self.idle -= Self::bytes(&old);
            self.release(old);
        }
    }

    // Completed streams are better evidence than a buffer just outgrown.
    // Keep scratch capacity behind the next published buffer so another
    // builder need not repeat the same growth immediately.
    pub(super) fn recycle_intermediate(&mut self, b: B, starter: usize) {
        let len = b.block().len();
        if self.policy == ReusePolicy::Stack {
            if len <= starter {
                self.recycle(b);
            } else {
                #[cfg(feature = "telemetry")]
                self.stats.evict(1, Self::bytes(&b));
            }
            return;
        }
        let upper = len.next_power_of_two();
        if self.spare.iter().any(|x| {
            let n = x.block().len();
            n > upper / 2 && n <= upper
        }) {
            self.release(b);
            return;
        }
        let index = self.spare.len();
        self.recycle(b);
        if self.spare.len() > index {
            self.spare.swap(0, index);
        }
    }

    pub(super) fn make_room(&mut self, remaining: usize) {
        if self.policy == ReusePolicy::Stack {
            self.trim();
        } else {
            debug_assert!(self.holder.is_none());
            // Sort only on byte pressure. Repeated largest-first removal
            // would otherwise need a quadratic sequence of scans.
            self.spare.sort_unstable_by_key(|b| b.block().len());
            while self.idle > remaining {
                let old = self.spare.pop().expect("missing charged spare");
                self.idle -= Self::bytes(&old);
                self.release(old);
            }
        }
    }

    /// Discard a payload, retaining only its empty descriptor when allowed.
    pub(super) fn release(&mut self, mut b: B) {
        #[cfg(feature = "telemetry")]
        self.stats.evict(1, Self::bytes(&b));
        if B::HEADER == 0
            || self.limits.idle_slots == 0
            || self.descriptors.len() >= self.limits.empty_descriptors
        {
            return;
        }
        *b.block_mut() = Box::default();
        let full = self.descriptors.len() == self.descriptors.capacity();
        if full && !reserve_handle(&mut self.descriptors, self.limits.empty_descriptors) {
            return;
        }
        #[cfg(feature = "telemetry")]
        if full {
            self.stats
                .metadata(self.descriptors.capacity() * size_of::<B>());
        }
        self.descriptors.push_reserved(b);
        #[cfg(feature = "telemetry")]
        self.observe();
    }

    #[inline]
    fn has_spare_slot(&self) -> bool {
        self.spare.len() + usize::from(self.holder.is_some()) < self.limits.idle_slots
    }

    // A live block is fully charged. Moving that charge to idle cannot
    // increase the payload total, even when the byte budget is exhausted.
    #[inline]
    pub(super) fn recycle_live(&mut self, b: B) {
        let bytes = Self::bytes(&b);
        self.live -= bytes;
        self.active -= 1;
        if self.has_spare_slot() {
            self.cache(b, bytes);
        } else {
            self.release(b);
        }
    }

    // Growth already credited the old block toward its replacement.
    // Caching it again requires room for both allocations.
    #[inline]
    pub(super) fn recycle(&mut self, b: B) {
        if !self.has_spare_slot() {
            self.release(b);
            return;
        }
        let bytes = Self::bytes(&b);
        if bytes > self.limits.payload_bytes - self.live - self.idle {
            #[cfg(feature = "telemetry")]
            self.stats.evict(1, bytes);
            return;
        }
        self.cache(b, bytes);
    }

    #[inline]
    fn cache(&mut self, b: B, bytes: usize) {
        debug_assert!(bytes <= self.limits.payload_bytes - self.live - self.idle);
        let full = self.spare.len() == self.spare.capacity();
        if full && !reserve_handle(&mut self.spare, self.limits.idle_slots) {
            #[cfg(feature = "telemetry")]
            self.stats.evict(1, bytes);
            return;
        }
        #[cfg(feature = "telemetry")]
        if full {
            self.stats.metadata(self.spare.capacity() * size_of::<B>());
        }
        self.idle += bytes;
        if self.policy == ReusePolicy::SizeClasses {
            let n = b.block().len() as u32;
            if n >= self.fit_need && n < self.fit_floor {
                self.fit_floor = n;
            }
        }
        self.spare.push_reserved(b);
        #[cfg(feature = "telemetry")]
        self.observe();
    }
}
