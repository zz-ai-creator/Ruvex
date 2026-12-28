//! Compact identities for a single bounded domain. No process addresses in keys.
#[cfg(not(target_has_atomic = "ptr"))]
use alloc::rc::Rc as Shared;
#[cfg(target_has_atomic = "ptr")]
use alloc::sync::Arc as Shared;
use core::{
    marker::PhantomData,
    num::{NonZeroU16, NonZeroU64},
};
pub use ruvex_memory::Error;
use ruvex_memory::StdVec;
const BITS: u32 = 20;
pub const SLOTS: u32 = 1 << BITS;
pub const OWNERS: u16 = 4095;
const END: u32 = u32::MAX;
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub(crate) struct Key(NonZeroU64);
impl Key {
    #[inline(always)]
    fn make(i: u32, id: u32) -> Self {
        debug_assert!(i < SLOTS && id >> 16 != 0 && id >> 16 <= OWNERS as u32 && id as u16 != 0);
        Self(NonZeroU64::new((u64::from(id) << BITS) | u64::from(i)).unwrap())
    }
    #[inline(always)]
    pub(crate) fn from_payload(v: u64) -> Option<Self> {
        if v >> 48 != 0 || v >> 36 == 0 || (v >> 20) as u16 == 0 {
            return None;
        }
        Some(Self(NonZeroU64::new(v)?))
    }
    #[inline(always)]
    pub(crate) fn bits(self) -> u64 {
        self.0.get()
    }
    #[inline(always)]
    fn index(self) -> usize {
        (self.bits() as u32 & (SLOTS - 1)) as usize
    }
    #[inline(always)]
    fn stamp(self) -> u32 {
        (self.bits() >> BITS) as u32
    }
}
const _: () = assert!(size_of::<Option<Key>>() == 8);
// Vacant rows keep a next-free link instead of a default-constructed T.
// Each link describes its successor, including the new generation. A
// retired row is never inserted on the free list.
// The nonzero full identity doubles as the liveness check. No extra
// generation table, raw pointer, or default value for a vacant row.
enum Row<T> {
    Live { key: Key, data: T },
    Vacant { next: Option<Key> },
}
impl<T> Row<T> {
    #[inline(always)]
    fn checked(&self, expected: Key) -> Option<&T> {
        match self {
            Self::Live { key, data } if *key == expected => Some(data),
            _ => None,
        }
    }
}
struct Arena<T> {
    entries: StdVec<Row<T>>,
    owner: u32,
    limit: u32,
    free: Option<Key>,
    retired: u32,
    live: u32,
}
impl<T> Arena<T> {
    fn new(owner: NonZeroU16, limit: u32) -> Result<Self, Error> {
        if owner.get() > OWNERS || limit > SLOTS {
            return Err(Error::Limit);
        }
        Ok(Self {
            entries: StdVec::new(),
            owner: u32::from(owner.get()) << 16,
            limit,
            free: None,
            retired: 0,
            live: 0,
        })
    }
    #[cold]
    #[inline(never)]
    fn grow(&mut self, floor: usize) -> Result<(), Error> {
        let n = self.entries.len();
        let target = ruvex_memory::next_capacity(n, floor.max(1), self.limit as usize);
        if target <= n {
            return Err(Error::Limit);
        }
        self.entries
            .try_reserve_exact(target - n)
            .map_err(|_| Error::Allocation)
    }
    #[inline]
    fn insert(&mut self, value: T, floor: usize) -> Result<Key, (Error, T)> {
        let key = if let Some(key) = self.free {
            let r = &mut self.entries[key.index()];
            let Row::Vacant { next } = *r else {
                unreachable!()
            };
            self.free = next;
            *r = Row::Live { key, data: value };
            key
        } else {
            let n = self.entries.len();
            if n == self.limit as usize {
                return Err((Error::Limit, value));
            }
            if n == self.entries.capacity()
                && let Err(e) = self.grow(floor)
            {
                return Err((e, value));
            }
            let stamp = self.owner | 1;
            let key = Key::make(n as u32, stamp);
            self.entries.push_reserved(Row::Live { key, data: value });
            key
        };
        self.live += 1;
        Ok(key)
    }
    #[inline(always)]
    fn get(&self, k: Key) -> Option<&T> {
        self.entries.get(k.index())?.checked(k)
    }
    #[inline(always)]
    fn get_mut(&mut self, k: Key) -> Option<&mut T> {
        match self.entries.get_mut(k.index())? {
            Row::Live { key, data } if *key == k => Some(data),
            _ => None,
        }
    }
    #[inline]
    fn remove(&mut self, k: Key) -> Option<T> {
        let i = k.index();
        let r = self.entries.get_mut(i)?;
        r.checked(k)?;
        let old = core::mem::replace(r, Row::Vacant { next: self.free });
        if k.stamp() as u16 != u16::MAX {
            // The checked generation cannot carry into the owner field.
            self.free = Some(Key(NonZeroU64::new(k.bits() + (1 << BITS)).unwrap()));
        } else {
            self.retired += 1;
        }
        self.live -= 1;
        match old {
            Row::Live { data, .. } => Some(data),
            _ => unreachable!(),
        }
    }
    #[inline]
    fn can_insert(&self) -> bool {
        self.free.is_some() || self.entries.len() < self.limit as usize
    }
    fn retained_bytes(&self) -> usize {
        self.entries.retained_bytes()
    }
}
type Brand<'id> = PhantomData<fn(&'id ()) -> &'id ()>;
/// A local key cannot leave its creating domain.
///
/// ```compile_fail
/// use ruvex_identity::with_domain;
/// use core::num::NonZeroU64;
/// let key=with_domain(NonZeroU64::MIN, |scope| {
///     scope.heap(1).unwrap().insert(7u64).unwrap()
/// });
/// ```
/// A host label is diagnostic only. Each exporting heap has a unique live token.
/// The invariant lifetime prevents a local reference escaping through the return.
pub fn with_domain<R>(id: NonZeroU64, run: impl for<'id> FnOnce(&mut Domain<'id>) -> R) -> R {
    run(&mut Domain {
        id,
        issued: 0,
        brand: PhantomData,
    })
}
pub struct Domain<'id> {
    id: NonZeroU64,
    issued: u16,
    brand: Brand<'id>,
}
impl<'id> Domain<'id> {
    /// Owners are never reissued within a domain. Check before creating
    /// several heaps together to avoid consuming the last usable owners.
    pub fn remaining_owners(&self) -> usize {
        usize::from(OWNERS - self.issued)
    }
    /// Reserve a unique owner number for a non-heap store.
    pub fn issue(&mut self) -> Result<NonZeroU16, Error> {
        if self.issued >= OWNERS {
            return Err(Error::Limit);
        }
        self.issued += 1;
        Ok(NonZeroU16::new(self.issued).unwrap())
    }
    pub fn heap<T>(&mut self, slots: u32) -> Result<Heap<'id, T>, Error> {
        if slots > SLOTS {
            return Err(Error::Limit);
        }
        Ok(Heap {
            arena: Arena::new(self.issue()?, slots)?,
            id: self.id,
            exports: None,
            brand: PhantomData,
        })
    }
}
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Local<'id>(pub(crate) Key, Brand<'id>);
impl<'id> Local<'id> {
    #[inline(always)]
    /// Stable domain-local hash input. No public inverse exists.
    pub fn payload(self) -> u64 {
        self.0.bits()
    }
    #[inline(always)]
    pub(crate) fn recover(v: u64) -> Option<Self> {
        Some(Self(Key::from_payload(v)?, PhantomData))
    }
}
/// Opaque and process-local. The provenance token outlives the heap if
/// tickets remain, but never keeps any row or its contents alive.
#[derive(Clone, Debug)]
pub struct Ticket {
    token: Shared<NonZeroU64>,
    key: Key,
}
impl Ticket {
    pub fn label(&self) -> NonZeroU64 {
        *self.token
    }
}
impl PartialEq for Ticket {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key && Shared::ptr_eq(&self.token, &other.token)
    }
}
impl Eq for Ticket {}
pub struct Heap<'id, T> {
    arena: Arena<T>,
    exports: Option<Shared<NonZeroU64>>,
    id: NonZeroU64,
    brand: Brand<'id>,
}
impl<'id, T> Heap<'id, T> {
    // Match all bits against the stored identity, including any nonlocal tag.
    #[inline(always)]
    pub(crate) fn read_payload(&self, bits: u64) -> Option<&T> {
        match self
            .arena
            .entries
            .get((bits as u32 & (SLOTS - 1)) as usize)?
        {
            Row::Live { key, data } if key.bits() == bits => Some(data),
            _ => None,
        }
    }
    #[inline]
    pub fn insert(&mut self, value: T) -> Result<Local<'id>, Error> {
        self.try_insert(value).map_err(|(err, _)| err)
    }
    #[inline(always)]
    pub fn get(&self, k: Local<'id>) -> Option<&T> {
        self.arena.get(k.0)
    }
    #[inline(always)]
    pub fn get_mut(&mut self, k: Local<'id>) -> Option<&mut T> {
        self.arena.get_mut(k.0)
    }
    #[inline]
    pub fn remove(&mut self, k: Local<'id>) -> Option<T> {
        self.arena.remove(k.0)
    }
    /// Reuse an occupied row without allowing its old identity to alias
    /// the replacement. Invalid keys and exhausted generations do not mutate it.
    #[inline]
    pub fn renew(&mut self, k: Local<'id>, replacement: T) -> Result<Local<'id>, Error> {
        let stamp = k.0.stamp();
        let row = self
            .arena
            .entries
            .get_mut(k.0.index())
            .ok_or(Error::Invalid)?;
        row.checked(k.0).ok_or(Error::Invalid)?;
        if stamp as u16 == u16::MAX {
            return Err(Error::Limit);
        }
        let new = stamp + 1;
        let old = core::mem::replace(
            row,
            Row::Live {
                key: Key::make(k.0.index() as u32, new),
                data: replacement,
            },
        );
        drop(old);
        Ok(Local(Key::make(k.0.index() as u32, new), PhantomData))
    }
    /// Return ownership to the caller on failure, so it can release any
    /// independent reservations associated with the rejected payload.
    pub fn try_insert(&mut self, value: T) -> Result<Local<'id>, (Error, T)> {
        self.try_insert_with_floor(value, 4)
    }

    /// Prefer a minimum reservation on growth only. Slot identity and the
    /// configured limit are independent of the physical reservation.
    #[inline]
    pub fn try_insert_with_floor(
        &mut self,
        value: T,
        floor: usize,
    ) -> Result<Local<'id>, (Error, T)> {
        self.arena
            .insert(value, floor)
            .map(|k| Local(k, PhantomData))
    }
    pub fn len(&self) -> usize {
        self.arena.live as usize
    }
    pub fn is_empty(&self) -> bool {
        self.arena.live == 0
    }
    pub fn capacity(&self) -> usize {
        self.arena.entries.capacity()
    }
    pub fn limit(&self) -> usize {
        self.arena.limit as usize
    }
    pub const fn row_bytes() -> usize {
        size_of::<Row<T>>()
    }
    /// Validate a finite group once. Repeated keys may be borrowed immutably.
    /// A borrow prevents growth, removal and renewal until the last use.
    ///
    /// ```compile_fail
    /// use ruvex_identity::with_domain;
    /// with_domain(core::num::NonZeroU64::MIN,|scope|{
    ///     let mut h=scope.heap(2).unwrap();
    ///     let k=h.insert(1).unwrap();
    ///     let [s]=h.get_many([k]).unwrap();
    ///     h.remove(k);
    ///     assert_eq!(*s,1);
    /// });
    /// ```
    #[inline]
    pub fn get_many<const N: usize>(&self, keys: [Local<'id>; N]) -> Option<[&T; N]> {
        let values = keys.map(|k| self.get(k));
        if values.iter().any(Option::is_none) {
            return None;
        }
        Some(values.map(Option::unwrap))
    }
    /// Iterate all live entries without a temporary key list.
    pub fn iter(&self) -> impl Iterator<Item = (Local<'id>, &T)> {
        self.arena.entries.iter().filter_map(|r| match r {
            Row::Live { key, data } => Some((Local(*key, PhantomData), data)),
            Row::Vacant { .. } => None,
        })
    }
    /// Sweep without allocating a list of slots. Every rejected identity
    /// expires before its payload is dropped.
    pub fn retain(&mut self, mut keep: impl FnMut(Local<'id>, &T) -> bool) {
        self.retain_mut(|id, value| keep(id, value));
    }
    /// As retain, permitting updates to metadata while sweeping.
    pub fn retain_mut(&mut self, mut keep: impl FnMut(Local<'id>, &mut T) -> bool) {
        for i in 0..self.arena.entries.len() {
            let Row::Live { key, ref mut data } = self.arena.entries[i] else {
                continue;
            };
            let key = Local(key, PhantomData);
            if !keep(key, data) {
                drop(self.remove(key));
            }
        }
    }
    /// An empty heap can recover retired slots by taking a fresh owner.
    /// No old key or host ticket is valid afterwards. The domain never
    /// reissues an owner, even when multiple heaps have the same label.
    pub fn rekey_empty(&mut self, d: &mut Domain<'id>) -> Result<(), Error> {
        if !self.is_empty() {
            return Err(Error::Invalid);
        }
        let id = d.issue()?;
        self.arena.entries.clear();
        self.arena.owner = u32::from(id.get()) << 16;
        self.arena.retired = 0;
        self.arena.free = None;
        self.exports = None;
        Ok(())
    }
    // Only for internal tables whose complete set of keys is exclusively
    // borrowed by the caller. Issue before writing any field. The mapping
    // must only be applied to live keys from the old owner, never user input.
    pub(crate) fn rotate_private(
        &mut self,
        domain: &mut Domain<'id>,
    ) -> Result<Option<impl Fn(Local<'id>) -> Local<'id> + use<'id, T>>, Error> {
        if self.retired() == 0
            && !self
                .arena
                .entries
                .iter()
                .any(|r| matches!(r, Row::Live{key,..} if key.stamp() as u16 == u16::MAX))
        {
            return Ok(None);
        }
        let owner = u32::from(domain.issue()?.get()) << 16;
        let old = self.arena.owner;
        self.exports = None;
        self.arena.owner = owner;
        self.arena.free = None;
        self.arena.retired = 0;
        for (i, row) in self.arena.entries.iter_mut().enumerate().rev() {
            let new = Key::make(i as u32, owner | 1);
            match row {
                Row::Live { key, .. } => *key = new,
                Row::Vacant { next } => *next = self.arena.free.replace(new),
            }
        }
        Ok(Some(move |id: Local<'id>| {
            debug_assert_eq!(id.0.stamp() & 0xffff0000, old);
            Local(Key::make(id.0.index() as u32, owner | 1), PhantomData)
        }))
    }

    /// A first export allocates one shared provenance token. No token or
    /// reference count is involved when working exclusively with local keys.
    pub fn export(&mut self, k: Local<'id>) -> Option<Ticket> {
        self.get(k)?;
        Some(Ticket {
            token: self
                .exports
                .get_or_insert_with(|| Shared::new(self.id))
                .clone(),
            key: k.0,
        })
    }
    pub fn import(&self, t: &Ticket) -> Option<Local<'id>> {
        if !Shared::ptr_eq(self.exports.as_ref()?, &t.token) {
            return None;
        }
        self.arena.get(t.key)?;
        Some(Local(t.key, PhantomData))
    }
    pub fn retired(&self) -> u32 {
        self.arena.retired
    }
    pub fn retained_bytes(&self) -> usize {
        self.arena.retained_bytes()
    }
    pub fn can_insert(&self) -> bool {
        self.arena.can_insert()
    }
}
const _: () = assert!(
    size_of::<Local>() == 8 && size_of::<Option<Local>>() == 8 && size_of::<Ticket>() <= 16
);
#[path = "pages.rs"]
mod pages;
pub use pages::Pages;

/// Append-only identities for data with a shared lifetime. A table owns one
/// contiguous interval of keys. Dropping it releases every item together.
/// Use a Heap when entries must be removed individually or exported.
pub struct Table<'d, T> {
    first: u64,
    limit: u32,
    items: StdVec<T>,
    brand: Brand<'d>,
}

impl<'d> Domain<'d> {
    pub fn table<T>(&mut self, limit: u32) -> Result<Table<'d, T>, Error> {
        if limit > SLOTS {
            return Err(Error::Limit);
        }
        let stamp = (u32::from(self.issue()?.get()) << 16) | 1;
        Ok(Table {
            first: Key::make(0, stamp).bits(),
            limit,
            items: StdVec::new(),
            brand: PhantomData,
        })
    }
}

impl<'d, T> Table<'d, T> {
    pub fn insert(&mut self, value: T) -> Result<Local<'d>, Error> {
        let index = self.items.len();
        if index >= self.limit as usize {
            return Err(Error::Limit);
        }
        if index == self.items.capacity() {
            let target = index.saturating_mul(2).max(4).min(self.limit as usize);
            self.items
                .try_reserve_exact(target - index)
                .map_err(|_| Error::Allocation)?;
        }
        self.items.push_reserved(value);
        Ok(Local(
            Key(NonZeroU64::new(self.first + index as u64).unwrap()),
            PhantomData,
        ))
    }
    #[inline]
    pub fn get(&self, id: Local<'d>) -> Option<&T> {
        self.read_payload(id.payload())
    }
    #[inline]
    pub(crate) fn read_payload(&self, bits: u64) -> Option<&T> {
        // A foreign owner, symbol tag or generation lands outside this
        // interval. Never truncate a foreign key on narrow targets.
        let offset = usize::try_from(bits.wrapping_sub(self.first)).ok()?;
        self.items.get(offset)
    }
    pub fn len(&self) -> usize {
        self.items.len()
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    pub fn retained_bytes(&self) -> usize {
        self.items.retained_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;
    #[test]
    fn no_cross_domain_or_cross_heap() {
        let ticket = with_domain(NonZeroU64::MIN, |d| {
            let mut a = d.heap(1).unwrap();
            let mut b = d.heap(1).unwrap();
            let x = a.insert(11u64).unwrap();
            let y = b.insert(12u64).unwrap();
            assert!(a.get(y).is_none());
            assert!(b.remove(x).is_none());
            let e = a.export(x).unwrap();
            assert_eq!(a.import(&e), Some(x));
            assert!(b.import(&e).is_none());
            assert_eq!(a.remove(x), Some(11));
            assert!(a.remove(x).is_none());
            let z = a.insert(0).unwrap();
            assert!(a.get_mut(x).is_none());
            assert!(a.import(&e).is_none());
            assert_ne!(z, x);
            assert_eq!(a.get(z), Some(&0));
            assert_eq!(b.get(y), Some(&12));
            b.export(y).unwrap()
        });
        with_domain(NonZeroU64::new(2).unwrap(), |d| {
            let _other = d.heap::<u64>(1).unwrap();
            let mut a = d.heap(1).unwrap();
            let x = a.insert(12).unwrap();
            assert_eq!(x.0, ticket.key);
            assert!(a.import(&ticket).is_none())
        })
    }
    #[test]
    fn equal_labels_and_reused_local_keys_do_not_revalidate_tickets() {
        let build = || {
            with_domain(NonZeroU64::MIN, |d| {
                let mut a = d.heap(1).unwrap();
                let k = a.insert(5u64).unwrap();
                assert!(a.exports.is_none());
                let ticket = a.export(k).unwrap();
                assert_eq!(a.export(k).unwrap(), ticket);
                assert_eq!(a.import(&ticket.clone()), Some(k));
                ticket
            })
        };
        let old = build();
        with_domain(NonZeroU64::MIN, |d| {
            let mut a = d.heap(1).unwrap();
            let k = a.insert(5u64).unwrap();
            let fresh = a.export(k).unwrap();
            assert_eq!(fresh.label(), old.label());
            assert_eq!(fresh.key, old.key);
            assert_ne!(fresh, old);
            assert_eq!(a.import(&old), None);
            assert_eq!(a.import(&fresh), Some(k));
        })
    }
    #[test]
    fn no_wrap() {
        with_domain(NonZeroU64::MIN, |d| {
            let mut a = d.heap(2).unwrap();
            let first = a.insert(0).unwrap();
            assert_eq!(a.remove(first), Some(0));
            for i in 2..=65535 {
                let k = a.insert(i).unwrap();
                assert_eq!(k.0.stamp() & 65535, i as u32);
                assert!(a.get(first).is_none());
                assert_eq!(a.remove(k), Some(i));
            }
            assert_eq!(a.retired(), 1);
            let y = a.insert(1).unwrap();
            assert_eq!(y.0.index(), 1);
            assert_eq!(a.insert(9), Err(Error::Limit));
            assert_eq!(a.get(y), Some(&1));
        })
    }
    #[test]
    fn limits() {
        assert_eq!(Key::make(SLOTS - 1, 0xfff_ffff).bits(), (1 << 48) - 1);
        for b in [0, 1, 1 << 48, 1 << 36, 1 << 20] {
            assert!(Key::from_payload(b).is_none())
        }
        with_domain(NonZeroU64::MIN, |d| {
            assert!(d.heap::<u32>(SLOTS + 1).is_err());
            for _ in 0..OWNERS {
                let mut a = d.heap(0).unwrap();
                assert_eq!(a.insert(1), Err(Error::Limit));
            }
            assert!(d.heap::<u32>(1).is_err());
        })
    }
    #[test]
    fn model_diff() {
        with_domain(NonZeroU64::MIN, |d| {
            let mut a = d.heap(32).unwrap();
            let mut active = Vec::new();
            let mut stale = Vec::new();
            let mut s = 1337u32;
            for i in 1..=50000 {
                s = s.wrapping_mul(1664525).wrapping_add(1013904223);
                if active.is_empty() || active.len() < 32 && s >> 31 == 0 {
                    active.push((a.insert(i).unwrap(), i));
                } else {
                    let (k, x) = active.swap_remove((s as usize) % active.len());
                    assert_eq!(a.remove(k), Some(x));
                    stale.push(k);
                }
                if !stale.is_empty() {
                    let k = stale[s as usize % stale.len()];
                    assert!(a.get(k).is_none());
                }
                for &(k, x) in &active {
                    assert_eq!(a.get(k), Some(&x))
                }
            }
        })
    }
}
