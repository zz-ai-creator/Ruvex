//! Optional per-heap spare storage. No allocation on return or during sweep.
use crate::{Heap, PropertyValue, StorageError, object::Object};
use alloc::vec::Vec;
type Array = ruvex_object::Properties<crate::Member>;

#[derive(Clone, Copy, Debug, Default)]
pub struct ReusePolicy {
    /// Includes metadata and all retained buffers. Zero disables retention.
    pub budget: usize,
    pub text: bool,
    pub dense: bool,
    pub object_slots: usize,
    pub profile: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Traffic {
    pub requests: u64,
    pub hits: u64,
    pub returns: u64,
    pub dropped: u64,
    pub reused_bytes: u64,
    /// Floor log2 of requested bytes, last bucket includes larger sizes.
    pub sizes: [u64; 17],
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReuseStats {
    pub metadata: usize,
    pub idle: usize,
    pub peak: usize,
    pub text: Traffic,
    pub dense: Traffic,
    pub numeric: Traffic,
    pub arrays: Traffic,
    pub objects: Traffic,
    pub snapshots: Traffic,
}
#[derive(Clone, Copy)]
pub(crate) enum Kind {
    Text,
    Dense,
    Numeric,
    Array,
    Object,
    Snapshot,
}
pub(crate) struct Pool {
    arrays: Vec<Array>,
    policy: ReusePolicy,
    stats: ReuseStats,
    text: Pages<u16>,
    dense: Pages<PropertyValue>,
    numeric: Pages<f64>,
    adaptive: bool,
    previous_live: usize,
    restarts: usize,
    allowance: usize,
}

// Each typed directory owns bounded pages of spare vector descriptors.
// A free slot and a per-capacity chain share the same link. No scans on
// checkout and no allocation during sweep. Collisions are safe misses.
struct Pages<T> {
    heads: [u16; 64],
    free: u16,
    pages: Vec<Vec<Node<T>>>,
    occupied: usize,
    max_pages: usize,
    misses: usize,
}
struct Node<T> {
    buffer: Vec<T>,
    next: u16,
}
impl<T> Pages<T> {
    fn new(count: usize) -> Result<Self, StorageError> {
        let mut pages = Vec::new();
        pages.try_reserve_exact(count)?;
        let mut store = Self {
            heads: [0; 64],
            free: 0,
            pages,
            occupied: 0,
            max_pages: count,
            misses: 0,
        };
        if count > 0 {
            store.grow(usize::MAX)?;
        }
        Ok(store)
    }
    fn grow(&mut self, available: usize) -> Result<usize, StorageError> {
        let mut page = Vec::new();
        if available < 16 * size_of::<Node<T>>() {
            return Ok(0);
        }
        page.try_reserve_exact(16)?;
        let n = page.capacity() * size_of::<Node<T>>();
        if n > available {
            return Ok(0);
        }
        for i in 0..16 {
            page.push(Node {
                buffer: Vec::new(),
                next: self.free,
            });
            self.free = (self.pages.len() * 16 + i + 1) as u16;
        }
        self.pages.push(page);
        Ok(n)
    }
    fn prepare(&mut self, available: usize) -> usize {
        if self.pages.len() >= self.max_pages {
            return 0;
        }
        self.misses += 1;
        if self.pages.is_empty() || self.misses >= 16 {
            self.misses = 0;
            return self.grow(available).unwrap_or(0);
        }
        0
    }
    fn release(&mut self) -> usize {
        let released = self
            .pages
            .iter()
            .map(|p| p.capacity() * size_of::<Node<T>>())
            .sum();
        self.pages.clear();
        self.occupied = 0;
        self.free = 0;
        self.heads.fill(0);
        self.misses = 0;
        released
    }
    fn bytes(&self) -> usize {
        self.pages.capacity() * size_of::<Vec<Node<T>>>()
            + self
                .pages
                .iter()
                .map(|p| p.capacity() * size_of::<Node<T>>())
                .sum::<usize>()
    }
    fn node(&mut self, id: u16) -> &mut Node<T> {
        let i = usize::from(id) - 1;
        &mut self.pages[i >> 4][i & 15]
    }
    fn index(n: usize) -> usize {
        (n ^ (n >> 6) ^ (n >> 12)) & 63
    }
    fn put(&mut self, buffer: Vec<T>) {
        self.occupied += 1;
        let key = Self::index(buffer.capacity());
        let id = self.free;
        self.free = self.node(id).next;
        let next = core::mem::replace(&mut self.heads[key], id);
        *self.node(id) = Node { buffer, next };
    }
    fn take(&mut self, n: usize) -> Option<Vec<T>> {
        let key = Self::index(n);
        let id = self.heads[key];
        if id == 0 || self.node(id).buffer.capacity() != n {
            return None;
        }
        self.occupied -= 1;
        let next = core::mem::replace(&mut self.free, id);
        let node = core::mem::replace(
            self.node(id),
            Node {
                buffer: Vec::new(),
                next,
            },
        );
        self.heads[key] = node.next;
        Some(node.buffer)
    }
}
fn bucket(n: usize) -> usize {
    (n.ilog2() as usize).min(16)
}
impl Pool {
    pub(crate) fn threshold(&mut self, live: usize, interval: usize) -> usize {
        let previous = core::mem::replace(&mut self.previous_live, live);
        let runs = core::mem::take(&mut self.restarts);
        let step = if self.adaptive && interval != usize::MAX {
            // Back off when survivors grow. Bound collection frequency on tiny heaps.
            let floor = self.policy.budget.max(64 << 10);
            // Amortize tracing across consecutive small evaluations. Scale
            // down when the allocation rate rises, even in a single long run.
            self.allowance = if runs >= 64 {
                self.allowance.saturating_mul(2).min(interval)
            } else if runs < 32 {
                self.allowance >> 1
            } else {
                self.allowance
            };
            self.allowance = self.allowance.max(floor);
            interval.min(
                self.allowance
                    .max(live.saturating_mul(2))
                    .max(live.saturating_sub(previous).saturating_mul(4)),
            )
        } else {
            interval
        };
        live.saturating_add(step)
    }
    fn traffic(&mut self, k: Kind) -> &mut Traffic {
        match k {
            Kind::Text => &mut self.stats.text,
            Kind::Array => &mut self.stats.arrays,
            Kind::Numeric => &mut self.stats.numeric,
            Kind::Dense => &mut self.stats.dense,
            Kind::Object => &mut self.stats.objects,
            Kind::Snapshot => &mut self.stats.snapshots,
        }
    }
    pub(crate) fn request(&mut self, k: Kind, n: usize, hit: usize) {
        if self.policy.profile && n != 0 {
            let t = self.traffic(k);
            t.requests = t.requests.saturating_add(1);
            let b = bucket(n);
            t.sizes[b] = t.sizes[b].saturating_add(1);
            if hit != 0 {
                t.hits = t.hits.saturating_add(1);
                t.reused_bytes = t.reused_bytes.saturating_add(hit as u64);
            }
        }
    }
    pub(crate) fn retain(&mut self, k: Kind, n: usize, eligible: bool) -> bool {
        let ok = eligible
            && n <= self
                .policy
                .budget
                .saturating_sub(self.stats.metadata + self.stats.idle);
        if ok {
            self.stats.idle += n;
            self.stats.peak = self.stats.peak.max(self.stats.idle + self.stats.metadata);
        }
        if self.policy.profile {
            let t = self.traffic(k);
            if ok {
                t.returns = t.returns.saturating_add(1)
            } else {
                t.dropped = t.dropped.saturating_add(1)
            }
        }
        ok
    }
    pub(crate) fn debit(&mut self, n: usize) {
        self.stats.idle -= n;
    }

    fn put<T>(&mut self, mut v: Vec<T>, k: Kind, bin: fn(&mut Self) -> &mut Pages<T>) {
        let bytes = v.capacity() * size_of::<T>();
        if bytes == 0 {
            return;
        }
        let eligible = bytes <= 32768 && bin(self).free != 0;
        if self.retain(k, bytes, eligible) {
            v.clear();
            bin(self).put(v);
        }
    }
    pub(crate) fn return_text(&mut self, v: Vec<u16>) {
        self.put(v, Kind::Text, |s| &mut s.text);
    }
    pub(crate) fn return_dense(&mut self, v: Vec<PropertyValue>) {
        self.put(v, Kind::Dense, |s| &mut s.dense);
    }
    fn take<T>(
        &mut self,
        count: usize,
        k: Kind,
        bin: fn(&mut Self) -> &mut Pages<T>,
    ) -> Option<Vec<T>> {
        let bytes = count.checked_mul(size_of::<T>())?;
        if bytes == 0 {
            return None;
        }
        let result = bin(self).take(count);
        if result.is_none() && bytes <= 32768 {
            let available = self.policy.budget - self.stats.metadata - self.stats.idle;
            self.stats.metadata += bin(self).prepare(available);
            self.stats.peak = self.stats.peak.max(self.stats.idle + self.stats.metadata);
        }
        let hit = if result.is_some() { bytes } else { 0 };
        self.debit(hit);
        self.request(k, bytes, hit);
        result
    }
    pub(crate) fn return_numeric(&mut self, v: Vec<f64>) {
        self.put(v, Kind::Numeric, |s| &mut s.numeric)
    }
    pub(crate) fn take_array(&mut self) -> Option<Array> {
        let value = self.arrays.pop();
        let bytes = value.as_ref().map_or(0, Array::field_capacity_bytes);
        self.debit(bytes);
        self.request(Kind::Array, size_of::<Array>(), bytes);
        value
    }
    pub(crate) fn return_array(&mut self, fields: &mut Array) {
        if !self.policy.dense || fields.length().is_none() {
            return;
        }
        let bytes = fields.field_capacity_bytes();
        if bytes == 0 || bytes > 32768 || self.arrays.len() == self.arrays.capacity() {
            return;
        }
        if let Some(v) = core::mem::take(fields).into_empty_array()
            && self.retain(Kind::Array, bytes, true)
        {
            self.arrays.push(v);
        }
    }
    fn grow<T>(
        &mut self,
        v: &mut Vec<T>,
        extra: usize,
        k: Kind,
        bin: fn(&mut Self) -> &mut Pages<T>,
    ) -> Result<(), StorageError> {
        let count = v.len().checked_add(extra).ok_or(StorageError::Limit)?;
        if let Some(mut next) = self.take(count, k, bin) {
            next.append(v);
            self.put(core::mem::replace(v, next), k, bin);
        } else {
            v.try_reserve_exact(extra)?;
        }
        Ok(())
    }
    pub(crate) fn grow_numeric(
        &mut self,
        v: &mut Vec<f64>,
        extra: usize,
    ) -> Result<(), StorageError> {
        self.grow(v, extra, Kind::Numeric, |s| &mut s.numeric)
    }
    pub(crate) fn grow_dense(
        &mut self,
        v: &mut Vec<PropertyValue>,
        extra: usize,
    ) -> Result<(), StorageError> {
        self.grow(v, extra, Kind::Dense, |s| &mut s.dense)
    }
    pub(crate) fn dense_buffer(&mut self, count: usize) -> Option<Vec<PropertyValue>> {
        self.take(count, Kind::Dense, |s| &mut s.dense)
    }
}

impl Heap {
    /// Configure an empty cache atomically. Existing live entries are unaffected.
    pub fn set_reuse(&mut self, p: ReusePolicy) -> Result<(), StorageError> {
        if p.budget > self.limit >> 5
            || p.object_slots > (self.limit >> 15).min(256)
            || (p.budget == 0 && p.object_slots != 0)
        {
            return Err(StorageError::Limit);
        }
        if p.budget == 0 {
            self.trim_reuse();
            return Ok(());
        }
        let mut pool = Vec::new();
        pool.try_reserve_exact(1)?;
        let mut objects = Vec::new();
        objects.try_reserve_exact(p.object_slots)?;
        let pages = (p.budget >> 12).clamp(1, 64);
        let text = Pages::new(if p.text { pages } else { 0 })?;
        let dense = Pages::new(if p.dense { (pages >> 2).max(1) } else { 0 })?;
        let numeric = Pages::new(if p.dense { (pages >> 2).max(1) } else { 0 })?;
        let mut arrays = Vec::new();
        if p.dense {
            arrays.try_reserve_exact((p.budget >> 12).min(32))?;
        }
        let metadata = arrays.capacity() * size_of::<Array>()
            + numeric.bytes()
            + pool.capacity() * size_of::<Pool>()
            + objects.capacity() * size_of::<Object>()
            + text.bytes()
            + dense.bytes();
        if metadata > p.budget {
            return Err(StorageError::Limit);
        }
        pool.push(Pool {
            policy: p,
            adaptive: false,
            restarts: 0,
            allowance: 0,
            previous_live: self.used(),
            arrays,
            text,
            dense,
            numeric,
            stats: ReuseStats {
                metadata,
                peak: metadata,
                ..Default::default()
            },
        });
        self.trim_reuse();
        self.pool = pool;
        self.recycled = objects;
        self.call_storage = Vec::new();
        Ok(())
    }
    /// Opt in after configuring reuse. Explicit collection settings win.
    pub fn adaptive_growth(&mut self, enabled: bool) {
        if let Some(p) = self.pool.first_mut() {
            p.adaptive = enabled;
            p.restarts = 0;
            p.allowance = 0;
            p.previous_live = self.stats.live_bytes;
            self.byte_threshold = p.threshold(self.stats.live_bytes, self.byte_interval);
        }
    }
    /// Count completed executions without changing the current GC deadline.
    pub fn note_restart(&mut self) {
        if let Some(p) = self.pool.first_mut()
            && p.adaptive
        {
            p.restarts = p.restarts.saturating_add(1);
        }
    }
    pub fn reuse_stats(&self) -> ReuseStats {
        self.pool.first().map_or_else(Default::default, |p| p.stats)
    }
    /// Release idle payloads and typed pages while retaining the policy.
    pub fn release_idle(&mut self) {
        self.call_storage = Vec::new();
        self.recycled.clear();
        if let Some(p) = self.pool.first_mut() {
            p.arrays.clear();
            p.stats.metadata -= p.text.release() + p.dense.release() + p.numeric.release();
            p.stats.idle = 0;
        }
    }
    /// Disable the policy and release spare capacity, preserving all live values.
    pub fn trim_reuse(&mut self) {
        self.adaptive_growth(false);
        self.pool = Vec::new();
        self.recycled = Vec::new();
        self.call_storage = Vec::new();
    }
    pub(crate) fn take_dense(&mut self, count: usize) -> Vec<PropertyValue> {
        self.pool
            .first_mut()
            .and_then(|p| p.dense_buffer(count))
            .unwrap_or_default()
    }
    /// Borrow inputs and the disjoint spare store together. The guard also
    /// restores ownership on unwind. The callback cannot mutate the heap.
    pub fn with_text_spares<R>(
        &mut self,
        f: impl FnOnce(&Heap, &mut dyn FnMut(usize) -> Option<Vec<u16>>) -> R,
    ) -> R {
        if self.pool.first().is_none_or(|p| {
            !p.policy.profile && p.text.occupied == 0 && p.text.pages.len() == p.text.max_pages
        }) {
            return f(self, &mut |_| None);
        }
        struct Guard<'a>(&'a mut Heap, Vec<Pool>);
        impl Drop for Guard<'_> {
            fn drop(&mut self) {
                self.0.pool = core::mem::take(&mut self.1);
            }
        }
        let pool = core::mem::take(&mut self.pool);
        let mut guard = Guard(self, pool);
        let store = &mut guard.1[0];
        f(guard.0, &mut |n| store.take(n, Kind::Text, |s| &mut s.text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruvex_value::Value;
    fn policy() -> ReusePolicy {
        ReusePolicy {
            budget: 16384,
            text: true,
            dense: true,
            object_slots: 4,
            profile: true,
        }
    }
    #[test]
    fn growth_tracks_restart_density_and_respects_explicit_limits() {
        let mut h = Heap::new(8 << 20);
        h.set_collection_growth(core::num::NonZeroUsize::new(1 << 20));
        h.set_reuse(policy()).unwrap();
        h.adaptive_growth(true);
        let initial = h.byte_threshold;
        for _ in 0..128 {
            h.note_restart();
        }
        h.collect(&[]).unwrap();
        assert!(h.byte_threshold > initial);
        for _ in 0..12 {
            for _ in 0..128 {
                h.note_restart();
            }
            h.collect(&[]).unwrap();
        }
        assert_eq!(h.byte_threshold, 1 << 20);
        h.collect(&[]).unwrap();
        assert_eq!(h.byte_threshold, 1 << 19);
        h.set_collection_growth(core::num::NonZeroUsize::new(12345));
        h.collect(&[]).unwrap();
        assert_eq!(h.byte_threshold, 12345);
    }

    #[test]
    fn text_buffers_return_only_after_last_live_prefix() {
        let mut h = Heap::new(1 << 20);
        h.set_reuse(policy()).unwrap();
        let mut text = Vec::with_capacity(320);
        text.extend_from_slice(&[65; 256]);
        let capacity = text.capacity();
        let a = h.start_prefix(text).unwrap();
        let b = h.extend_units(a, &[66]).unwrap().unwrap();
        h.collect(&[b]).unwrap();
        assert_eq!(h.get(b).unwrap()[256], 66);
        h.with_text_spares(|_, take| assert!(take(capacity).is_none()));
        h.collect(&[]).unwrap();
        assert!(h.get(b).is_none());
        h.with_text_spares(|_, take| {
            let v = take(capacity).unwrap();
            assert!(v.is_empty());
            assert_eq!(v.capacity(), capacity);
        });
        assert_eq!(h.reuse_stats().idle, 0);
    }
    #[test]
    fn ownership_limits_and_rollback() {
        let mut h = Heap::new(1 << 20);
        h.set_reuse(policy()).unwrap();
        let s = h.insert(alloc::vec![65;64]).unwrap();
        let d = h.dense_with_slots(4).unwrap();
        h.dense_store(d, 0, Value::String(crate::PayloadKey::Dynamic(s)))
            .unwrap();
        h.object().unwrap();
        let before = h.reuse_stats();
        assert!(h.collect_with_work(&[], 0).is_err());
        assert_eq!(before, h.reuse_stats());
        h.collect(&[d]).unwrap();
        assert!(h.get(s).is_some());
        h.collect(&[]).unwrap();
        assert!(h.get(s).is_none());
        let after = h.reuse_stats();
        assert!(after.idle > 0);
        assert!(
            h.set_reuse(ReusePolicy {
                budget: 1,
                ..policy()
            })
            .is_err()
        );
        assert_eq!(after, h.reuse_stats());
        h.with_text_spares(|_, take| {
            assert!(take(65).is_none());
            let v = take(64).unwrap();
            assert!(v.is_empty());
            assert_eq!(v.capacity(), 64);
        });
        let next = h.dense_with_slots(4).unwrap();
        assert!(h.dense_get(d, 0).is_err());
        assert_eq!(h.dense_get(next, 0).unwrap(), Value::Undefined);
        h.object().unwrap();
        let st = h.reuse_stats();
        assert_eq!(st.text.hits, 1);
        assert_eq!(st.dense.hits, 1);
        assert_eq!(
            st.objects.hits,
            u64::from(!cfg!(feature = "disable-object-pool"))
        );
        assert_eq!(st.idle, 0);
        h.trim_reuse();
        assert_eq!(h.reuse_stats(), ReuseStats::default());
        assert!(h.dense_get(next, 0).is_ok());
    }
    #[test]
    fn array_flags_edges_and_failures() {
        let mut h = Heap::new(1 << 20);
        h.set_reuse(policy()).unwrap();
        let a = h.array().unwrap();
        let child = h.object().unwrap();
        assert!(h.append_element(a, Value::Object(child)).unwrap());
        h.prevent_extensions(a).unwrap();
        h.collect(&[]).unwrap();
        assert!(h.check(child).is_err());
        let b = h.array().unwrap();
        assert_eq!(h.length(b).unwrap().unwrap().value, 0);
        assert!(h.append_element(b, Value::Undefined).unwrap());
        assert_eq!(h.reuse_stats().arrays.hits, 1);
        h.dense_with_slots(3).unwrap();
        h.collect(&[b]).unwrap();
        while h.free != crate::arena::NONE {
            h.dense_buffer().unwrap();
        }
        let live = h.used();
        h.fail_at = Some(0);
        assert!(h.dense_with_slots(3).is_err());
        assert_eq!(h.used(), live);
        assert_eq!(h.length(b).unwrap().unwrap().value, 1);
        assert!(h.reuse_stats().peak <= policy().budget);
    }
    #[test]
    fn pages_reuse_multiple_values_and_rebuild_after_release() {
        let mut h = Heap::new(1 << 20);
        h.set_reuse(policy()).unwrap();
        for _ in 0..3 {
            for _ in 0..32 {
                let key = h.dense_with_slots(3).unwrap();
                h.dense_store(key, 0, Value::Number(7.)).unwrap();
            }
            h.collect(&[]).unwrap();
            let st = h.reuse_stats();
            for _ in 0..16 {
                h.dense_with_slots(3).unwrap();
            }
            assert_eq!(h.reuse_stats().dense.hits - st.dense.hits, 16);
            h.release_idle();
            assert!(h.reuse_stats().metadata < st.metadata);
            assert_eq!(h.reuse_stats().idle, 0);
            h.collect(&[]).unwrap();
        }
    }
    #[test]
    fn bounded_under_pressure() {
        for first in [true, false] {
            exercise_pressure(first);
        }
    }
    fn exercise_pressure(first: bool) {
        let mut h = Heap::new(1 << 20);
        h.set_reuse(policy()).unwrap();
        // Seed a small dense bin before larger text returns saturate the cap.
        if first {
            h.dense_with_slots(1).unwrap();
        }
        h.collect(&[]).unwrap();
        for _ in 0..8 {
            for n in [
                16, 32, 64, 128, 256, 512, 1024, 2048, 4096, 8192, 16384, 32768,
            ] {
                h.insert(alloc::vec![0;n]).unwrap();
            }
            let d = h.dense_buffer().unwrap();
            for i in 0..256 {
                h.dense_store(d, i, Value::Number(i as f64)).unwrap();
            }
            for _ in 0..2 {
                h.call_snapshot(&[Value::Undefined; 12])
                    .unwrap()
                    .finish(&mut h);
            }
            h.collect(&[]).unwrap();
            let st = h.reuse_stats();
            assert!(st.peak <= policy().budget);
            assert!(st.idle + st.metadata <= st.peak);
            assert!(st.text.dropped > 0);
        }
        if first {
            assert!(h.reuse_stats().dense.hits > 0);
        }
        assert!(h.reuse_stats().snapshots.hits > 0);
    }
}
