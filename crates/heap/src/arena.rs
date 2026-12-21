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
    pub(super) generation: u32,
}

pub(super) enum Payload {
    Text(Vec<u16>),
    Promise(Vec<super::object::Promise>),
    Job(Vec<super::object::Link>),
    Ordered(Vec<super::object::Ordered>),
    Sequence(Vec<super::sequence::Sequence>),
    Suspension(Vec<super::object::Suspension>),
    Sum(Vec<ruvex_value::ExactSum>),
    Bytes(Vec<ruvex_buffer::Block>),
    View(Vec<super::object::Layout>),
    Enumeration(Vec<super::object::Enumeration>),
    Integer(Vec<u32>),
    Atom(Vec<u16>),
    Symbol(Option<Handle>),
    Record(Vec<Handle>),
    // The optional child is a weak hint. The variable table is a strong edge.
    Environment(
        Vec<super::environment::Binding>,
        Option<super::environment::WeakChild>,
        Option<Handle>,
    ),
    Shared(Option<super::PropertyValue>),
    Object(super::object::Object),
    Private(Vec<super::private::Slot>),
    Ephemerons(Vec<(Handle, Handle)>),
}

impl Payload {
    fn cost(&self) -> Result<usize, StorageError> {
        let payload = match self {
            Self::Text(t) => size_of_val(t.as_slice()),
            Self::Suspension(state) => state[0].bytes(),
            Self::Promise(state) => size_of_val(state.as_slice()),
            Self::Job(state) => size_of_val(state.as_slice()),
            Self::Ordered(state) => state[0].bytes(),
            Self::Sequence(state) => state[0].bytes()?,
            Self::Bytes(state) => size_of_val(state.as_slice())
                .checked_add(state[0].reserved())
                .ok_or(StorageError::Limit)?,
            Self::View(state) => size_of_val(state.as_slice()),
            Self::Sum(state) => size_of_val(state.as_slice()),
            Self::Enumeration(state) => state[0].bytes(),
            Self::Integer(t) => size_of_val(t.as_slice()),
            Self::Atom(t) => size_of_val(t.as_slice())
                .checked_add(size_of::<Handle>())
                .ok_or(StorageError::Limit)?,
            Self::Symbol(_) | Self::Shared(_) => 0,
            Self::Object(o) => o.bytes(),
            Self::Private(v) => size_of_val(v.as_slice()),
            Self::Environment(values, ..) => size_of_val(values.as_slice()),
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
    pub(super) generation: u32,
    pub(super) roots: u32,
    pub(super) marked: bool,
    // Gray stack or pending weak successor during tracing, free list when vacant.
    pub(super) link: u32,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct HeapStats {
    pub live_bytes: usize,
    pub peak_bytes: usize,
    pub requested_bytes: u64,
    pub allocations: u64,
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
    pub(super) jobs: super::object::Queue,
    pub(super) regexp_statics: crate::RegExpStatics,
    pub(super) realm: Option<super::Realm>,
    pub(super) scalar_prototypes: [Option<Handle>; 4],
    pub(super) symbol_constructor: Option<Handle>,
    pub(super) proxy_allocated: bool,
    random_calls: u64,
    pub(super) entries: Vec<Entry>,
    pub(super) objects: usize,
    pub(super) atoms: Vec<Handle>,
    pub(super) owner: u32,
    pub(super) free: u32,
    pub(super) stats: HeapStats,
    pub(super) limit: usize,
    pub(super) interval: usize,
    pub(super) threshold: usize,
    #[cfg(test)]
    pub(super) fail_at: Option<usize>,
}

impl Heap {
    #[inline]
    pub fn new(limit: usize) -> Self {
        Self {
            jobs: Default::default(),
            entries: Vec::new(),
            realm: None,
            regexp_statics: Default::default(),
            scalar_prototypes: [None; 4],
            symbol_constructor: None,
            proxy_allocated: false,
            random_calls: 0,
            objects: 0,
            atoms: Vec::new(),
            owner: 0,
            free: NONE,
            stats: HeapStats::default(),
            limit,
            interval: usize::MAX,
            threshold: usize::MAX,
            #[cfg(test)]
            fail_at: None,
        }
    }
    pub fn set_collection_interval(&mut self, interval: Option<core::num::NonZeroU32>) {
        self.interval = interval.map_or(usize::MAX, |n| n.get() as usize);
        self.threshold = self.stats.live_entries.saturating_add(self.interval);
    }
    #[inline]
    pub fn collection_due(&self) -> bool {
        self.stats.live_entries >= self.threshold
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
        Ok((self.owner, self.random_calls))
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
    pub(super) fn entry_with_budget(
        &mut self,
        index: usize,
    ) -> (
        &mut Entry,
        impl FnOnce(usize) -> Result<(), StorageError> + '_,
    ) {
        let stats = &mut self.stats;
        let limit = self.limit;
        #[cfg(test)]
        let fail_at = &mut self.fail_at;
        (&mut self.entries[index], move |bytes| {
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
                generation: 1,
                roots: 0,
                marked: false,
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
            Payload::Object(_) | Payload::Environment(..) | Payload::Symbol(_)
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
            Payload::Object(_) | Payload::Environment(..) | Payload::Symbol(_)
        ));
        self.stats.live_bytes -= bytes;
        self.stats.live_entries -= 1;
        self.stats.reclaimed = self.stats.reclaimed.saturating_add(1);
        self.stats.reclaimed_bytes = self.stats.reclaimed_bytes.saturating_add(bytes as u64);
        Some(payload)
    }
}
