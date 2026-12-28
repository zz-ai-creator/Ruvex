//! Non-moving storage shared by the VM, atom table and rooted graph API.
use super::StorageError;
use alloc::vec::Vec;

pub(super) const NONE: u32 = u32::MAX;
#[cfg(target_has_atomic = "32")]
fn identity() -> Result<u32, StorageError> {
    use core::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(1);
    NEXT.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
        .map_err(|_| StorageError::IdentitySpace)
}

#[cfg(not(target_has_atomic = "32"))]
fn identity() -> Result<u32, StorageError> {
    // Never invent a process-unique identity. Such hosts need an explicit
    // allocator of identities before managed allocation can be enabled.
    Err(StorageError::IdentitySpace)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Handle {
    pub(super) owner: u32,
    pub(super) index: u32,
    pub(super) generation: core::num::NonZeroU32,
}

// Zero never identifies a published generation. Optional edges fit in
// one handle without reserving a live generation or narrowing the index.
const _: () = assert!(size_of::<Option<Handle>>() == size_of::<Handle>());

impl Handle {
    /// A lossy cache selector. Reuse and collisions are expected, so this
    /// must never establish identity or replace a generation check.
    #[inline]
    pub fn cache_hint(self) -> u16 {
        self.index as u16
    }
}

/// Same-heap edge. Restore the owner only from its enclosing record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct LocalHandle {
    index: u32,
    generation: core::num::NonZeroU32,
}
impl From<Handle> for LocalHandle {
    fn from(h: Handle) -> Self {
        Self {
            index: h.index,
            generation: h.generation,
        }
    }
}
impl LocalHandle {
    pub(super) fn handle(self, owner: u32) -> Handle {
        Handle {
            owner,
            index: self.index,
            generation: self.generation,
        }
    }
}
const _: () = assert!(size_of::<Option<LocalHandle>>() == 8);

pub(super) enum Payload {
    Text(Vec<u16>),
    InlineText([u16; 10], u8),
    // Append-only backing store and the longest prefix marked in this trace.
    TextBuffer(Vec<u16>, usize),
    Prefix(Handle, usize),
    Promise(Vec<super::object::Promise>),
    Job(Vec<super::object::Link>),
    Registry(Vec<super::object::Registry>),
    Ordered(Vec<super::object::Ordered>),
    Sequence(Vec<super::sequence::Sequence>),
    Suspension(Vec<super::object::Suspension>),
    Sum(Vec<ruvex_value::ExactSum>),
    Bytes(Vec<ruvex_buffer::Block>),
    View(super::object::Layout),
    Enumeration(Vec<super::object::Enumeration>),
    Integer(Vec<u32>),
    Atom(Vec<u16>),
    Symbol(Option<Handle>),
    Dense(Vec<super::PropertyValue>),
    NumericTail(alloc::boxed::Box<[super::PropertyValue; 8]>, Vec<f64>),
    Record(Vec<Handle>),
    // The variable table is a strong edge. The weak child hint lives
    // in the parent slot of the binding slice.
    Environment(Vec<super::environment::Binding>, Option<Handle>),
    ScopeHeader(super::environment::Binding),
    Shared(Option<super::PropertyValue>),
    Object(super::object::Object),
    Private(Vec<super::private::Slot>),
    Ephemerons(Vec<(Handle, Handle)>),
}

impl Payload {
    fn cost(&self) -> Result<usize, StorageError> {
        let payload = match self {
            Self::Text(t) => size_of_val(t.as_slice()),
            Self::InlineText(_, len) => usize::from(*len) * size_of::<u16>(),
            Self::TextBuffer(t, _) => t.capacity() * size_of::<u16>(),
            Self::Prefix(..) => 0,
            Self::Suspension(state) => state[0].bytes(),
            Self::Promise(state) => size_of_val(state.as_slice()),
            Self::Registry(state) => state[0].bytes(),
            Self::Job(state) => size_of_val(state.as_slice()),
            Self::Ordered(state) => state[0].bytes(),
            Self::Sequence(state) => state[0].bytes()?,
            Self::Bytes(state) => size_of_val(state.as_slice())
                .checked_add(state[0].reserved())
                .ok_or(StorageError::Limit)?,
            Self::View(_) => 0,
            Self::Sum(state) => size_of_val(state.as_slice()),
            Self::Enumeration(state) => state[0].bytes(),
            Self::Integer(t) => size_of_val(t.as_slice()),
            Self::Atom(t) => size_of_val(t.as_slice())
                .checked_add(size_of::<Handle>())
                .ok_or(StorageError::Limit)?,
            Self::Symbol(_) | Self::Shared(_) => 0,
            Self::Object(o) => o.bytes(),
            Self::Private(v) => size_of_val(v.as_slice()),
            Self::ScopeHeader(header) => size_of_val(header),
            Self::Environment(values, ..) => size_of_val(values.as_slice()),
            Self::Dense(values) => size_of_val(values.as_slice()),
            // Retain the full slot charge so promotion never needs more quota.
            Self::NumericTail(prefix, numbers) => (prefix.len() + numbers.len())
                .checked_mul(size_of::<super::PropertyValue>())
                .ok_or(StorageError::Limit)?,
            Self::Record(fields) => size_of_val(fields.as_slice()),
            Self::Ephemerons(pairs) => size_of_val(pairs.as_slice()),
        };
        size_of::<Entry>()
            .checked_add(payload)
            .ok_or(StorageError::Limit)
    }
}

pub(super) struct Entry {
    pub(super) payload: Option<Payload>,
    pub(super) generation: core::num::NonZeroU32,
    pub(super) roots: u32,
    pub(super) marked: bool,
    pub(super) kept_next: u32,
    // Gray stack or pending weak successor during tracing, free list when vacant.
    pub(super) link: u32,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct HeapStats {
    pub live_bytes: usize,
    pub peak_bytes: usize,
    pub requested_bytes: u64,
    pub allocations: u64,
    #[cfg(feature = "snapshot-profile")]
    pub snapshot_growths: u64,
    pub live_entries: usize,
    pub collections: u64,
    pub reclaimed: u64,
    pub reclaimed_bytes: u64,
    pub mark_visits: u64,
    pub weak_passes: u64,
}

impl HeapStats {
    fn preflight(&mut self, limit: usize, bytes: usize) -> Result<(), StorageError> {
        self.requested_bytes = self.requested_bytes.saturating_add(bytes as u64);
        if bytes > limit - self.live_bytes {
            Err(StorageError::Limit)
        } else {
            Ok(())
        }
    }
}

pub struct Heap {
    pub(super) pool: Vec<crate::reuse::Pool>,
    pub(super) waiters: Vec<crate::waiters::Waiter>,
    pub(super) requests: Vec<crate::requests::Entry>,
    pub(super) free_request: Option<u8>,
    pub(super) active_requests: u16,
    pub(super) jobs: super::object::Queue,
    pub(super) regexp_statics: crate::RegExpStatics,
    pub(super) realm: Option<super::Realm>,
    pub(super) scalar_prototypes: [Option<Handle>; 4],
    pub(super) symbol_constructor: Option<Handle>,
    pub(super) proxy_allocated: bool,
    pub(super) random_calls: u64,
    pub(super) current_realm: u16,
    pub(super) parked: [Option<Handle>; 2],
    pub(super) suspended: Vec<super::realms::RealmState>,
    pub(super) entries: Vec<Entry>,
    pub(super) objects: usize,
    pub(super) recycled: Vec<super::object::Object>,
    pub(super) call_storage: Vec<super::PropertyValue>,
    pub(super) atoms: Vec<Handle>,
    pub(super) owner: u32,
    pub(super) free: u32,
    pub(super) kept: u32,
    pub(super) stats: HeapStats,
    pub(super) limit: usize,
    pub(super) interval: usize,
    pub(super) threshold: usize,
    pub(super) byte_interval: usize,
    pub(super) byte_threshold: usize,
    #[cfg(test)]
    pub(super) fail_at: Option<usize>,
}

impl Heap {
    #[inline]
    pub fn new(limit: usize) -> Self {
        Self {
            pool: Vec::new(),
            waiters: Vec::new(),
            requests: Vec::new(),
            free_request: None,
            active_requests: 0,
            jobs: Default::default(),
            entries: Vec::new(),
            realm: None,
            regexp_statics: Default::default(),
            scalar_prototypes: [None; 4],
            symbol_constructor: None,
            proxy_allocated: false,
            random_calls: 0,
            current_realm: 0,
            parked: [None; 2],
            suspended: Vec::new(),
            objects: 0,
            recycled: Vec::new(),
            call_storage: Vec::new(),
            atoms: Vec::new(),
            owner: 0,
            free: NONE,
            kept: NONE,
            stats: HeapStats::default(),
            limit,
            interval: usize::MAX,
            threshold: usize::MAX,
            byte_interval: usize::MAX,
            byte_threshold: usize::MAX,
            #[cfg(test)]
            fail_at: None,
        }
    }
    pub fn set_collection_interval(&mut self, interval: Option<core::num::NonZeroU32>) {
        self.interval = interval.map_or(usize::MAX, |n| n.get() as usize);
        self.threshold = self.stats.live_entries.saturating_add(self.interval);
    }
    /// Request a trace after this much net growth in live payload charges.
    pub fn set_collection_growth(&mut self, bytes: Option<core::num::NonZeroUsize>) {
        self.adaptive_growth(false);
        self.byte_interval = bytes.map_or(usize::MAX, core::num::NonZeroUsize::get);
        self.byte_threshold = self.stats.live_bytes.saturating_add(self.byte_interval);
    }
    #[inline]
    pub fn collection_due(&self) -> bool {
        self.stats.live_entries >= self.threshold || self.stats.live_bytes >= self.byte_threshold
    }

    /// Flat magnitudes contain no managed references. The sign is part of
    /// the value, so negation need not allocate or mutate shared limbs.
    pub fn insert_integer(&mut self, words: Vec<u32>) -> Result<Handle, StorageError> {
        if words.last() == Some(&0) {
            return Err(StorageError::Kind);
        }
        self.publish(Payload::Integer(words), false)
    }
    pub fn integer(&self, h: Handle) -> Option<&[u32]> {
        match self.lookup(h)? {
            Payload::Integer(words) => Some(words),
            _ => None,
        }
    }
    /// One stream per installed realm, independent of subsequent allocations.
    /// There is no ambient source of system entropy in the portable core.
    pub fn random_position(&mut self) -> Result<(u32, u64), StorageError> {
        if self.realm.is_none() {
            return Err(StorageError::Kind);
        }
        self.random_calls = self.random_calls.wrapping_add(1);
        Ok((
            self.owner ^ u32::from(self.current_realm).wrapping_mul(0x9e37_79b9),
            self.random_calls,
        ))
    }
    pub fn used(&self) -> usize {
        self.stats.live_bytes
    }
    /// A single reservation can never exceed the entire configured heap.
    /// This bound is independent of live data and collection timing.
    pub fn byte_block_limit(&self) -> usize {
        self.limit.min(isize::MAX as usize)
    }
    pub fn available(&self) -> usize {
        self.limit - self.used()
    }
    pub fn stats(&self) -> HeapStats {
        self.stats
    }
    pub fn allocated_slots(&self) -> usize {
        self.entries.len()
    }
    pub fn atom_count(&self) -> usize {
        self.atoms.len()
    }
    #[inline]
    pub(super) fn check(&self, handle: Handle) -> Result<usize, StorageError> {
        let index = handle.index as usize;
        if handle.owner != self.owner
            || !self
                .entries
                .get(index)
                .is_some_and(|e| e.generation == handle.generation && e.payload.is_some())
        {
            return Err(StorageError::InvalidHandle);
        }
        Ok(index)
    }
    #[inline]
    pub(super) fn lookup(&self, h: Handle) -> Option<&Payload> {
        self.entries[self.check(h).ok()?].payload.as_ref()
    }
    pub(super) fn preflight(&mut self, bytes: usize) -> Result<(), StorageError> {
        self.stats.preflight(self.limit, bytes)
    }
    pub(super) fn charge(&mut self, bytes: usize) {
        self.stats.live_bytes += bytes;
        self.stats.peak_bytes = self.stats.peak_bytes.max(self.stats.live_bytes);
    }
    pub(super) fn reservation(&mut self) -> Result<(), StorageError> {
        #[cfg(test)]
        Self::check_reservation(&mut self.fail_at)?;
        Ok(())
    }
    /// Split the allocation check from a mutable payload borrow. The
    /// callback cannot access entries or trigger a collection.
    #[inline]
    pub(super) fn entry_with_budget(
        &mut self,
        index: usize,
    ) -> (
        &mut Entry,
        impl FnOnce(usize) -> Result<(), StorageError> + '_,
    ) {
        let (entries, reserve) = self.entries_with_budget();
        (&mut entries[index], reserve)
    }
    #[inline]
    pub(super) fn entries_with_budget(
        &mut self,
    ) -> (
        &mut [Entry],
        impl FnOnce(usize) -> Result<(), StorageError> + '_,
    ) {
        let (entries, _, admit) = self.entries_with_reuse();
        (entries, admit)
    }
    #[inline]
    pub(super) fn entries_with_reuse(
        &mut self,
    ) -> (
        &mut [Entry],
        Option<&mut crate::reuse::Pool>,
        impl FnOnce(usize) -> Result<(), StorageError> + '_,
    ) {
        let stats = &mut self.stats;
        let limit = self.limit;
        #[cfg(test)]
        let fail_at = &mut self.fail_at;
        (&mut self.entries[..], self.pool.first_mut(), move |bytes| {
            stats.preflight(limit, bytes)?;
            #[cfg(test)]
            Self::check_reservation(fail_at)?;
            Ok(())
        })
    }
    #[cfg(test)]
    fn check_reservation(fail_at: &mut Option<usize>) -> Result<(), StorageError> {
        if let Some(count) = fail_at.as_mut() {
            if *count == 0 {
                return Err(StorageError::Allocation);
            }
            *count -= 1;
        }
        Ok(())
    }
    pub(super) fn publish(&mut self, payload: Payload, root: bool) -> Result<Handle, StorageError> {
        let bytes = payload.cost()?;
        self.preflight(bytes)?;
        if self.owner == 0 {
            self.owner = identity()?;
        }
        let index = if self.free == NONE {
            let i = u32::try_from(self.entries.len()).map_err(|_| StorageError::IdentitySpace)?;
            if i == NONE {
                return Err(StorageError::IdentitySpace);
            }
            self.reservation()?;
            self.entries
                .try_reserve(1)
                .map_err(|_| StorageError::Allocation)?;
            self.entries.push(Entry {
                payload: None,
                generation: core::num::NonZeroU32::MIN,
                roots: 0,
                marked: false,
                kept_next: NONE,
                link: NONE,
            });
            i
        } else {
            let i = self.free;
            self.free = self.entries[i as usize].link;
            i
        };
        let slot = &mut self.entries[index as usize];
        debug_assert!(slot.payload.is_none() && !slot.marked && slot.roots == 0);
        slot.link = NONE;
        slot.roots = u32::from(root);
        self.objects += usize::from(matches!(
            payload,
            Payload::Object(_)
                | Payload::Environment(..)
                | Payload::ScopeHeader(_)
                | Payload::Symbol(_)
        ));
        slot.payload = Some(payload);
        let h = Handle {
            owner: self.owner,
            index,
            generation: slot.generation,
        };
        self.charge(bytes);
        self.stats.allocations = self.stats.allocations.saturating_add(1);
        self.stats.live_entries += 1;
        Ok(h)
    }

    pub(super) fn reclaim(&mut self, index: usize) -> Option<Payload> {
        let entry = &mut self.entries[index];
        let payload = entry.payload.take()?;
        let bytes = payload.cost().expect("published charge");
        debug_assert_eq!(entry.roots, 0);
        if let Some(next) = entry.generation.checked_add(1) {
            entry.generation = next;
            entry.link = self.free;
            self.free = index as u32;
        } else {
            entry.link = NONE; // Retire exhausted slots.
        }
        self.objects -= usize::from(matches!(
            payload,
            Payload::Object(_)
                | Payload::Environment(..)
                | Payload::ScopeHeader(_)
                | Payload::Symbol(_)
        ));
        self.stats.live_bytes -= bytes;
        self.stats.live_entries -= 1;
        self.stats.reclaimed = self.stats.reclaimed.saturating_add(1);
        self.stats.reclaimed_bytes = self.stats.reclaimed_bytes.saturating_add(bytes as u64);
        Some(payload)
    }
}

#[cfg(target_pointer_width = "64")]
#[test]
fn view_metadata_fits_the_existing_entry() {
    assert!(size_of::<super::object::Layout>() <= 32);
    assert!(size_of::<Payload>() <= 40);
    assert!(size_of::<Entry>() <= 64);
}
