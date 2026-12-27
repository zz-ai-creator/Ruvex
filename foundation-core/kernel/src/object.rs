//! Bounded own data properties with shared, immutable key layouts.
//!
//! The caller supplies canonical non-index atom and symbol handles and
//! validates them in their respective owners. Index classification,
//! descriptors, prototype lookup and observable conversions are outside
//! this storage layer. Object recipients are always checked here.
mod cells;
pub mod dictionary;
pub mod flexible;

use crate::{
    identity::{Domain, Error, Heap, Local, SLOTS},
    value::{Column, Layout, Scalar},
};
use alloc::vec::Vec;
use core::{
    marker::PhantomData,
    num::{NonZeroU16, NonZeroU64},
};

/// A canonical name and its family in one word. A local handle uses
/// exactly 48 bits. Bit 48 distinguishes a symbol from an atom without
/// changing any owner, generation or position bit. Never a host pointer.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key<'d>(NonZeroU64, PhantomData<Local<'d>>);

const _: () = assert!(size_of::<Key>() == 8 && size_of::<Option<Key>>() == 8);

impl<'d> Key<'d> {
    const SYMBOL: u64 = 1 << 48;

    #[inline]
    pub fn atom(id: Local<'d>) -> Self {
        Self(
            NonZeroU64::new(id.payload()).expect("nonzero local"),
            PhantomData,
        )
    }

    #[inline]
    pub fn symbol(id: Local<'d>) -> Self {
        Self(
            NonZeroU64::new(id.payload() | Self::SYMBOL).unwrap(),
            PhantomData,
        )
    }

    #[inline]
    pub fn is_symbol(self) -> bool {
        self.0.get() & Self::SYMBOL != 0
    }

    /// Recover the original domain-bound handle. Its owner still decides
    /// whether it is live and valid for this name family.
    #[inline]
    pub fn handle(self) -> Local<'d> {
        Local::recover(self.0.get() & (Self::SYMBOL - 1)).expect("key constructed from a local")
    }

    /// Resolve an atom directly in its owner. A full live identity match
    /// checks the generation and owner as well as the position. A symbol
    /// cannot resolve through this method, even with the same local handle.
    #[inline]
    pub fn atom_value<'s, T>(self, atoms: &'s Heap<'d, T>) -> Option<&'s T> {
        // Live local identities occupy only the low 48 bits. Comparing the
        // full name rejects symbols even when their low bits name a live atom.
        atoms.read_payload(self.0.get())
    }

    /// Resolve a name owned by an append-only table. Symbols never resolve.
    #[inline]
    pub fn table_value<'s, T>(self, table: &'s crate::identity::Table<'d, T>) -> Option<&'s T> {
        table.read_payload(self.0.get())
    }

    #[inline]
    pub fn as_scalar(self) -> Scalar<'d> {
        if self.is_symbol() {
            Scalar::Symbol(self.handle())
        } else {
            Scalar::String(self.handle())
        }
    }

    // Order only private indexes. Enumeration follows insertion order.
    #[inline]
    fn order(self) -> u64 {
        self.0.get()
    }

    #[inline(always)]
    fn bucket(self, mask: usize) -> usize {
        // Fibonacci hashing mixes dense positions, strided keys and
        // different generations. Never drop the high identity bits.
        self.start((mask as u64).leading_zeros() as u8)
    }

    #[inline(always)]
    fn start(self, shift: u8) -> usize {
        (self.order().wrapping_mul(0x9e3779b97f4a7c15) >> shift) as usize
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Root<'d> {
    Key(Key<'d>),
    Value(Scalar<'d>),
}

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub objects: u32,
    /// Includes the empty shape. Shapes live for the duration of the store.
    pub shapes: u32,
    /// Total number of key entries across all interned shapes.
    pub shape_keys: u32,
    /// Live data properties across all objects, including undefined values.
    pub properties: u32,
    /// Number of simultaneous conflicting numeric payloads in packed storage.
    pub escapes: u32,
}

/// Opaque layout identity. Different stores have distinct owners even if
/// they contain the same sequence of keys. Shapes are never renumbered.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Shape<'d> {
    owner: NonZeroU16,
    id: u32,
    domain: PhantomData<Local<'d>>,
}

// The immutable prefix owns the length. Only the prefix's slots are live.
// Slot identifiers use the existing small vector footprint. The actual
// values remain in the shared column that owns all numeric escape rows.
#[cfg(target_pointer_width = "64")]
const LOCAL_SLOTS: usize = 4;
#[cfg(not(target_pointer_width = "64"))]
const LOCAL_SLOTS: usize = 2;
enum Slots {
    Inline { ids: [u32; LOCAL_SLOTS] },
    Spilled(Vec<u32>),
}
impl Default for Slots {
    fn default() -> Self {
        Self::Inline {
            ids: [0; LOCAL_SLOTS],
        }
    }
}
impl core::ops::Deref for Slots {
    type Target = [u32];
    #[inline]
    fn deref(&self) -> &Self::Target {
        match self {
            Self::Inline { ids } => ids,
            Self::Spilled(ids) => ids,
        }
    }
}
impl core::ops::DerefMut for Slots {
    #[inline]
    fn deref_mut(&mut self) -> &mut Self::Target {
        match self {
            Self::Inline { ids } => ids,
            Self::Spilled(ids) => ids,
        }
    }
}
impl Slots {
    #[inline]
    fn ensure_one(&mut self, len: usize, limit: u32) -> Result<(), Error> {
        match self {
            Self::Inline { .. } if len < LOCAL_SLOTS => Ok(()),
            Self::Inline { ids, .. } => {
                let mut next = Vec::new();
                reserve(&mut next, (LOCAL_SLOTS * 2).min(limit as usize))?;
                next.extend_from_slice(ids);
                *self = Self::Spilled(next);
                Ok(())
            }
            Self::Spilled(ids) => reserve_one(ids, limit),
        }
    }
    #[inline]
    fn push(&mut self, len: usize, slot: u32) {
        match self {
            Self::Inline { ids } => ids[len] = slot,
            Self::Spilled(ids) => ids.push(slot),
        }
    }
    fn compact_after(&self, pos: usize) -> Result<Option<Self>, Error> {
        let Self::Spilled(ids) = self else {
            return Ok(None);
        };
        let n = ids.len() - 1;
        // Shrink well below the overflow boundary, so a repeated insertion
        // and deletion at that boundary never keeps reallocating.
        if n.saturating_mul(4) >= ids.capacity() {
            return Ok(None);
        }
        if n <= LOCAL_SLOTS {
            let mut local = [0; LOCAL_SLOTS];
            local[..pos].copy_from_slice(&ids[..pos]);
            local[pos..n].copy_from_slice(&ids[pos + 1..]);
            return Ok(Some(Self::Inline { ids: local }));
        }
        let mut next = Vec::new();
        reserve(&mut next, n)?;
        next.extend_from_slice(&ids[..pos]);
        next.extend_from_slice(&ids[pos + 1..]);
        Ok(Some(Self::Spilled(next)))
    }
    fn remove(&mut self, len: usize, pos: usize) {
        match self {
            Self::Inline { ids } => ids.copy_within(pos + 1..len, pos),
            Self::Spilled(ids) => {
                ids.remove(pos);
            }
        }
    }
    fn retained_bytes(&self) -> usize {
        match self {
            Self::Inline { .. } => 0,
            Self::Spilled(ids) => bytes(ids),
        }
    }
}

#[derive(Default)]
struct Record {
    shape: u32,
    // Maps insertion positions in the shape to the shared value column.
    slots: Slots,
}

// Store one-based insertion positions. Zero terminates every probe since
// immutable shapes have no tombstones and every table has a vacant bucket.
// Width depends solely on the number of distinct positions to represent.
// Cache the high-bit shift beside the width tag. It is invariant while
// the bucket count stays fixed, including during appends and deletion repair.
enum Index {
    Byte(Vec<u8>, u8),
    Short(Vec<u16>, u8),
    Word(Vec<u32>, u8),
}

impl Default for Index {
    fn default() -> Self {
        Self::Byte(Vec::new(), 0)
    }
}

impl Index {
    #[inline(always)]
    fn find<'d>(&self, keys: &[Key<'d>], key: Key<'d>) -> Option<usize> {
        if keys.is_empty() {
            return None;
        }
        match self {
            Index::Byte(v, shift) => Index::probe(v, keys, key, *shift),
            Index::Short(v, shift) => Index::probe(v, keys, key, *shift),
            Index::Word(v, shift) => Index::probe(v, keys, key, *shift),
        }
    }

    fn capacity_for(len: usize) -> Result<usize, Error> {
        // At most two thirds full, independent of the range of identities.
        len.checked_add(len.div_ceil(2))
            .and_then(usize::checked_next_power_of_two)
            .ok_or(Error::Limit)
    }

    fn new(keys: &[Key<'_>]) -> Result<Self, Error> {
        if keys.is_empty() {
            return Ok(Self::default());
        }
        let capacity = Self::capacity_for(keys.len())?;
        let shift = ((capacity - 1) as u64).leading_zeros() as u8;
        if keys.len() <= u8::MAX as usize {
            Self::build(keys, capacity).map(|v| Self::Byte(v, shift))
        } else if keys.len() <= u16::MAX as usize {
            Self::build(keys, capacity).map(|v| Self::Short(v, shift))
        } else {
            Self::build(keys, capacity).map(|v| Self::Word(v, shift))
        }
    }

    // Deleting at the tip preserves the hash mask unless the table shrinks.
    // Copy the dense position vector once and repair only the affected
    // cluster. Rebuild on a width or capacity change. The parent table is
    // immutable, including when allocating the child fails.
    fn without(&self, keys: &[Key<'_>], removed: Key<'_>, pos: usize) -> Result<Self, Error> {
        let capacity = Self::capacity_for(keys.len())?;
        match self {
            Self::Byte(v, shift) if v.len() == capacity => {
                Self::erase(v, keys, removed, pos).map(|v| Self::Byte(v, *shift))
            }
            Self::Short(v, shift) if v.len() == capacity && keys.len() > u8::MAX as usize => {
                Self::erase(v, keys, removed, pos).map(|v| Self::Short(v, *shift))
            }
            Self::Word(v, shift) if v.len() == capacity && keys.len() > u16::MAX as usize => {
                Self::erase(v, keys, removed, pos).map(|v| Self::Word(v, *shift))
            }
            _ => Self::new(keys),
        }
    }

    fn erase<T>(
        parent: &[T],
        keys: &[Key<'_>],
        removed: Key<'_>,
        pos: usize,
    ) -> Result<Vec<T>, Error>
    where
        T: Copy + Ord + From<u8> + Into<u32> + TryFrom<usize> + core::ops::Sub<Output = T>,
    {
        let old = T::try_from(pos + 1).map_err(|_| Error::Limit)?;
        let mask = parent.len() - 1;
        let mut hole = removed.bucket(mask);
        while parent[hole] != old {
            if parent[hole] == T::from(0) {
                return Err(Error::Invalid);
            }
            hole = (hole + 1) & mask;
        }
        let mut table = Vec::new();
        reserve(&mut table, parent.len())?;
        table.extend(parent.iter().map(|&v| v - T::from(u8::from(v > old))));
        // Backward shift in cyclic probe order. A key moves only across
        // buckets it passed during insertion. Any later key needing the
        // vacated bucket must also have passed the moved key. Thus a lookup
        // in an older prefix can still stop at the first newer position.
        let mut scan = (hole + 1) & mask;
        while table[scan] != T::from(0) {
            let key = keys[table[scan].into() as usize - 1];
            let home = key.bucket(mask);
            if (hole.wrapping_sub(home) & mask) < (scan.wrapping_sub(home) & mask) {
                table[hole] = table[scan];
                hole = scan;
            }
            scan = (scan + 1) & mask;
        }
        table[hole] = T::from(0);
        Ok(table)
    }

    fn build<T: Copy + Default + Into<u32> + TryFrom<usize>>(
        keys: &[Key<'_>],
        capacity: usize,
    ) -> Result<Vec<T>, Error> {
        let mut buckets: Vec<T> = Vec::new();
        reserve(&mut buckets, capacity)?;
        buckets.resize(capacity, T::default());
        let mask = capacity - 1;
        for (pos, key) in keys.iter().enumerate() {
            let mut i = key.bucket(mask);
            while buckets[i].into() != 0 {
                i = (i + 1) & mask;
            }
            buckets[i] = T::try_from(pos + 1).map_err(|_| Error::Limit)?;
        }
        Ok(buckets)
    }

    #[inline(always)]
    fn probe<'d, T: Copy + Into<u32>>(
        buckets: &[T],
        keys: &[Key<'d>],
        key: Key<'d>,
        shift: u8,
    ) -> Option<usize> {
        let mask = buckets.len() - 1;
        debug_assert_eq!(shift as u32, (mask as u64).leading_zeros());
        let mut i = key.start(shift);
        loop {
            // Bucket zero wraps to an out-of-bounds index. One checked
            // slice access rejects both an empty bucket and a later suffix.
            let pos = (buckets[i].into() as usize).wrapping_sub(1);
            // Every path was populated in insertion order without
            // tombstones. Reaching a later suffix proves that this bucket
            // was empty when the caller's prefix was complete.
            if *keys.get(pos)? == key {
                return Some(pos);
            }
            i = (i + 1) & mask;
        }
    }

    // Append only at a path tip. Rebuild when crossing a load or
    // position-width boundary, never on a read from an earlier prefix.
    fn accepts(&self, len: usize) -> bool {
        let capacity = match self {
            Self::Byte(v, _) if len <= u8::MAX as usize => v.len(),
            Self::Short(v, _) if len <= u16::MAX as usize => v.len(),
            Self::Word(v, _) => v.len(),
            _ => return false,
        };
        len <= capacity && len.div_ceil(2) <= capacity - len
    }
    fn append(&mut self, key: Key<'_>, len: usize) {
        fn add<T: Copy + Into<u32>>(v: &mut [T], k: Key<'_>, pos: T, shift: u8) {
            let mask = v.len() - 1;
            let mut i = k.start(shift);
            while v[i].into() != 0 {
                i = (i + 1) & mask;
            }
            v[i] = pos;
        }
        debug_assert!(self.accepts(len));
        match self {
            Self::Byte(v, shift) => add(v, key, len as u8, *shift),
            Self::Short(v, shift) => add(v, key, len as u16, *shift),
            Self::Word(v, shift) => add(v, key, len as u32, *shift),
        }
    }

    fn retained_bytes(&self) -> usize {
        match self {
            Self::Byte(v, _) => bytes(v),
            Self::Short(v, _) => bytes(v),
            Self::Word(v, _) => bytes(v),
        }
    }
}

#[derive(Default)]
struct Descriptor<'d> {
    keys: Vec<Key<'d>>,
    by_key: Index,
}

// Sort equal-length layouts by a digest of adjacent ordered key pairs.
// Insertion or removal replaces exactly one adjacency by two or vice
// versa. The null boundary cannot name a key. Equal digests still require
// a comparison of every key in insertion order.
#[derive(Clone, Copy, Default, Eq, Ord, PartialEq, PartialOrd)]
struct Adjacencies(u64);

impl Adjacencies {
    #[inline]
    fn pair(left: u64, right: u64) -> u64 {
        let x = left.wrapping_mul(0x9e3779b97f4a7c15) ^ right.rotate_left(31);
        let y = x ^ (x >> 30);
        y.wrapping_mul(0xbf58476d1ce4e5b9)
    }

    fn change<'d>(self, keys: &[Key<'d>], key: Key<'d>, remove: Option<usize>) -> Self {
        let at = remove.unwrap_or(keys.len());
        let left = keys[..at].last().map_or(0, |k| k.order());
        let right = remove
            .and_then(|pos| keys.get(pos + 1))
            .map_or(0, |k| k.order());
        let name = key.order();
        Self(self.0 ^ Self::pair(left, right) ^ Self::pair(left, name) ^ Self::pair(name, right))
    }
}

// Every descriptor stores one path. Older layouts refer to immutable
// prefixes, so appending a unique name need not copy the path or its index.
#[derive(Default)]
struct Prefix<'d> {
    path: u32,
    len: u32,
    order: Adjacencies,
    // A key absent from this layout is added, a present one is deleted.
    // Each destination differs by exactly one key. Edge keys are already
    // covered by tracing the source and destination layouts.
    edges: Edges<'d>,
}

// A new layout reached by appending a key has an exact predecessor.
// Its last key is already in the descriptor. Keep that reverse transition
// and one arbitrary forward transition in the space of the spill vector.
// Deletion forks do not, in general, have a known predecessor.
enum Edges<'d> {
    Local {
        parent: u32,
        key: Option<Key<'d>>,
        next: u32,
        // The key has a single fixed position in this immutable shape.
        // MAX means that following the edge appends the absent key.
        removed: u32,
    },
    Sorted(Vec<(Key<'d>, u32)>),
}

impl Default for Edges<'_> {
    fn default() -> Self {
        Self::local(u32::MAX)
    }
}

impl<'d> Edges<'d> {
    // Even with the maximum shape quota, the largest ID is u32::MAX - 1.
    fn local(parent: u32) -> Self {
        Self::Local {
            parent,
            key: None,
            next: 0,
            removed: u32::MAX,
        }
    }

    fn search(&self, name: Key<'d>, last: Option<Key<'d>>) -> Result<u32, usize> {
        match self {
            Self::Local {
                parent, key, next, ..
            } => {
                if *key == Some(name) {
                    return Ok(*next);
                }
                let mut pos = usize::from(key.is_some_and(|k| k.order() < name.order()));
                if *parent != u32::MAX {
                    let tail = last.expect("nonempty layout");
                    if tail == name {
                        return Ok(*parent);
                    }
                    pos += usize::from(tail.order() < name.order());
                }
                Err(pos)
            }
            Self::Sorted(v) => v
                .binary_search_by_key(&name.order(), |e| e.0.order())
                .map(|i| v[i].1),
        }
    }

    // Prepare the sorted representation before publication. Promotion must
    // preserve both edges even if a later value allocation fails.
    fn prepare(&mut self, last: Option<Key<'d>>, limit: u32) -> Result<(), Error> {
        match self {
            Self::Local { key: None, .. } => Ok(()),
            Self::Local {
                parent,
                key: Some(name),
                next,
                ..
            } => {
                let count = 2 + usize::from(*parent != u32::MAX);
                if count > limit as usize {
                    return Err(Error::Limit);
                }
                let mut v = Vec::new();
                reserve(&mut v, count)?;
                v.push((*name, *next));
                if *parent != u32::MAX {
                    let tail = last.expect("nonempty layout");
                    v.push((tail, *parent));
                    if name.order() > tail.order() {
                        v.swap(0, 1);
                    }
                }
                *self = Self::Sorted(v);
                Ok(())
            }
            Self::Sorted(v) => reserve_one(v, limit),
        }
    }

    fn insert(&mut self, pos: usize, name: Key<'d>, id: u32, removal: Option<usize>) {
        match self {
            Self::Local {
                key, next, removed, ..
            } => {
                *removed = removal.map_or(u32::MAX, |i| i as u32);
                debug_assert!(key.is_none());
                *key = Some(name);
                *next = id;
            }
            Self::Sorted(v) => v.insert(pos, (name, id)),
        }
    }

    fn retained_bytes(&self) -> usize {
        match self {
            Self::Local { .. } => 0,
            Self::Sorted(v) => bytes(v),
        }
    }
}

impl<'d> Descriptor<'d> {
    #[inline]
    fn find_prefix(&self, key: Key<'d>, width: usize) -> Option<usize> {
        self.by_key.find(&self.keys[..width], key)
    }

    #[cfg(test)]
    fn find(&self, key: Key<'d>) -> Option<usize> {
        self.find_prefix(key, self.keys.len())
    }

    fn changed(
        keys: &[Key<'d>],
        key: Key<'d>,
        remove: Option<usize>,
    ) -> impl DoubleEndedIterator<Item = Key<'d>> {
        keys.iter()
            .copied()
            .enumerate()
            .filter_map(move |(index, k)| (Some(index) != remove).then_some(k))
            .chain(remove.is_none().then_some(key))
    }

    fn retained_bytes(&self) -> usize {
        bytes(&self.keys) + self.by_key.retained_bytes()
    }
}

fn bytes<T>(v: &Vec<T>) -> usize {
    v.capacity() * size_of::<T>()
}

fn reserve<T>(v: &mut Vec<T>, target: usize) -> Result<(), Error> {
    if target > isize::MAX as usize / size_of::<T>() {
        return Err(Error::Limit);
    }
    v.try_reserve_exact(target.saturating_sub(v.len()))
        .map_err(|_| Error::Allocation)
}

fn reserve_one<T>(v: &mut Vec<T>, limit: u32) -> Result<(), Error> {
    let n = v.len();
    if n >= limit as usize {
        return Err(Error::Limit);
    }
    if n == v.capacity() {
        reserve(v, n.saturating_mul(2).max(1).min(limit as usize))?;
    }
    Ok(())
}

// A failed value write must not consume a shape or publish an edge.
enum PathUpdate<'d> {
    Fork(Descriptor<'d>),
    Extend(Option<Index>),
}

struct Pending<'d> {
    id: u32,
    edge: Option<usize>,
    fresh: Option<(Option<usize>, Adjacencies, PathUpdate<'d>)>,
}

/// A checked immutable receiver for repeated own-property reads.
/// Its borrow prevents deleting the recipient, changing the shape or
/// replacing the backing column until the read session ends.
pub struct Fields<'s, 'd, L: Layout<'d>> {
    descriptor: &'s Descriptor<'d>,
    slots: &'s [u32],
    values: &'s Column<'d, L>,
}

impl<'d, L: Layout<'d>> Fields<'_, 'd, L> {
    /// Raw insertion order with checked values, without a second name lookup.
    pub fn entries(
        &self,
    ) -> impl ExactSizeIterator<Item = Result<(Key<'d>, Scalar<'d>), Error>> + '_ {
        self.descriptor.keys[..self.slots.len()]
            .iter()
            .copied()
            .zip(self.slots)
            .map(move |(key, &slot)| self.values.get(slot as usize).map(|value| (key, value)))
    }

    #[inline]
    pub fn get(&self, key: Key<'d>) -> Result<Option<Scalar<'d>>, Error> {
        let Some(pos) = self.descriptor.find_prefix(key, self.slots.len()) else {
            return Ok(None);
        };
        let Some(&slot) = self.slots.get(pos) else {
            return Ok(None);
        };
        self.values.get(slot as usize).map(Some)
    }
}

pub struct Objects<'d, L: Layout<'d>> {
    layouts: Layouts<'d>,
    owner: NonZeroU16,
    objects: Heap<'d, Record>,
    values: Column<'d, L>,
    free: Vec<u32>,
}

// Keep layout interning independent of the receiver arena. The checked
// receiver can stay borrowed through transition preparation and publication.
struct Layouts<'d> {
    limits: Limits,
    shapes: Vec<Prefix<'d>>,
    paths: Vec<Descriptor<'d>>,
    // Length and order digest can only reject unequal layouts. Resolve
    // every tie from the latest key toward the root, including family
    // and generation.
    // There is a first layout at every width up to the maximum.
    // Only alternate orders need a hash table. Zero is the empty shape
    // and can never be an alternate, so it also marks a vacant bucket.
    by_layout: Vec<u32>,
    alternates: Vec<u32>,
    shape_keys: usize,
}

impl<'d> Layouts<'d> {
    fn new(limits: Limits) -> Result<Self, Error> {
        if limits.shapes == 0 {
            return Err(Error::Limit);
        }
        let mut shapes = Vec::new();
        let mut by_layout = Vec::new();
        reserve(&mut shapes, 1)?;
        reserve(&mut by_layout, 1)?;
        let mut paths = Vec::new();
        reserve(&mut paths, 1)?;
        paths.push(Descriptor::default());
        shapes.push(Prefix::default());
        by_layout.push(0);
        Ok(Self {
            limits,
            shapes,
            paths,
            by_layout,
            alternates: Vec::new(),
            shape_keys: 0,
        })
    }

    fn retained_bytes(&self) -> usize {
        bytes(&self.shapes)
            + bytes(&self.by_layout)
            + bytes(&self.alternates)
            + bytes(&self.paths)
            + self
                .shapes
                .iter()
                .map(|s| s.edges.retained_bytes())
                .sum::<usize>()
            + self
                .paths
                .iter()
                .map(Descriptor::retained_bytes)
                .sum::<usize>()
    }

    fn layout_keys(&self, shape: u32) -> &[Key<'d>] {
        let prefix = &self.shapes[shape as usize];
        &self.paths[prefix.path as usize].keys[..prefix.len as usize]
    }

    #[inline]
    #[cfg(test)]
    fn position(&self, shape: u32, key: Key<'d>) -> Option<usize> {
        let prefix = &self.shapes[shape as usize];
        self.paths[prefix.path as usize].find_prefix(key, prefix.len as usize)
    }

    #[inline]
    fn bucket(len: u32, order: Adjacencies, mask: usize) -> usize {
        Adjacencies::pair(order.0, u64::from(len)) as usize & mask
    }

    fn prepare_alternate(&mut self, len: u32, order: Adjacencies) -> Result<usize, Error> {
        let used = self.shapes.len() - self.by_layout.len();
        let mut capacity = self.alternates.len();
        if used >= capacity - capacity.div_ceil(3) {
            capacity = capacity.checked_mul(2).ok_or(Error::Limit)?.max(4);
            let mut table = Vec::new();
            reserve(&mut table, capacity)?;
            table.resize(capacity, 0);
            for &id in &self.alternates {
                if id != 0 {
                    let layout = &self.shapes[id as usize];
                    let mut i = Self::bucket(layout.len, layout.order, capacity - 1);
                    while table[i] != 0 {
                        i = (i + 1) & (capacity - 1);
                    }
                    table[i] = id;
                }
            }
            self.alternates = table;
        }
        let mut i = Self::bucket(len, order, capacity - 1);
        while self.alternates[i] != 0 {
            i = (i + 1) & (capacity - 1);
        }
        Ok(i)
    }

    fn transition(
        &mut self,
        from: u32,
        key: Key<'d>,
        remove: Option<usize>,
    ) -> Result<Pending<'d>, Error> {
        let source = &self.shapes[from as usize];
        let path = source.path as usize;
        let keys = self.layout_keys(from);
        let last = keys.last().copied();
        let position = match source.edges.search(key, last) {
            Ok(id) => {
                return Ok(Pending {
                    id,
                    edge: None,
                    fresh: None,
                });
            }
            Err(i) => i,
        };
        // A different arity rules out a layout before visiting any key.
        // A shared prefix can otherwise make an append scan all ancestors.
        let len = match remove {
            Some(_) => keys.len() - 1,
            None => keys.len().checked_add(1).ok_or(Error::Limit)?,
        };
        let order = source.order.change(keys, key, remove);
        let same = |id: u32| {
            let other = &self.shapes[id as usize];
            other.len as usize == len
                && other.order == order
                && self.paths[other.path as usize].keys[..len]
                    .iter()
                    .rev()
                    .copied()
                    .eq(Descriptor::changed(keys, key, remove).rev())
        };
        let primary = self.by_layout.get(len).copied();
        let found = primary.and_then(|id| {
            if same(id) {
                return Some(id);
            }
            if self.alternates.is_empty() {
                return None;
            }
            let mask = self.alternates.len() - 1;
            let mut i = Self::bucket(len as u32, order, mask);
            loop {
                let candidate = self.alternates[i];
                if candidate == 0 {
                    return None;
                }
                if same(candidate) {
                    return Some(candidate);
                }
                i = (i + 1) & mask;
            }
        });
        let (id, fresh) = match found {
            Some(id) => (id, None),
            None => {
                if self.shapes.len() >= self.limits.shapes as usize
                    || len > self.limits.shape_keys as usize - self.shape_keys
                {
                    return Err(Error::Limit);
                }
                let next = if remove.is_none() && keys.len() == self.paths[path].keys.len() {
                    let tip = &mut self.paths[path];
                    reserve_one(&mut tip.keys, self.limits.shape_keys)?;
                    let rebuilt = if tip.by_key.accepts(len) {
                        None
                    } else {
                        // Temporarily include the pending key only during index
                        // construction. Restore the path even on allocation failure.
                        tip.keys.push(key);
                        let result = Index::new(&tip.keys);
                        tip.keys.pop();
                        Some(result?)
                    };
                    PathUpdate::Extend(rebuilt)
                } else {
                    let mut next = Descriptor::default();
                    // A deletion forks an immutable path. Keep the vacated
                    // position as spare capacity so returning to the old
                    // width cannot immediately double a large allocation.
                    // The lookup index and key quota cover only live keys.
                    reserve(&mut next.keys, keys.len().max(len))?;
                    if let Some(pos) = remove {
                        next.keys.extend_from_slice(&keys[..pos]);
                        next.keys.extend_from_slice(&keys[pos + 1..]);
                    } else {
                        next.keys.extend_from_slice(keys);
                        next.keys.push(key);
                    }
                    let parent = &self.paths[path];
                    next.by_key = match remove {
                        Some(pos) if keys.len() == parent.keys.len() => {
                            parent.by_key.without(&next.keys, key, pos)?
                        }
                        _ => Index::new(&next.keys)?,
                    };
                    reserve_one(&mut self.paths, self.limits.shapes)?;
                    PathUpdate::Fork(next)
                };
                reserve_one(&mut self.shapes, self.limits.shapes)?;
                let index = if primary.is_none() {
                    reserve_one(&mut self.by_layout, self.limits.shapes)?;
                    None
                } else {
                    Some(self.prepare_alternate(len as u32, order)?)
                };
                (self.shapes.len() as u32, Some((index, order, next)))
            }
        };
        self.shapes[from as usize]
            .edges
            .prepare(last, self.limits.shapes)?;
        Ok(Pending {
            id,
            edge: Some(position),
            fresh,
        })
    }

    fn publish(
        &mut self,
        from: u32,
        key: Key<'d>,
        next: Pending<'d>,
        removal: Option<usize>,
    ) -> u32 {
        if let Some((i, order, update)) = next.fresh {
            let path = match update {
                PathUpdate::Extend(rebuilt) => {
                    let path = self.shapes[from as usize].path;
                    let tip = &mut self.paths[path as usize];
                    tip.keys.push(key);
                    if let Some(index) = rebuilt {
                        tip.by_key = index
                    } else {
                        tip.by_key.append(key, tip.keys.len())
                    }
                    path
                }
                PathUpdate::Fork(descriptor) => {
                    let path = self.paths.len() as u32;
                    self.paths.push(descriptor);
                    path
                }
            };
            let len = self.paths[path as usize].keys.len();
            self.shape_keys += len;
            self.shapes.push(Prefix {
                path,
                len: len as u32,
                order,
                edges: if len > self.shapes[from as usize].len as usize {
                    Edges::local(from)
                } else {
                    Edges::default()
                },
            });
            if let Some(bucket) = i {
                self.alternates[bucket] = next.id;
            } else {
                debug_assert_eq!(len, self.by_layout.len());
                self.by_layout.push(next.id);
            }
        }
        if let Some(i) = next.edge {
            self.shapes[from as usize]
                .edges
                .insert(i, key, next.id, removal);
        }
        next.id
    }
}

impl<'d, L: Layout<'d>> Objects<'d, L> {
    pub fn required_owners(limits: Limits) -> usize {
        2 + Column::<L>::required_owners(limits.escapes)
    }

    pub fn new(domain: &mut Domain<'d>, limits: Limits) -> Result<Self, Error> {
        if domain.remaining_owners() < Self::required_owners(limits) {
            return Err(Error::Limit);
        }
        if limits.objects > SLOTS || limits.escapes > SLOTS {
            return Err(Error::Limit);
        }
        let layouts = Layouts::new(limits)?;
        Ok(Self {
            owner: domain.issue()?,
            objects: domain.heap(limits.objects)?,
            layouts,
            values: Column::new(domain, 0, 0, limits.escapes)?,
            free: Vec::new(),
        })
    }

    pub fn create(&mut self) -> Result<Local<'d>, Error> {
        self.objects.insert(Record::default())
    }

    pub fn len(&self) -> usize {
        self.objects.len()
    }

    pub fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }

    pub fn shape_count(&self) -> usize {
        self.layouts.shapes.len()
    }

    pub fn shape_key_count(&self) -> usize {
        self.layouts.shape_keys
    }

    pub fn property_count(&self) -> usize {
        self.values.len() - self.free.len()
    }

    pub fn escapes(&self) -> usize {
        self.values.escapes()
    }

    /// Recover retired numeric slots across all objects without changing
    /// objects or shapes. See [`Column::reclaim_escapes`] for the preconditions.
    pub fn reclaim_escapes(&mut self, domain: &mut Domain<'d>) -> Result<u32, Error> {
        self.values.reclaim_escapes(domain)
    }

    /// Rotate exhausted private generations without discarding live numbers.
    /// Returns false when no rotation was needed. A successful rotation
    /// consumes one owner and rewrites internal aliases in place. Failure
    /// leaves every value and reference intact.
    pub fn refresh_escapes(&mut self, domain: &mut Domain<'d>) -> Result<bool, Error> {
        self.values.refresh_escapes(domain)
    }

    fn record(&self, object: Local<'d>) -> Result<&Record, Error> {
        self.objects.get(object).ok_or(Error::Invalid)
    }

    pub fn shape(&self, object: Local<'d>) -> Result<Shape<'d>, Error> {
        Ok(Shape {
            id: self.record(object)?.shape,
            owner: self.owner,
            domain: PhantomData,
        })
    }

    /// Raw insertion order. Replacing a value leaves its position unchanged.
    pub fn keys(&self, object: Local<'d>) -> Result<&[Key<'d>], Error> {
        Ok(self.layouts.layout_keys(self.record(object)?.shape))
    }

    /// Non-index atom keys followed by symbols, each in insertion order.
    pub fn own_keys(&self, object: Local<'d>) -> Result<impl Iterator<Item = Key<'d>> + '_, Error> {
        let keys = self.keys(object)?;
        Ok(keys
            .iter()
            .filter(|k| !k.is_symbol())
            .chain(keys.iter().filter(|k| k.is_symbol()))
            .copied())
    }

    #[inline]
    pub fn fields(&self, object: Local<'d>) -> Result<Fields<'_, 'd, L>, Error> {
        let row = self.record(object)?;
        Ok(Fields {
            descriptor: &self.layouts.paths[self.layouts.shapes[row.shape as usize].path as usize],
            slots: &row.slots[..self.layouts.shapes[row.shape as usize].len as usize],
            values: &self.values,
        })
    }

    /// An absent field is distinct from a present undefined value.
    #[inline]
    pub fn get(&self, object: Local<'d>, key: Key<'d>) -> Result<Option<Scalar<'d>>, Error> {
        self.fields(object)?.get(key)
    }
    // Reserve one free-list position per physical cell. Receiver removal
    // therefore stays allocation-free. Fresh cells are initialized once.
    #[inline]
    fn acquire(
        values: &mut Column<'d, L>,
        free: &mut Vec<u32>,
        limit: u32,
        value: Scalar<'d>,
    ) -> Result<u32, Error> {
        if let Some(&slot) = free.last() {
            values.set(slot as usize, value)?;
            free.pop();
            return Ok(slot);
        }
        let start = values.len();
        if start >= limit as usize {
            return Err(Error::Limit);
        }
        if values.full() || start == free.capacity() {
            let end = start.saturating_mul(2).max(4).min(limit as usize);
            reserve(free, end)?;
            values.reserve_cells(end)?;
        }
        values.push_reserved(value)?;
        Ok(start as u32)
    }

    /// Addition prepares a transition and all required storage before
    /// acquiring the value. Failures may grow spare capacity but never
    /// change the visible layout, properties or escape roots.
    #[inline]
    pub fn set(&mut self, object: Local<'d>, key: Key<'d>, value: Scalar<'d>) -> Result<(), Error> {
        let row = self.objects.get_mut(object).ok_or(Error::Invalid)?;
        let from = row.shape;
        let layout = &self.layouts.shapes[from as usize];
        let width = layout.len as usize;
        // A transition describes one key on this exact immutable layout.
        // A known removal records the location of an existing property.
        let cached = match layout.edges {
            Edges::Local {
                key: Some(name),
                next,
                removed,
                ..
            } if name == key => {
                if removed != u32::MAX {
                    return self.values.set(row.slots[removed as usize] as usize, value);
                }
                Some(next)
            }
            _ => {
                if width != 0
                    && let Some(pos) =
                        self.layouts.paths[layout.path as usize].find_prefix(key, width)
                {
                    return self.values.set(row.slots[pos] as usize, value);
                }
                None
            }
        };
        let limit = self.layouts.limits.properties;
        if self.free.is_empty() && self.values.len() == limit as usize {
            return Err(Error::Limit);
        }
        row.slots.ensure_one(width, limit)?;
        let (id, slot) = if let Some(id) = cached {
            (
                id,
                Self::acquire(&mut self.values, &mut self.free, limit, value)?,
            )
        } else {
            let next = self.layouts.transition(from, key, None)?;
            let slot = Self::acquire(&mut self.values, &mut self.free, limit, value)?;
            (self.layouts.publish(from, key, next, None), slot)
        };
        row.slots.push(width, slot);
        row.shape = id;
        Ok(())
    }

    pub fn delete(&mut self, object: Local<'d>, key: Key<'d>) -> Result<bool, Error> {
        let row = self.objects.get_mut(object).ok_or(Error::Invalid)?;
        let from = row.shape;
        let layout = &self.layouts.shapes[from as usize];
        let width = layout.len as usize;
        let (pos, cached) = match layout.edges {
            Edges::Local {
                key: Some(name),
                next,
                removed,
                ..
            } if name == key => {
                if removed == u32::MAX {
                    return Ok(false);
                }
                (removed as usize, Some(next))
            }
            _ => {
                let Some(pos) = self.layouts.paths[layout.path as usize].find_prefix(key, width)
                else {
                    return Ok(false);
                };
                // Removing the final key of an append-created layout
                // restores its exact predecessor, even for a shared path.
                let parent = match layout.edges {
                    Edges::Local { parent, .. } if parent != u32::MAX && pos + 1 == width => {
                        Some(parent)
                    }
                    _ => None,
                };
                (pos, parent)
            }
        };
        let slot = row.slots[pos];
        let compact = row.slots.compact_after(pos)?;
        let id = if let Some(id) = cached {
            self.values.set(slot as usize, Scalar::Undefined)?;
            id
        } else {
            let next = self.layouts.transition(from, key, Some(pos))?;
            self.values.set(slot as usize, Scalar::Undefined)?;
            self.layouts.publish(from, key, next, Some(pos))
        };
        self.free.push(slot);
        if let Some(slots) = compact {
            row.slots = slots;
        } else {
            row.slots.remove(width, pos);
        }
        row.shape = id;
        Ok(true)
    }

    pub fn remove(&mut self, object: Local<'d>) -> Result<(), Error> {
        let row = self.objects.get(object).ok_or(Error::Invalid)?;
        for &slot in &row.slots[..self.layouts.shapes[row.shape as usize].len as usize] {
            self.values.set(slot as usize, Scalar::Undefined)?;
            self.free.push(slot);
        }
        self.objects.remove(object);
        Ok(())
    }

    /// Visit every key retained by the shape table, including shared
    /// prefixes and inactive layouts, then live reference-valued cells.
    /// The caller validates external handles before reclaiming their owners.
    pub fn visit_roots(&self, mut visit: impl FnMut(Root<'d>)) -> Result<usize, Error> {
        // On narrow targets the logical prefix count can exhaust usize
        // before the physical storage does. Reject before any callback.
        if self
            .layouts
            .shape_keys
            .checked_add(self.property_count())
            .is_none()
        {
            let values = self.values.visit_roots(|_| {})?;
            self.layouts
                .shape_keys
                .checked_add(values)
                .ok_or(Error::Limit)?;
        }
        for shape in &self.layouts.shapes {
            for &key in &self.layouts.paths[shape.path as usize].keys[..shape.len as usize] {
                visit(Root::Key(key));
            }
        }
        let values = self.values.visit_roots(|value| visit(Root::Value(value)))?;
        self.layouts
            .shape_keys
            .checked_add(values)
            .ok_or(Error::Limit)
    }

    /// Trace physical backing storage once per path instead of once per
    /// logical layout. Forks can retain duplicate keys. All historical
    /// references are covered even when there are no live instances.
    pub fn visit_storage_roots(&self, mut visit: impl FnMut(Root<'d>)) -> Result<usize, Error> {
        let mut count = 0usize;
        for path in &self.layouts.paths {
            for &key in &path.keys {
                visit(Root::Key(key));
            }
            count += path.keys.len();
        }
        let values = self.values.visit_roots(|value| visit(Root::Value(value)))?;
        count.checked_add(values).ok_or(Error::Limit)
    }

    /// Dynamic storage, including unused object rows, interned transitions,
    /// column capacity, per-object slot maps and the free list.
    pub fn retained_bytes(&self) -> usize {
        self.objects.retained_bytes()
            + self.values.retained_bytes()
            + bytes(&self.free)
            + self.layouts.retained_bytes()
            + self
                .objects
                .iter()
                .map(|(_, row)| row.slots.retained_bytes())
                .sum::<usize>()
    }
}

#[cfg(test)]
mod index_tests {
    use super::*;
    use crate::identity::with_domain;
    use core::num::NonZeroU64;

    #[test]
    fn cached_append_checks_global_capacity_before_spilling() {
        with_domain(NonZeroU64::MIN, |d| {
            let n = LOCAL_SLOTS as u32;
            let mut names = d.heap(n + 1).unwrap();
            let keys: Vec<_> = (0..=n)
                .map(|_| Key::atom(names.insert(()).unwrap()))
                .collect();
            let mut store = Objects::<crate::value::Packed>::new(
                d,
                Limits {
                    objects: 2,
                    properties: 2 * n + 1,
                    shapes: n + 2,
                    shape_keys: 32,
                    escapes: 0,
                },
            )
            .unwrap();
            let a = store.create().unwrap();
            let b = store.create().unwrap();
            let (&last, prefix) = keys.split_last().unwrap();
            for key in prefix {
                store.set(a, *key, Scalar::Null).unwrap();
                store.set(b, *key, Scalar::Null).unwrap();
            }
            store.set(a, last, Scalar::Null).unwrap();
            let full = store.shape(a).unwrap();
            let bytes = store.retained_bytes();
            assert_eq!(store.set(b, last, Scalar::Null), Err(Error::Limit));
            assert!(!store.delete(b, last).unwrap());
            assert_eq!(store.retained_bytes(), bytes);
            assert!(store.delete(a, last).unwrap());
            store.set(b, last, Scalar::Null).unwrap();
            assert_eq!(store.shape(b), Ok(full));
            assert_eq!(store.keys(a), Ok(prefix));
        });
    }

    #[test]
    fn cached_interior_removal_preserves_updates_and_receiver_slots() {
        with_domain(NonZeroU64::MIN, |d| {
            let mut names = d.heap(3).unwrap();
            let a = Key::atom(names.insert(()).unwrap());
            let b = Key::symbol(names.insert(()).unwrap());
            let c = Key::atom(names.insert(()).unwrap());
            let mut store = Objects::<crate::value::Mixed>::new(
                d,
                Limits {
                    objects: 2,
                    properties: 6,
                    shapes: 5,
                    shape_keys: 8,
                    escapes: 1,
                },
            )
            .unwrap();
            let x = store.create().unwrap();
            let y = store.create().unwrap();
            for key in [a, b, c] {
                store.set(x, key, Scalar::Null).unwrap();
                store.set(y, key, Scalar::Bool(true)).unwrap();
            }
            assert!(store.delete(x, b).unwrap());
            let nan = Scalar::Number(f64::from_bits(u64::MAX));
            store.set(y, b, nan).unwrap();
            assert_eq!(store.escapes(), 1);
            assert_eq!(store.keys(y).unwrap(), [a, b, c]);
            assert!(store.delete(y, b).unwrap());
            assert_eq!(store.shape(x), store.shape(y));
            assert_eq!(store.get(y, c), Ok(Some(Scalar::Bool(true))));
            assert_eq!(store.get(x, c), Ok(Some(Scalar::Null)));
            assert_eq!(store.escapes(), 0);
            assert_eq!(store.property_count(), 4);
        });
    }

    #[test]
    fn failed_creation_preserves_previous_layouts() {
        with_domain(NonZeroU64::MIN, |d| {
            let mut ids = d.heap(300).unwrap();
            let keys: Vec<_> = (0..300)
                .map(|_| Key::atom(ids.insert(()).unwrap()))
                .collect();
            let mut store = Objects::<crate::value::Wide>::new(
                d,
                Limits {
                    objects: 1,
                    shapes: 310,
                    properties: 300,
                    shape_keys: 50_000,
                    escapes: 0,
                },
            )
            .unwrap();
            let row = store.create().unwrap();
            for &key in &keys {
                store.set(row, key, Scalar::Null).unwrap();
            }
            assert!(store.delete(row, keys[11]).unwrap());
            let before = store.retained_bytes();
            assert_eq!(store.create(), Err(Error::Limit));
            assert_eq!(store.retained_bytes(), before);
            assert_eq!(store.get(row, keys[10]), Ok(Some(Scalar::Null)));
        });
    }

    #[test]
    fn failed_assignment_preserves_the_cached_destination() {
        with_domain(NonZeroU64::MIN, |d| {
            let mut ids = d.heap(302).unwrap();
            let keys: Vec<_> = (0..302)
                .map(|_| Key::atom(ids.insert(()).unwrap()))
                .collect();
            let mut store = Objects::<crate::value::Packed>::new(
                d,
                Limits {
                    objects: 2,
                    shapes: 310,
                    properties: 610,
                    shape_keys: 50_000,
                    escapes: 0,
                },
            )
            .unwrap();
            let writer = store.create().unwrap();
            let peer = store.create().unwrap();
            for &key in &keys[..300] {
                for row in [writer, peer] {
                    store.set(row, key, Scalar::Null).unwrap();
                }
            }
            store.set(writer, keys[300], Scalar::Null).unwrap();
            store.delete(writer, keys[300]).unwrap();
            store.set(writer, keys[301], Scalar::Null).unwrap();
            let branch = store.shape(writer).unwrap();
            store.delete(writer, keys[19]).unwrap();
            let nan = Scalar::Number(f64::from_bits(u64::MAX));
            assert_eq!(store.set(peer, keys[301], nan), Err(Error::Limit));
            assert_eq!(store.get(peer, keys[301]), Ok(None));
            store.set(peer, keys[301], Scalar::Bool(true)).unwrap();
            assert_eq!(store.shape(peer).unwrap(), branch);
            assert_eq!(store.get(peer, keys[301]), Ok(Some(Scalar::Bool(true))));
            assert_eq!(store.get(peer, keys[19]), Ok(Some(Scalar::Null)));
        });
    }

    #[test]
    fn all_prefixes_survive_successive_removals_and_reinsertions() {
        with_domain(NonZeroU64::MIN, |d| {
            let mut ids = d.heap(400).unwrap();
            let mut keys = Vec::new();
            for _ in 0..200 {
                let id = ids.insert(()).unwrap();
                keys.extend([Key::atom(id), Key::symbol(id)]);
            }
            let mut store = Objects::<crate::value::Wide>::new(
                d,
                Limits {
                    objects: 2,
                    shapes: 400,
                    properties: 700,
                    shape_keys: 90_000,
                    escapes: 0,
                },
            )
            .unwrap();
            let row = store.create().unwrap();
            let mut ordered = keys[..300].to_vec();
            let mut states = Vec::new();
            for (i, &key) in ordered.iter().enumerate() {
                store.set(row, key, Scalar::Null).unwrap();
                if [0, 1, 173, 254, 255, 298, 299].contains(&i) {
                    states.push((store.record(row).unwrap().shape, ordered[..=i].to_vec()));
                }
            }
            for i in 0..25 {
                let pos = [0, 298, 37, 11, 102][i % 5];
                let key = ordered.remove(pos);
                assert!(store.delete(row, key).unwrap());
                states.push((store.record(row).unwrap().shape, ordered.clone()));
                let tail = if i % 3 == 1 { keys[300 + i] } else { key };
                store.set(row, tail, Scalar::Null).unwrap();
                ordered.push(tail);
                states.push((store.record(row).unwrap().shape, ordered.clone()));
            }
            let retained = store.retained_bytes();
            for (id, layout) in states {
                assert_eq!(store.layouts.layout_keys(id), layout);
                for &k in &keys {
                    assert_eq!(
                        store.layouts.position(id, k),
                        layout.iter().position(|&x| x == k)
                    );
                }
            }
            assert_eq!(store.retained_bytes(), retained);
        });
    }

    #[test]
    fn adjacency_updates_cover_both_endpoints_and_key_families() {
        with_domain(NonZeroU64::MIN, |d| {
            let mut ids = d.heap(1024).unwrap();
            let keys: Vec<_> = (0..1024)
                .map(|i| {
                    let id = ids.insert(()).unwrap();
                    if i % 2 == 0 {
                        Key::atom(id)
                    } else {
                        Key::symbol(id)
                    }
                })
                .collect();
            fn rebuilt(slice: &[Key<'_>]) -> Adjacencies {
                let mut left = 0;
                let mut sum = 0;
                for &k in slice {
                    sum ^= Adjacencies::pair(left, k.order());
                    left = k.order();
                }
                Adjacencies(sum ^ Adjacencies::pair(left, 0))
            }
            let mut order = Adjacencies::default();
            for (pos, &key) in keys.iter().enumerate() {
                let before = order;
                order = order.change(&keys[..pos], key, None);
                assert_eq!(order.0, rebuilt(&keys[..=pos]).0);
                assert_eq!(order.change(&keys[..=pos], key, Some(pos)).0, before.0);
            }
            for (pos, &key) in keys.iter().enumerate() {
                let mut deleted = keys.clone();
                deleted.remove(pos);
                let reduced = order.change(&keys, key, Some(pos));
                assert_eq!(reduced.0, rebuilt(&deleted).0);
                let restored = reduced.change(&deleted, key, None);
                deleted.push(key);
                assert_eq!(restored.0, rebuilt(&deleted).0);
            }
        });
    }

    #[test]
    fn equal_adjacencies_do_not_alias_distinct_layouts() {
        with_domain(NonZeroU64::MIN, |d| {
            let mut ids = d.heap(2).unwrap();
            let a = Key::atom(ids.insert(()).unwrap());
            let b = Key::symbol(ids.insert(()).unwrap());
            let mut store = Objects::<crate::value::Wide>::new(
                d,
                Limits {
                    objects: 2,
                    shapes: 3,
                    shape_keys: 2,
                    properties: 2,
                    escapes: 0,
                },
            )
            .unwrap();
            let left = store.create().unwrap();
            let right = store.create().unwrap();
            store.set(left, a, Scalar::Bool(true)).unwrap();
            // Force a tie with the only other layout of the same length.
            store.layouts.shapes[1].order = Adjacencies::default().change(&[], b, None);
            store.set(right, b, Scalar::Bool(false)).unwrap();
            assert_ne!(store.shape(left).unwrap(), store.shape(right).unwrap());
            assert_eq!(store.keys(left).unwrap(), [a]);
            assert_eq!(store.keys(right).unwrap(), [b]);
            assert_eq!(store.get(left, b), Ok(None));
            assert_eq!(store.get(right, a), Ok(None));
        });
    }

    #[test]
    fn a_branch_and_its_predecessor_need_no_external_edges() {
        with_domain(NonZeroU64::MIN, |d| {
            let mut ids = d.heap(4).unwrap();
            let keys: Vec<_> = (0..4).map(|_| Key::atom(ids.insert(()).unwrap())).collect();
            for &tail in &keys {
                for &first in &keys {
                    if first == tail {
                        continue;
                    }
                    for &second in &keys {
                        if second == first || second == tail {
                            continue;
                        }
                        let last = Some(tail);
                        let mut edges = Edges::local(0);
                        let pos = edges.search(first, last).unwrap_err();
                        edges.prepare(last, 4).unwrap();
                        edges.insert(pos, first, 2, None);
                        assert_eq!(edges.retained_bytes(), 0);
                        let pos = edges.search(second, last).unwrap_err();
                        assert_eq!(edges.prepare(last, 2), Err(Error::Limit));
                        assert_eq!(edges.retained_bytes(), 0);
                        edges.prepare(last, 4).unwrap();
                        assert_eq!(edges.search(second, last), Err(pos));
                        assert_eq!(edges.search(tail, last), Ok(0));
                        assert_eq!(edges.search(first, last), Ok(2));
                        edges.insert(pos, second, 3, None);
                        for (key, id) in [(tail, 0), (first, 2), (second, 3)] {
                            assert_eq!(edges.search(key, last), Ok(id));
                        }
                    }
                }
            }
        });
    }

    #[test]
    fn only_appends_imply_an_existing_predecessor() {
        with_domain(NonZeroU64::MIN, |d| {
            let mut ids = d.heap(3).unwrap();
            let keys: Vec<_> = (0..3).map(|_| Key::atom(ids.insert(()).unwrap())).collect();
            let mut store = Objects::<crate::value::Wide>::new(
                d,
                Limits {
                    objects: 2,
                    shapes: 6,
                    shape_keys: 9,
                    properties: 6,
                    escapes: 0,
                },
            )
            .unwrap();
            let a = store.create().unwrap();
            let b = store.create().unwrap();
            for key in &keys {
                for row in [a, b] {
                    store.set(row, *key, Scalar::Null).unwrap();
                }
            }
            assert!(
                store
                    .layouts
                    .shapes
                    .iter()
                    .all(|s| s.edges.retained_bytes() == 0)
            );
            let old = store.shape(b).unwrap();
            store.delete(a, keys[2]).unwrap();
            store.set(a, keys[2], Scalar::Undefined).unwrap();
            assert_eq!(store.shape(a).unwrap(), old);
            assert_eq!(store.shape_count(), 4);
            store.delete(a, keys[0]).unwrap();
            store.delete(a, keys[2]).unwrap();
            assert_eq!(store.keys(a).unwrap(), &keys[1..2]);
            assert_eq!(store.keys(b).unwrap(), &keys);
            assert_eq!(store.shape_count(), 6);
            assert_eq!(store.shape_key_count(), 9);
            store.delete(b, keys[2]).unwrap();
            assert_eq!(store.keys(b).unwrap(), &keys[..2]);
        });
    }

    #[test]
    fn both_key_families_preserve_the_complete_local_payload() {
        for owner in [1_u64, 2, 2048, 4095] {
            for generation in [1_u64, 32768, 65535] {
                for position in [0, 1, (1 << 20) - 1] {
                    let bits = owner << 36 | generation << 20 | position;
                    let id = Local::recover(bits).unwrap();
                    let atom = Key::atom(id);
                    let symbol = Key::symbol(id);
                    assert_ne!(atom, symbol);
                    assert!(!atom.is_symbol() && symbol.is_symbol());
                    assert_eq!(atom.handle().payload(), bits);
                    assert_eq!(symbol.handle().payload(), bits);
                    assert_eq!(atom.as_scalar(), Scalar::String(id));
                    assert_eq!(symbol.as_scalar(), Scalar::Symbol(id));
                }
            }
        }
    }

    #[test]
    fn a_deleted_path_keeps_capacity_for_a_new_tail_without_charging_a_key() {
        with_domain(NonZeroU64::MIN, |d| {
            let mut ids = d.heap(65).unwrap();
            let keys: Vec<_> = (0..65)
                .map(|_| Key::atom(ids.insert(()).unwrap()))
                .collect();
            let limits = Limits {
                objects: 2,
                shapes: 67,
                shape_keys: 64 * 65 / 2 + 63 + 64,
                properties: 128,
                escapes: 0,
            };
            let mut store = Objects::<crate::value::Wide>::new(d, limits).unwrap();
            let left = store.create().unwrap();
            let right = store.create().unwrap();
            for key in &keys[..64] {
                for id in [left, right] {
                    store.set(id, *key, Scalar::Bool(true)).unwrap();
                }
            }
            store.delete(left, keys[17]).unwrap();
            assert_eq!(store.shape_key_count(), 64 * 65 / 2 + 63);
            let path = store.layouts.paths.last().unwrap();
            let capacity = path.keys.capacity();
            let addr = path.keys.as_ptr();
            assert!(capacity >= 64);
            store.set(left, keys[64], Scalar::Bool(false)).unwrap();
            assert_eq!(store.shape_key_count(), limits.shape_keys as usize);
            let next = store.layouts.paths.last().unwrap();
            assert_eq!((next.keys.as_ptr(), next.keys.capacity()), (addr, capacity));
            assert_eq!(store.keys(right).unwrap(), &keys[..64]);
            assert_eq!(store.get(left, keys[17]).unwrap(), None);
            assert_eq!(
                store.get(right, keys[17]).unwrap(),
                Some(Scalar::Bool(true))
            );
            assert_eq!(
                store.get(left, keys[64]).unwrap(),
                Some(Scalar::Bool(false))
            );
            assert_eq!(store.get(right, keys[64]).unwrap(), None);
        })
    }

    #[test]
    fn inline_slot_capacity_and_overflow_have_hysteresis() {
        assert!(size_of::<Slots>() <= size_of::<Vec<u32>>());
        let mut s = Slots::default();
        for i in 0..LOCAL_SLOTS {
            s.ensure_one(i, 64).unwrap();
            s.push(i, i as u32);
        }
        assert_eq!(s.retained_bytes(), 0);
        s.ensure_one(LOCAL_SLOTS, 64).unwrap();
        s.push(LOCAL_SLOTS, 7);
        let after = s.retained_bytes();
        assert!(after > 0);
        for _ in 0..128 {
            assert!(s.compact_after(0).unwrap().is_none());
            s.remove(LOCAL_SLOTS + 1, 0);
            s.ensure_one(LOCAL_SLOTS, 64).unwrap();
            s.push(LOCAL_SLOTS, 7);
            assert_eq!(s.retained_bytes(), after);
        }
        for n in (1..=LOCAL_SLOTS + 1).rev() {
            assert_eq!(s[0], 7);
            if let Some(next) = s.compact_after(0).unwrap() {
                s = next
            } else {
                s.remove(n, 0)
            }
        }
        assert_eq!(s.retained_bytes(), 0);
    }

    #[test]
    fn deletion_repairs_wrapped_clusters_and_preserves_every_search_prefix() {
        with_domain(NonZeroU64::MIN, |domain| {
            let mut names = domain.heap(2048).unwrap();
            // Fill a cluster across the last bucket, then add neighbors
            // whose probe sequences start inside that cluster.
            let names: Vec<_> = (0..2048)
                .map(|_| Key::atom(names.insert(()).unwrap()))
                .collect();
            let mut keys = Vec::new();
            for start in [
                31, 1, 0, 31, 29, 30, 29, 31, 6, 7, 4, 31, 0, 7, 1, 6, 5, 30, 30, 3,
            ] {
                let name = names
                    .iter()
                    .copied()
                    .find(|k| k.bucket(31) == start && !keys.contains(k))
                    .unwrap();
                keys.push(name);
            }
            let parent = Index::new(&keys).unwrap();
            for (i, &removed) in keys.iter().enumerate() {
                let mut remaining = keys.clone();
                remaining.remove(i);
                let idx = parent.without(&remaining, removed, i).unwrap();
                let d = Descriptor {
                    keys: remaining,
                    by_key: idx,
                };
                for n in 0..=d.keys.len() {
                    for &query in &keys {
                        assert_eq!(
                            d.find_prefix(query, n),
                            d.keys[..n].iter().position(|&k| k == query)
                        );
                    }
                }
            }
        });
    }

    #[test]
    fn every_index_width_can_shrink_or_shift_without_changing_order() {
        with_domain(NonZeroU64::MIN, |d| {
            let mut names = d.heap(65_538).unwrap();
            let mut keys = Vec::new();
            for i in 0..65_538 {
                let id = names.insert(()).unwrap();
                keys.push(if i % 2 == 0 {
                    Key::atom(id)
                } else {
                    Key::symbol(id)
                });
            }
            for n in [
                1, 2, 3, 22, 255, 256, 257, 2730, 2731, 2732, 65_535, 65_536, 65_537, 65_538,
            ] {
                let parent = Index::new(&keys[..n]).unwrap();
                let mut remaining = keys[..n].to_vec();
                let removed = remaining.remove(n / 2);
                let by_key = parent.without(&remaining, removed, n / 2).unwrap();
                assert_eq!(
                    by_key.retained_bytes(),
                    Index::new(&remaining).unwrap().retained_bytes()
                );
                let d = Descriptor {
                    keys: remaining,
                    by_key,
                };
                assert_eq!(d.find(removed), None);
                for (i, &key) in d.keys.iter().enumerate() {
                    assert_eq!(d.find(key), Some(i));
                    assert_eq!(d.find_prefix(key, i), None);
                    assert_eq!(d.find_prefix(key, i + 1), Some(i));
                }
            }
        });
    }

    #[test]
    fn all_widths_support_the_last_position_and_an_absent_key() {
        with_domain(NonZeroU64::MIN, |domain| {
            let mut names = domain.heap(65_537).unwrap();
            // Build individual descriptors without allocating every prefix
            // of a large shape. An absent key must probe to an empty bucket.
            let keys: Vec<_> = (0..65_537)
                .map(|_| Key::atom(names.insert(()).unwrap()))
                .collect();
            for (len, width) in [(0, 1), (1, 1), (255, 1), (256, 2), (65_535, 2), (65_536, 4)] {
                let shape = Descriptor {
                    by_key: Index::new(&keys[..len]).unwrap(),
                    keys: keys[..len].to_vec(),
                };
                let buckets = if len == 0 {
                    0
                } else {
                    (len + len.div_ceil(2)).next_power_of_two()
                };
                assert_eq!(shape.by_key.retained_bytes(), width * buckets);
                for (i, &key) in shape.keys.iter().enumerate() {
                    assert_eq!(shape.find(key), Some(i));
                }
                assert_eq!(shape.find(keys[len]), None);
            }
        });
    }

    #[test]
    fn a_collision_cluster_wraps_at_the_last_bucket() {
        with_domain(NonZeroU64::MIN, |domain| {
            let mut names = domain.heap(512).unwrap();
            let mut keys: Vec<_> = (0..512)
                .map(|_| Key::atom(names.insert(()).unwrap()))
                .filter(|k| k.bucket(7) == 7)
                .take(6)
                .collect();
            assert_eq!(keys.len(), 6);
            let miss = keys.pop().unwrap();
            let shape = Descriptor {
                by_key: Index::new(&keys).unwrap(),
                keys,
            };
            for (i, &key) in shape.keys.iter().enumerate() {
                assert_eq!(shape.find(key), Some(i));
            }
            assert_eq!(shape.find(miss), None);
            for n in 0..=shape.keys.len() {
                for (i, &key) in shape.keys.iter().enumerate() {
                    assert_eq!(shape.find_prefix(key, n), (i < n).then_some(i));
                }
                assert_eq!(shape.find_prefix(miss, n), None);
            }
        });
    }
}

pub mod projection;
