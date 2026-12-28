use super::{Pool, Storage};

/// Saturating counters for a pool scope. All sizes are bytes unless marked
/// as a count. Allocation traffic counts successful capacity reservations
/// at their new size, including growth of the handle vectors. Allocator
/// overhead, the stack-resident Pool and caller-owned cells are excluded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PoolStats {
    pub payload_allocations: usize,
    pub payload_allocated_bytes: usize,
    pub descriptor_allocations: usize,
    pub descriptor_allocated_bytes: usize,
    /// Growth of the spare and empty-descriptor handle arrays.
    pub metadata_allocations: usize,
    pub metadata_allocated_bytes: usize,
    /// Successful reuses, including acquisition of an existing stage.
    pub payload_hits: usize,
    /// Handles inspected while selecting best-fit blocks for known lengths.
    pub fit_probes: usize,
    /// Compact headers reused independently of their original payload.
    pub descriptor_hits: usize,
    /// Payloads released on replacement, rejection, cancellation or trim.
    /// Unrecycled drops and destruction of the pool are outside its scope.
    pub evictions: usize,
    pub evicted_bytes: usize,
    /// Prefix bytes copied when replacing an existing overflow allocation.
    pub growth_copied_bytes: usize,
    /// High-water reservations include temporary builder checkouts.
    pub peak_live_bytes: usize,
    pub peak_idle_bytes: usize,
    pub peak_payload_bytes: usize,
    pub peak_retained_bytes: usize,
    /// Includes overlap between a growing payload and its replacement.
    /// This can exceed the post-transfer reservation limit.
    pub peak_transient_payload_bytes: usize,
    pub peak_active: usize,
    pub peak_idle_slots: usize,
    pub peak_descriptors: usize,
}

impl PoolStats {
    pub(super) fn payload(&mut self, bytes: usize, charged: usize) {
        self.payload_allocations = self.payload_allocations.saturating_add(1);
        self.payload_allocated_bytes = self.payload_allocated_bytes.saturating_add(bytes);
        self.peak_transient_payload_bytes = self
            .peak_transient_payload_bytes
            .max(charged.saturating_add(bytes));
    }

    pub(super) fn descriptor(&mut self, bytes: usize, reused: bool) {
        if bytes == 0 {
            return;
        }
        if reused {
            self.descriptor_hits = self.descriptor_hits.saturating_add(1);
        } else {
            self.descriptor_allocations = self.descriptor_allocations.saturating_add(1);
            self.descriptor_allocated_bytes = self.descriptor_allocated_bytes.saturating_add(bytes);
        }
    }

    pub(super) fn metadata(&mut self, bytes: usize) {
        self.metadata_allocations = self.metadata_allocations.saturating_add(1);
        self.metadata_allocated_bytes = self.metadata_allocated_bytes.saturating_add(bytes);
    }

    pub(super) fn hit(&mut self) {
        self.payload_hits = self.payload_hits.saturating_add(1);
    }

    pub(super) fn evict(&mut self, count: usize, bytes: usize) {
        self.evictions = self.evictions.saturating_add(count);
        self.evicted_bytes = self.evicted_bytes.saturating_add(bytes);
    }

    pub(super) fn copy_growth(&mut self, bytes: usize) {
        self.growth_copied_bytes = self.growth_copied_bytes.saturating_add(bytes);
    }
}

impl<T: Copy + Default, B: Storage<T>> Pool<'_, T, B> {
    /// Snapshot the counters since the pool opened, including any trims.
    pub fn stats(&self) -> PoolStats {
        self.stats
    }

    pub(super) fn observe(&mut self) {
        self.stats.peak_live_bytes = self.stats.peak_live_bytes.max(self.live_bytes());
        self.stats.peak_idle_bytes = self.stats.peak_idle_bytes.max(self.idle_bytes());
        self.stats.peak_payload_bytes = self.stats.peak_payload_bytes.max(self.live + self.idle);
        self.stats.peak_retained_bytes = self.stats.peak_retained_bytes.max(self.retained_bytes());
        self.stats.peak_active = self.stats.peak_active.max(self.active());
        self.stats.peak_idle_slots = self.stats.peak_idle_slots.max(self.idle_slots());
        self.stats.peak_descriptors = self.stats.peak_descriptors.max(self.empty_descriptors());
    }

    pub(super) fn record_transfer(&mut self, credit: usize, reused: bool) {
        if reused {
            self.stats.hit();
        }
        self.stats.copy_growth(credit);
        self.observe();
    }
}
