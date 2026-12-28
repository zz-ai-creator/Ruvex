//! Shared append-only layouts with a per-receiver edit overlay.
//!
//! A receiver keeps the same value buffer across the transition. A permutation
//! tracks edits to existing names. Only new names after the transition need
//! private index entries, and their values reuse free slots. Shape identity
//! is deliberately private here. Use the parent store for historical IDs.

use super::{Edges, Index, Key, Limits, Root, cells::Cells, projection::Projection};
use crate::{
    identity::{Domain, Error, Heap, Local, SLOTS},
    value::{Escapes, Layout, Scalar, Slot},
};
#[cfg(test)]
use alloc::vec::Vec;
use ruvex_memory::StdVec;

pub use ruvex_memory::{Balanced, Compact, Profile, Throughput};
use ruvex_table::edits::{Entry, Tail};

type Layouts<'d> = super::Layouts<'d, true>;

#[cfg(test)]
use ruvex_storage::order::LOCAL_EDITS;
use ruvex_storage::order::{GAP, Order, Sequence};
use ruvex_storage::slots::Vacancies;
// Private rows are dense. Only the owning receiver holds an index, so
// removing a row can repair the moved receiver in constant time.
struct Changes<'d> {
    owner: Local<'d>,
    free: Vacancies,
    tail: Tail<Key<'d>>,
}

impl<'d> Changes<'d> {
    fn new(owner: Local<'d>, order: &Order, width: usize) -> Result<Self, Error> {
        let mut free = Vacancies::new(order.gaps() as usize)?;
        if order.gaps() != 0 {
            match order.sequence() {
                Sequence::Recent { slots, used } => {
                    for &slot in &slots[*used as usize - order.gaps() as usize..*used as usize] {
                        free.push(slot);
                    }
                }
                Sequence::Indexed(words) => {
                    for (i, &rank) in words[..width].iter().enumerate() {
                        if rank == GAP {
                            free.push(i as u32);
                        }
                    }
                }
            }
        }
        Ok(Self {
            owner,
            free,
            tail: Tail::new(),
        })
    }

    fn retained_bytes(&self) -> usize {
        self.free.retained_bytes() + self.tail.retained_bytes()
    }
}

// Keep the descriptor path and cell count together at the head of
// the row. Indices survive descriptor growth. The four-word header
// precedes the inline cells, followed by the permutation log.
#[repr(C)]
struct Row<C: Copy, const N: usize> {
    path: u32,
    len: u32,
    shape: u32,
    changes: u32,
    cells: Cells<C, N>,
    order: Order,
}

impl<'d, C: Slot<'d>, const N: usize> Row<C, N> {
    fn empty() -> Self {
        Self {
            shape: 0,
            path: 0,
            order: Order::default(),
            len: 0,
            cells: Cells::new(C::EMPTY),
            changes: GAP,
        }
    }

    // A published prefix never changes its descriptor. Refresh both
    // indices together on append, branching and return to the parent.
    #[inline]
    fn select(&mut self, layouts: &Layouts<'d>, shape: u32) {
        self.shape = shape;
        self.path = layouts.shapes[shape as usize].path;
    }

    #[inline]
    fn prefix<'s>(
        &self,
        layouts: &'s Layouts<'d>,
        edits: &'s [Changes<'d>],
    ) -> (&'s super::Descriptor<'d>, usize, Option<&'s Changes<'d>>) {
        let private = edits.get(self.changes as usize);
        let width = if private.is_some() {
            self.visible_prefix_width(layouts)
        } else {
            self.len
        };
        (&layouts.paths[self.path as usize], width as usize, private)
    }

    // Partly visible prefixes retain their original slot indices. When
    // fully hidden, all their cells can be reused by private entries.
    #[inline]
    fn visible_prefix_width(&self, layouts: &Layouts<'d>) -> u32 {
        let n = layouts.shapes[self.shape as usize].len;
        if self.order.gaps() == n { 0 } else { n }
    }

    fn live(&self, edits: &[Changes<'d>]) -> usize {
        self.live_with(edits.get(self.changes as usize))
    }

    #[inline]
    fn live_with(&self, edits: Option<&Changes<'d>>) -> usize {
        let holes = edits.map_or_else(|| self.order.gaps() as usize, |c| c.free.count());
        self.len as usize - holes
    }

    #[inline]
    fn write(
        &mut self,
        slot: usize,
        v: Scalar<'d>,
        escapes: &mut Escapes<'d>,
    ) -> Result<(), Error> {
        self.cells.slice_mut(self.len as usize)[slot].put(v, escapes)
    }

    // Acquire any numeric root only after every allocation has succeeded.
    #[inline]
    fn append<P: Profile>(
        &mut self,
        limit: u32,
        v: Scalar<'d>,
        escapes: &mut Escapes<'d>,
    ) -> Result<(), Error> {
        let len = self.len as usize;
        self.cells.ensure_one_for::<P>(len, limit)?;
        let mut word = C::EMPTY;
        word.put(v, escapes)?;
        self.cells.push(len, word);
        self.len += 1;
        Ok(())
    }

    #[inline(never)]
    fn start_private<P: Profile>(
        &mut self,
        group: (Local<'d>, &mut StdVec<Changes<'d>>, u32),
        key: Key<'d>,
        value: Scalar<'d>,
        limit: u32,
        escapes: &mut Escapes<'d>,
    ) -> Result<(), Error> {
        let (owner, directory, owners) = group;
        let mut edits = Changes::new(owner, &self.order, self.len as usize)?;
        ruvex_memory::reserve_one(directory, owners)?;
        // The empty local tail always has room for its first entry.
        let slot = if let Some(i) = edits.free.pop() {
            self.write(i as usize, value, escapes)?;
            i
        } else {
            let i = self.len;
            self.append::<P>(limit, value, escapes)?;
            i
        };
        edits.tail.publish(key, 0, slot);
        self.changes = directory.len() as u32;
        directory.push_reserved(edits);
        Ok(())
    }

    fn add_private<P: Profile>(
        &mut self,
        edits: &mut Changes<'d>,
        key: Key<'d>,
        pos: usize,
        v: Scalar<'d>,
        limit: u32,
        escapes: &mut Escapes<'d>,
    ) -> Result<(), Error> {
        let bucket = edits.tail.prepare_for::<P>(key, pos)?;
        let slot = if let Some(&slot) = edits.free.last() {
            self.cells.slice_mut(self.len as usize)[slot as usize].put(v, escapes)?;
            edits.free.pop();
            slot
        } else {
            let slot = self.len;
            self.append::<P>(limit, v, escapes)?;
            slot
        };
        edits.tail.publish(key, bucket, slot);
        Ok(())
    }
}

/// An arena of own data properties. N controls how many actual cells fit
/// inside the receiver. Zero leaves all nonempty value buffers on the heap.
/// Property limits count live fields, including private suffixes.
/// BRANCHES bounds the number of shared append successors per prefix.
/// The standalone flexible store admits all successors within its quotas.
pub struct Objects<
    'd,
    L: Layout<'d>,
    const N: usize = 0,
    const BRANCHES: usize = { usize::MAX },
    P: Profile = Balanced,
> {
    profile: core::marker::PhantomData<P>,
    layouts: Layouts<'d>,
    rows: Heap<'d, Row<L::Cell, N>>,
    edits: StdVec<Changes<'d>>,
    count: u32,
    escapes: Escapes<'d>,
}

#[derive(Clone)]
struct Positions<'s, 'd> {
    names: &'s [Key<'d>],
    start: usize,
    end: usize,
    exclude: &'s [u32],
    log: core::slice::Iter<'s, u32>,
    tail: core::slice::Iter<'s, Entry<Key<'d>>>,
}

impl<'d> Iterator for Positions<'_, 'd> {
    type Item = (Key<'d>, usize);

    #[inline(always)]
    fn next(&mut self) -> Option<Self::Item> {
        while self.start < self.end {
            let i = self.start;
            self.start += 1;
            if !self.exclude.contains(&(i as u32)) {
                return Some((self.names[i], i));
            }
        }
        for &i in self.log.by_ref() {
            if i != GAP {
                return Some((self.names[i as usize], i as usize));
            }
        }
        for entry in self.tail.by_ref() {
            if let Some(k) = entry.name {
                return Some((k, entry.slot as usize));
            }
        }
        None
    }
}

struct Entries<I> {
    iter: I,
    left: usize,
}

impl<I: Iterator> Iterator for Entries<I> {
    type Item = I::Item;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let item = self.iter.next()?;
        self.left -= 1;
        Some(item)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.left, Some(self.left))
    }

    #[inline]
    fn fold<B, F: FnMut(B, Self::Item) -> B>(self, init: B, f: F) -> B {
        self.iter.fold(init, f)
    }
}
impl<I: Iterator> ExactSizeIterator for Entries<I> {}

/// Full key identities paired with borrowed value slots, in visit order.
/// This view does not borrow or validate an external atom or symbol registry.
pub type BorrowedFields<'s, 'd, L> = FieldBatch<'s, 'd, L, Key<'d>, &'s <L as Layout<'d>>::Cell>;

/// A borrowed batch keeps both the payload and cell in their original stores.
pub type BoundFields<'s, 'd, L, T> = FieldBatch<'s, 'd, L, &'s T, &'s <L as Layout<'d>>::Cell>;
pub type BoundRow<'a, 's, 'd, L, T> = BatchRow<'a, 's, 'd, L, &'s T, &'s <L as Layout<'d>>::Cell>;

/// A compact batch stores resolved payloads next to their encoded cells.
/// Copied escape handles borrow the original roots and cannot outlive them.
pub type TokenFields<'s, 'd, L, T> = FieldBatch<'s, 'd, L, T, <L as Layout<'d>>::Cell>;

/// A checked, ordered view. No allocation for row boundaries when uniform.
pub struct FieldBatch<'s, 'd, L, A, C> {
    pairs: Projection<(A, C)>,
    escapes: &'s Escapes<'d>,
    layout: core::marker::PhantomData<L>,
}

impl<'s, 'd, L, A, C> FieldBatch<'s, 'd, L, A, C> {
    pub fn retained_bytes(&self) -> usize {
        self.pairs.retained_bytes()
    }

    /// Includes empty and repeated receivers in the requested order.
    pub fn rows(&self) -> impl ExactSizeIterator<Item = BatchRow<'_, 's, 'd, L, A, C>> {
        self.pairs.rows().map(|pairs| self.row(pairs))
    }

    /// Visit each receiver in order without advancing a row iterator
    /// between uniform slices. Empty receivers are still visited.
    #[inline]
    pub fn for_each_row(&self, mut visit: impl FnMut(BatchRow<'_, 's, 'd, L, A, C>)) {
        self.pairs.for_each_row(|pairs| visit(self.row(pairs)));
    }

    #[inline]
    fn row<'a>(&self, pairs: &'a [(A, C)]) -> BatchRow<'a, 's, 'd, L, A, C> {
        BatchRow {
            pairs,
            escapes: self.escapes,
            layout: core::marker::PhantomData,
        }
    }
}

pub struct BatchRow<'a, 's, 'd, L, A, C> {
    pairs: &'a [(A, C)],
    escapes: &'s Escapes<'d>,
    layout: core::marker::PhantomData<L>,
}

impl<'d, L: Layout<'d>, A: Copy, C: core::borrow::Borrow<L::Cell>> BatchRow<'_, '_, 'd, L, A, C> {
    #[inline]
    pub fn try_for_each(
        &self,
        mut visit: impl FnMut(A, Scalar<'d>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.try_for_each_ref(|atom, slot| visit(atom, slot.value()?))
    }

    /// Stream the bound name and its adjacent slot together. Keep the
    /// encoded value borrowed when the caller needs only a projection.
    #[inline]
    pub fn try_for_each_ref(
        &self,
        mut visit: impl FnMut(A, crate::value::CellRef<'_, 'd, L::Cell>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        for (atom, cell) in self.pairs {
            visit(
                *atom,
                crate::value::CellRef::new(cell.borrow(), Some(self.escapes)),
            )?;
        }
        Ok(())
    }
}

struct FieldKeys<'s, 'd> {
    order: &'s Order,
    names: &'s [Key<'d>],
    index: &'s Index,
    // Resolve the suffix representation once for a batch of reads.
    private: &'s [Entry<Key<'d>>],
    buckets: &'s [u32],
    live: usize,
}

impl<'s, 'd> FieldKeys<'s, 'd> {
    #[inline]
    fn new(
        (index, width, edits): (&'s super::Descriptor<'d>, usize, Option<&'s Changes<'d>>),
        order: &'s Order,
        live: usize,
    ) -> Self {
        let (private, buckets) = match edits {
            Some(c) => c.tail.parts(),
            None => (&[][..], &[][..]),
        };
        Self {
            order,
            names: &index.keys[..width],
            index: &index.by_key,
            private,
            buckets,
            live,
        }
    }
    #[inline(always)]
    fn slot(&self, key: Key<'d>) -> Option<usize> {
        if let Some(pos) = self.index.find(self.names, key)
            && self.order.visible(pos)
        {
            return Some(pos);
        }
        self.private_slot(key)
    }

    #[inline(always)]
    fn private_slot(&self, key: Key<'d>) -> Option<usize> {
        if self.buckets.is_empty() {
            return self
                .private
                .iter()
                .find(|e| e.name == Some(key))
                .map(|e| e.slot as usize);
        }
        let mask = self.buckets.len() - 1;
        let mut pos = key.bucket(mask);
        loop {
            let index = (self.buckets[pos] as usize).wrapping_sub(1);
            let entry = self.private.get(index)?;
            if entry.name == Some(key) {
                return Some(entry.slot as usize);
            }
            pos = (pos + 1) & mask;
        }
    }

    #[inline]
    fn positions(&self) -> Positions<'s, 'd> {
        let names = self.names;
        let mut out = Positions {
            names,
            start: 0,
            end: 0,
            exclude: &[],
            log: [].iter(),
            tail: self.private.iter(),
        };
        if !names.is_empty() {
            match self.order.sequence() {
                Sequence::Recent { slots, used } => {
                    out.end = if *used as usize == names.len() {
                        0
                    } else {
                        names.len()
                    };
                    out.exclude = &slots[..*used as usize];
                    out.log = slots[..*used as usize - self.order.gaps() as usize].iter();
                }
                Sequence::Indexed(words) => out.log = words[names.len()..].iter(),
            }
        }
        out
    }
}

/// A checked mutable view for overwriting existing fields. Structural
/// operations require releasing the view and going through the owner.
pub struct Edit<'s, 'd, L: Layout<'d>> {
    keys: FieldKeys<'s, 'd>,
    cells: &'s mut [L::Cell],
    escapes: &'s mut Escapes<'d>,
}
impl<'d, L: Layout<'d>> Edit<'_, 'd, L> {
    /// A missing field leaves the row unchanged. Each successful write
    /// commits independently, even when a later replacement fails.
    #[inline]
    pub fn replace(&mut self, key: Key<'d>, value: Scalar<'d>) -> Result<bool, Error> {
        let Some(i) = self.keys.slot(key) else {
            return Ok(false);
        };
        self.cells[i].put(value, self.escapes)?;
        Ok(true)
    }
}

pub use super::FieldRef;

/// A checked receiver and its store. The shared borrow keeps the row,
/// layout directory, private entries and escape roots stable. Resolve
/// their slices only while visiting, so saved views cost two references.
/// The capacity, branching limit and profile follow the source store.
pub struct Scan<
    's,
    'd,
    L: Layout<'d>,
    const N: usize = 0,
    const BRANCHES: usize = { usize::MAX },
    P: Profile = Balanced,
> {
    row: &'s Row<L::Cell, N>,
    store: &'s Objects<'d, L, N, BRANCHES, P>,
}

impl<'s, 'd, L: Layout<'d>, const N: usize, const BRANCHES: usize, P: Profile>
    Scan<'s, 'd, L, N, BRANCHES, P>
{
    /// Reuse the checked receiver for point reads and iteration. The
    /// owner remains borrowed for the lifetime of the resulting fields.
    #[inline]
    pub fn fields(&self) -> Fields<'s, 'd, L> {
        let row = self.row;
        let prefix = row.prefix(&self.store.layouts, &self.store.edits);
        Fields {
            keys: FieldKeys::new(prefix, &row.order, row.live_with(prefix.2)),
            cells: row.cells.slice(row.len as usize),
            escapes: &self.store.escapes,
        }
    }

    /// Scan this checked receiver in insertion order, without allocating.
    /// Decode and call back in order, stopping at the first error.
    #[inline(always)]
    pub fn try_for_each(
        &self,
        mut visit: impl FnMut(Key<'d>, Scalar<'d>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.try_for_each_ref(|f| visit(f.key, f.value()?))
    }

    /// Borrow names and cells directly in insertion order. Read or
    /// project each value only if requested by the consumer.
    #[inline(always)]
    pub fn try_for_each_ref(
        &self,
        mut visit: impl FnMut(FieldRef<'_, 'd, L>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let mut field = |key, cell| {
            visit(FieldRef {
                key,
                slot: crate::value::CellRef::new(cell, Some(&self.store.escapes)),
            })
        };
        let row = self.row;
        let store = self.store;
        let (path, width, private) = row.prefix(&store.layouts, &store.edits);
        let names = &path.keys[..width];
        let cells = row.cells.slice(row.len as usize);
        let prefix_cells = &cells[..width];
        // Stream complete runs directly. The same permutation walk
        // covers short edit lists and the visible part of indexed logs.
        let positions = match row.order.sequence() {
            Sequence::Recent { used: 0, .. } => {
                for (&name, cell) in names.iter().zip(prefix_cells) {
                    field(name, cell)?;
                }
                &[][..]
            }
            Sequence::Recent { slots, used } => {
                let moved = &slots[..*used as usize];
                if moved.len() != width {
                    for (i, (&k, v)) in names.iter().zip(prefix_cells).enumerate() {
                        if !moved.contains(&(i as u32)) {
                            field(k, v)?;
                        }
                    }
                }
                &moved[..moved.len() - row.order.gaps() as usize]
            }
            Sequence::Indexed(_) if width == 0 => &[][..],
            Sequence::Indexed(words) => &words[width..],
        };
        for &slot in positions {
            // The only out-of-range entry a log can contain is GAP.
            // The name bound also covers the matching prefix cell.
            let i = slot as usize;
            if let Some(&key) = names.get(i) {
                field(key, &prefix_cells[i])?;
            } else {
                debug_assert_eq!(slot, GAP);
            }
        }
        if let Some(c) = private {
            for entry in c.tail.entries() {
                if let Some(k) = entry.name {
                    field(k, &cells[entry.slot as usize])?;
                }
            }
        }
        Ok(())
    }
}

/// A read-only view with a checked receiver and a fixed key prefix.
pub struct Fields<'s, 'd, L: Layout<'d>> {
    keys: FieldKeys<'s, 'd>,
    cells: &'s [L::Cell],
    escapes: &'s Escapes<'d>,
}
impl<'s, 'd, L: Layout<'d>> Fields<'s, 'd, L> {
    #[inline(always)]
    pub fn get(&self, key: Key<'d>) -> Result<Option<Scalar<'d>>, Error> {
        self.get_ref(key).map(|f| f.value()).transpose()
    }

    /// Borrow a live slot using the same key and visibility checks as get.
    #[inline(always)]
    pub fn get_ref(&self, key: Key<'d>) -> Option<FieldRef<'s, 'd, L>> {
        self.keys.slot(key).map(|i| FieldRef {
            key,
            slot: crate::value::CellRef::new(&self.cells[i], Some(self.escapes)),
        })
    }

    #[inline]
    pub fn entries(
        &self,
    ) -> impl ExactSizeIterator<Item = Result<(Key<'d>, Scalar<'d>), Error>> + use<'s, 'd, L> {
        let (cells, escapes) = (self.cells, self.escapes);
        Entries {
            iter: self
                .keys
                .positions()
                .map(move |(key, slot)| cells[slot].read(escapes).map(|v| (key, v))),
            left: self.keys.live,
        }
    }
}

impl<'d, L: Layout<'d>, const N: usize, const BRANCHES: usize, P: Profile>
    Objects<'d, L, N, BRANCHES, P>
{
    pub fn required_owners(limits: Limits) -> usize {
        1 + usize::from(L::Cell::PACKED && limits.escapes != 0)
    }

    /// Layout quotas bound only interned prefixes. A receiver can continue
    /// growing privately when a new shared layout would exceed that budget.
    pub fn new(domain: &mut Domain<'d>, limits: Limits) -> Result<Self, Error> {
        if limits.objects > SLOTS
            || limits.escapes > SLOTS
            || domain.remaining_owners() < Self::required_owners(limits)
        {
            return Err(Error::Limit);
        }
        Ok(Self {
            profile: core::marker::PhantomData,
            layouts: Layouts::new(limits)?,
            rows: domain.heap(limits.objects)?,
            edits: StdVec::new(),
            count: 0,
            escapes: Escapes::new(domain, limits.escapes, L::Cell::PACKED)?,
        })
    }
    pub fn create(&mut self) -> Result<Local<'d>, Error> {
        self.rows
            .try_insert_with_floor(Row::empty(), P::choose(1, 16, 32))
            .map_err(|(error, _)| error)
    }
    pub fn len(&self) -> usize {
        self.rows.len()
    }
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
    pub fn property_count(&self) -> usize {
        self.count as usize
    }
    /// Inspect current storage without exposing an unstable layout ID.
    pub fn mode(&self, object: Local<'d>) -> Result<super::adaptive::Mode, Error> {
        use super::adaptive::Mode;
        let row = self.rows.get(object).ok_or(Error::Invalid)?;
        Ok(if row.changes != GAP {
            Mode::Private
        } else if row.order.original() {
            Mode::Shared
        } else {
            Mode::Reordered
        })
    }

    /// Count of shared prefixes. Local reorderings do not create shapes.
    pub fn shape_count(&self) -> usize {
        self.layouts.shapes.len()
    }
    pub fn shape_key_count(&self) -> usize {
        self.layouts.shape_keys
    }
    pub fn escapes(&self) -> usize {
        self.escapes.len()
    }
    pub fn reclaim_escapes(&mut self, domain: &mut Domain<'d>) -> Result<u32, Error> {
        self.escapes.reclaim(domain)
    }
    pub fn refresh_escapes(&mut self, domain: &mut Domain<'d>) -> Result<bool, Error> {
        let Some(map) = self.escapes.rotate(domain)? else {
            return Ok(false);
        };
        self.rows.retain_mut(|_, row| {
            for word in row.cells.slice_mut(row.len as usize) {
                word.remap_escape(&map);
            }
            true
        });
        Ok(true)
    }
    #[cfg(feature = "storage-audit")]
    #[doc(hidden)]
    pub fn storage_observation(&self, id: Local<'d>) -> Result<(usize, usize, usize), Error> {
        let row = self.rows.get(id).ok_or(Error::Invalid)?;
        let n = row.len as usize;
        Ok((
            row.cells.slice(n).as_ptr().addr(),
            match &row.cells {
                Cells::Inline(_) => N,
                Cells::Heap(v) => v.capacity(),
            },
            n * size_of::<L::Cell>(),
        ))
    }

    pub fn retained_bytes(&self) -> usize {
        self.layouts.retained_bytes()
            + self.rows.retained_bytes()
            + self.escapes.retained_bytes()
            + self.edits.retained_bytes()
            + self
                .edits
                .iter()
                .map(Changes::retained_bytes)
                .sum::<usize>()
            + self
                .rows
                .iter()
                .map(|(_, row)| row.order.retained_bytes() + row.cells.retained_bytes())
                .sum::<usize>()
    }

    #[inline]
    pub fn fields(&self, object: Local<'d>) -> Result<Fields<'_, 'd, L>, Error> {
        Ok(self.scan(object)?.fields())
    }

    #[inline]
    pub fn edit(&mut self, object: Local<'d>) -> Result<Edit<'_, 'd, L>, Error> {
        let row = self.rows.get_mut(object).ok_or(Error::Invalid)?;
        let prefix = row.prefix(&self.layouts, &self.edits);
        Ok(Edit {
            keys: FieldKeys::new(prefix, &row.order, row.live_with(prefix.2)),
            cells: row.cells.slice_mut(row.len as usize),
            escapes: &mut self.escapes,
        })
    }

    /// Visit each live receiver once in physical slot order, skipping
    /// vacancies. No handle vector is built. Slot reuse can change this
    /// order. For an arbitrary sequence of IDs use scan instead.
    #[inline]
    pub fn scans(&self) -> impl Iterator<Item = (Local<'d>, Scan<'_, 'd, L, N, BRANCHES, P>)> {
        self.rows
            .iter()
            .map(move |(id, row)| (id, Scan { row, store: self }))
    }

    #[inline(always)]
    pub fn scan(&self, id: Local<'d>) -> Result<Scan<'_, 'd, L, N, BRANCHES, P>, Error> {
        let row = self.rows.get(id).ok_or(Error::Invalid)?;
        Ok(Scan { row, store: self })
    }
    pub fn get(&self, object: Local<'d>, key: Key<'d>) -> Result<Option<Scalar<'d>>, Error> {
        self.fields(object)?.get(key)
    }
    pub fn keys(&self, object: Local<'d>) -> Result<impl Iterator<Item = Key<'d>> + '_, Error> {
        Ok(self.fields(object)?.keys.positions().map(|(key, _)| key))
    }
    /// Non-index strings first, then symbols, each in insertion order.
    pub fn own_keys(&self, object: Local<'d>) -> Result<impl Iterator<Item = Key<'d>> + '_, Error> {
        let fields = self.fields(object)?;
        Ok(super::atoms_first(fields.keys.positions().map(|(k, _)| k)))
    }

    #[inline]
    pub fn set(&mut self, object: Local<'d>, key: Key<'d>, value: Scalar<'d>) -> Result<(), Error> {
        let row = self.rows.get_mut(object).ok_or(Error::Invalid)?;
        let limit = self.layouts.limits.properties;
        let from = row.shape;
        let layout = &self.layouts.shapes[from as usize];
        if let Edges::Local {
            key: Some(name),
            next,
            detail: path,
            ..
        } = layout.edges
            && name == key
            && row.changes == GAP
            && row.order.original()
        {
            if self.count == limit {
                return Err(Error::Limit);
            }
            row.append::<P>(limit, value, &mut self.escapes)?;
            row.shape = next;
            row.path = path;
            self.count += 1;
            return Ok(());
        }
        let owners = self.layouts.limits.objects;
        Self::set_general(
            row,
            &mut self.layouts,
            &mut self.escapes,
            &mut self.count,
            (object, &mut self.edits, owners),
            key,
            value,
        )
    }

    // Overwrites and private edits can be frequent. Keep them out of the
    // cached append path without marking the entire operation cold.
    #[inline(never)]
    fn set_general(
        row: &mut Row<L::Cell, N>,
        layouts: &mut Layouts<'d>,
        escapes: &mut Escapes<'d>,
        count: &mut u32,
        group: (Local<'d>, &mut StdVec<Changes<'d>>, u32),
        key: Key<'d>,
        value: Scalar<'d>,
    ) -> Result<(), Error> {
        let limit = layouts.limits.properties;
        let from = row.shape;
        // Without private fields, holes still occupy their original
        // positions and the cell span is exactly the shared prefix.
        let width = row.len as usize;
        if let Some(c) = group.1.get_mut(row.changes as usize) {
            let (pos, found) = c.tail.probe(key);
            if let Some(slot) = found {
                return row.write(slot as usize, value, escapes);
            }
            let width = row.visible_prefix_width(layouts) as usize;
            if width != 0
                && let Some(i) = layouts.paths[row.path as usize].find_prefix(key, width)
                && row.order.visible(i)
            {
                return row.write(i, value, escapes);
            }
            if *count == limit {
                return Err(Error::Limit);
            }
            row.add_private::<P>(c, key, pos, value, limit, escapes)?;
        } else if !row.order.original() {
            if let Some(i) = layouts.paths[row.path as usize].find_prefix(key, width) {
                if row.order.visible(i) {
                    return row.write(i, value, escapes);
                }
                if *count == limit {
                    return Err(Error::Limit);
                }
                row.write(i, value, escapes)?;
                row.order.restore(width, i);
            } else {
                if *count == limit {
                    return Err(Error::Limit);
                }
                row.start_private::<P>(group, key, value, limit, escapes)?;
            }
        } else {
            if width != 0
                && let Some(i) = layouts.paths[row.path as usize].find_prefix(key, width)
            {
                return row.write(i, value, escapes);
            }
            if *count == limit {
                return Err(Error::Limit);
            }
            match layouts.plan::<BRANCHES>(from, key, None) {
                Ok(next) => {
                    row.append::<P>(limit, value, escapes)?;
                    let shape = layouts.publish(from, key, next, None);
                    row.select(layouts, shape);
                }
                Err(Error::Limit) => {
                    row.start_private::<P>(group, key, value, limit, escapes)?;
                }
                Err(error) => return Err(error),
            }
        }
        *count += 1;
        Ok(())
    }

    #[inline(never)]
    fn shrink_after_delete(
        &mut self,
        object: Local<'d>,
        slot: usize,
        remaining: usize,
    ) -> Result<(), Error> {
        // Bound spare storage even when a fixed global live budget
        // moves between receivers. Stage a dense replacement before
        // releasing the removed value. Existing words transfer ownership.
        let mut next = Row::empty();
        next.cells = Cells::with_capacity(remaining, L::Cell::EMPTY)?;
        let mut changes = Changes::new(object, &next.order, 0)?;
        let tail = &mut changes.tail;
        tail.reserve_initial_for::<P>(remaining)?;
        let fields = self.fields(object)?;
        for (name, src) in fields.keys.positions() {
            if src == slot {
                continue;
            }
            next.cells.push(next.len as usize, fields.cells[src]);
            let pos = tail.probe(name).0;
            tail.publish(name, pos, next.len);
            next.len += 1;
        }
        let row = self.rows.get_mut(object).expect("live receiver");
        if row.changes == GAP {
            ruvex_memory::reserve_one(&mut self.edits, self.layouts.limits.objects)?;
        }
        row.write(slot, Scalar::Undefined, &mut self.escapes)?;
        next.changes = if row.changes == GAP {
            let i = self.edits.len() as u32;
            self.edits.push_reserved(changes);
            i
        } else {
            self.edits[row.changes as usize] = changes;
            row.changes
        };
        *row = next;
        Ok(())
    }

    #[inline]
    pub fn delete(&mut self, object: Local<'d>, key: Key<'d>) -> Result<bool, Error> {
        let row = self.rows.get_mut(object).ok_or(Error::Invalid)?;
        let layout = &self.layouts.shapes[row.shape as usize];
        let width = layout.len as usize;
        let mut edits = self.edits.get_mut(row.changes as usize);
        let (bucket, private) = edits.as_deref().map_or((0, None), |c| c.tail.probe(key));
        let slot = if let Some(slot) = private {
            slot as usize
        } else {
            if row.order.gaps() == layout.len {
                return Ok(false);
            }
            let Some(i) = self.layouts.paths[row.path as usize].find_prefix(key, width) else {
                return Ok(false);
            };
            if !row.order.visible(i) {
                return Ok(false);
            }
            i
        };
        let remaining = row.live_with(edits.as_deref()) - 1;
        if remaining == 0 {
            row.write(slot, Scalar::Undefined, &mut self.escapes)?;
            // The last live cell is already clear. Only an edited order
            // or a private suffix needs its metadata released.
            row.cells.truncate(0, L::Cell::EMPTY);
            row.len = 0;
            row.shape = 0;
            row.path = 0;
            if !row.order.original() {
                row.order = Order::default();
            }
            if row.changes != GAP {
                let id = core::mem::replace(&mut row.changes, GAP);
                self.release_changes(id);
            }
        } else if remaining <= row.len as usize / 4 {
            self.shrink_after_delete(object, slot, remaining)?;
        } else if edits.is_none()
            && row.order.original()
            && slot + 1 == width
            && let Ok(parent) = layout.edges.search(key, Some(key))
        {
            let compact = row.cells.compact_after(slot, L::Cell::EMPTY)?;
            row.write(slot, Scalar::Undefined, &mut self.escapes)?;
            row.len -= 1;
            if let Some(cells) = compact {
                row.cells = cells;
            } else {
                row.cells.truncate(slot, L::Cell::EMPTY);
            }
            row.select(&self.layouts, parent);
        } else {
            if let Some(c) = edits.as_deref_mut() {
                c.free.prepare(self.layouts.limits.properties)?;
            }
            if private.is_none() {
                row.order.prepare_hide(width, slot)?;
            }
            row.write(slot, Scalar::Undefined, &mut self.escapes)?;
            if private.is_none() {
                row.order.hide(width, slot);
            }
            if let Some(c) = edits {
                if private.is_some() {
                    c.tail.remove(bucket);
                }
                c.free.push(slot as u32);
            }
        }
        self.count -= 1;
        Ok(true)
    }

    /// Visit live fields in insertion order, including symbols, without
    /// preparing or mutating the receiver. As with `Fields::entries`, the
    /// caller resolves atom identities in the corresponding registry.
    /// An invalid receiver or the first decoding or callback error stops the scan.
    #[inline(always)]
    pub fn try_for_each_field(
        &self,
        id: Local<'d>,
        visit: impl FnMut(Key<'d>, Scalar<'d>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.scan(id)?.try_for_each(visit)
    }

    /// Resolve insertion order and value addresses once for repeated visits.
    /// Includes symbols, empty rows and repeated receivers. Each occurrence
    /// counts towards the limit. Cells and their escape roots remain borrowed
    /// until the last use. Resolve key payloads against their live registry
    /// when visiting. For one pass use [Self::try_for_each_field] instead.
    pub fn borrow_fields<'s>(
        &'s self,
        ids: &[Local<'d>],
        max_fields: usize,
    ) -> Result<BorrowedFields<'s, 'd, L>, Error> {
        self.bind(ids, max_fields, Some, core::convert::identity)
    }

    /// Resolve the visible atom names once under a shared borrow. The result
    /// retains references into both stores. Each pass decodes the live cells.
    /// Preparation is fallible and visits every requested row before callbacks.
    pub fn bind_atoms<'s, T>(
        &'s self,
        ids: &[Local<'d>],
        atoms: &'s Heap<'d, T>,
        max_fields: usize,
    ) -> Result<BoundFields<'s, 'd, L, T>, Error> {
        self.bind(
            ids,
            max_fields,
            |key| key.atom_value(atoms),
            core::convert::identity,
        )
    }

    /// As for bind_atoms, with a single-lifetime, append-only registry.
    pub fn bind_table<'s, T>(
        &'s self,
        ids: &[Local<'d>],
        atoms: &'s crate::identity::Table<'d, T>,
        max_fields: usize,
    ) -> Result<BoundFields<'s, 'd, L, T>, Error> {
        self.bind(
            ids,
            max_fields,
            |key| key.table_value(atoms),
            core::convert::identity,
        )
    }

    /// Copy small, immutable atom payloads and encoded values for repeated
    /// scans. A payload is not a handle. Equal payloads can name different
    /// atoms. Full identity and family checks precede every copy.
    pub fn token_fields<'s, T: Copy>(
        &'s self,
        ids: &[Local<'d>],
        atoms: &'s Heap<'d, T>,
        max_fields: usize,
    ) -> Result<TokenFields<'s, 'd, L, T>, Error> {
        self.bind(
            ids,
            max_fields,
            |key| key.atom_value(atoms).copied(),
            |cell| *cell,
        )
    }

    /// As for token_fields, with an append-only registry.
    pub fn table_token_fields<'s, T: Copy>(
        &'s self,
        ids: &[Local<'d>],
        atoms: &'s crate::identity::Table<'d, T>,
        max_fields: usize,
    ) -> Result<TokenFields<'s, 'd, L, T>, Error> {
        self.bind(
            ids,
            max_fields,
            |key| key.table_value(atoms).copied(),
            |cell| *cell,
        )
    }

    fn bind<'s, A, C>(
        &'s self,
        ids: &[Local<'d>],
        max_fields: usize,
        resolve: impl Fn(Key<'d>) -> Option<A>,
        store: impl Fn(&'s L::Cell) -> C,
    ) -> Result<FieldBatch<'s, 'd, L, A, C>, Error> {
        let total = self.batch_len(ids, max_fields)?;
        let mut pairs = Projection::new(ids.len(), total)?;
        for &id in ids {
            let fields = self.fields(id)?;
            let positions = Entries {
                left: fields.keys.live,
                iter: fields.keys.positions(),
            };
            pairs.append(positions.map(|(key, slot)| {
                Ok((
                    resolve(key).ok_or(Error::Invalid)?,
                    store(&fields.cells[slot]),
                ))
            }))?;
        }
        Ok(FieldBatch {
            layout: core::marker::PhantomData,
            pairs,
            escapes: &self.escapes,
        })
    }

    // Count actual entries, including repeated receivers, before allocating.
    // A large quota must never dictate the size of a small projection.
    fn batch_len(&self, ids: &[Local<'d>], max_fields: usize) -> Result<usize, Error> {
        if ids.len() > self.layouts.limits.objects as usize {
            return Err(Error::Limit);
        }
        let limit = max_fields.min(self.layouts.limits.properties as usize);
        let mut total = 0usize;
        for &id in ids {
            let row = self.rows.get(id).ok_or(Error::Invalid)?;
            total = total
                .checked_add(row.live(&self.edits))
                .ok_or(Error::Limit)?;
            if total > limit {
                return Err(Error::Limit);
            }
        }
        Ok(total)
    }

    /// Compact order metadata once for repeated enumeration. No value, key
    /// or reference is copied. The read borrow prevents edits during the scan.
    pub fn linearize(&mut self) -> LinearScan<'_, 'd, L, N, BRANCHES, P> {
        self.rows.retain_mut(|_, row| {
            row.order
                .linearize(self.layouts.shapes[row.shape as usize].len as usize);
            true
        });
        LinearScan(self)
    }

    pub fn remove(&mut self, object: Local<'d>) -> Result<(), Error> {
        let row = self.rows.get_mut(object).ok_or(Error::Invalid)?;
        for cell in row.cells.slice_mut(row.len as usize) {
            cell.put(Scalar::Undefined, &mut self.escapes)?;
        }
        self.count -= row.live(&self.edits) as u32;
        let id = row.changes;
        self.rows.remove(object);
        self.release_changes(id);
        Ok(())
    }

    fn release_changes(&mut self, id: u32) {
        if id != GAP {
            self.edits.swap_remove(id as usize);
            if let Some(moved) = self.edits.get(id as usize) {
                self.rows
                    .get_mut(moved.owner)
                    .expect("live private owner")
                    .changes = id;
            }
            if self.edits.is_empty() {
                self.edits = StdVec::new();
            }
        }
    }

    /// Trace shared keys once per path, private names once per live entry
    /// and all live references. Deleted cells hold the empty value.
    pub fn visit_storage_roots(&self, mut visit: impl FnMut(Root<'d>)) -> Result<usize, Error> {
        let mut n = 0usize;
        for desc in &self.layouts.paths {
            for &key in &desc.keys {
                visit(Root::Key(key));
                n += 1;
            }
        }
        for (_, row) in self.rows.iter() {
            if let Some(c) = self.edits.get(row.changes as usize) {
                for key in c.tail.entries().iter().filter_map(|e| e.name) {
                    n = n.checked_add(1).ok_or(Error::Limit)?;
                    visit(Root::Key(key));
                }
            }
            for word in row.cells.slice(row.len as usize) {
                if let Some((value, _)) = word.rooted_value(&self.escapes)? {
                    n = n.checked_add(1).ok_or(Error::Limit)?;
                    visit(Root::Value(value));
                }
            }
        }
        Ok(n)
    }
}

/// Checked ordered scans. Only ranks have been compacted. The receiver,
/// atom and value remain live and validated on every traversal.
pub struct LinearScan<
    's,
    'd,
    L: Layout<'d>,
    const N: usize,
    const BRANCHES: usize = { usize::MAX },
    P: Profile = Balanced,
>(&'s Objects<'d, L, N, BRANCHES, P>);

impl<'d, L: Layout<'d>, const N: usize, const BRANCHES: usize, P: Profile>
    LinearScan<'_, 'd, L, N, BRANCHES, P>
{
    #[inline]
    pub fn try_for_each(
        &self,
        id: Local<'d>,
        visit: impl FnMut(Key<'d>, Scalar<'d>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.0.try_for_each_field(id, visit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        identity::with_domain,
        value::{Packed, Wide},
    };
    use core::num::NonZeroU64;

    #[test]
    fn shared_paths_survive_forks_parent_returns_and_private_spills() {
        with_domain(NonZeroU64::MIN, |d| {
            let mut atoms = d.heap(40).unwrap();
            let keys: Vec<_> = (0..40)
                .map(|_| Key::atom(atoms.insert(()).unwrap()))
                .collect();
            let mut store = Objects::<Packed, 4, 3>::new(
                d,
                Limits {
                    objects: 4,
                    properties: 80,
                    shapes: 80,
                    shape_keys: 4096,
                    escapes: 0,
                },
            )
            .unwrap();
            let rows = [(); 4].map(|_| store.create().unwrap());
            fn check<'d>(store: &Objects<'d, Packed, 4, 3>, id: Local<'d>, expected: &[Key<'d>]) {
                let row = store.rows.get(id).unwrap();
                let shape = &store.layouts.shapes[row.shape as usize];
                assert_eq!(row.path, shape.path);
                if row.changes == GAP {
                    assert_eq!(row.len, shape.len);
                }
                let mut actual = Vec::new();
                store
                    .try_for_each_field(id, |key, value| {
                        assert_eq!(value, Scalar::Bool(true));
                        actual.push(key);
                        Ok(())
                    })
                    .unwrap();
                assert_eq!(actual, expected);
            }
            assert!(store.layouts.by_layout.is_empty());
            assert!(store.layouts.alternates.is_empty());
            // Extend a path past the inline boundary after its siblings fork.
            for (i, &id) in rows.iter().enumerate() {
                for key in [keys[0], keys[i + 1]] {
                    store.set(id, key, Scalar::Bool(true)).unwrap();
                }
            }
            for &key in &keys[5..] {
                store.set(rows[0], key, Scalar::Bool(true)).unwrap();
            }
            for (i, &id) in rows.iter().enumerate().skip(1) {
                check(&store, id, &[keys[0], keys[i + 1]]);
            }
            assert_eq!(store.mode(rows[3]).unwrap(), crate::adaptive::Mode::Private);
            for &key in &keys[5..10] {
                store.set(rows[3], key, Scalar::Bool(true)).unwrap();
            }
            check(
                &store,
                rows[3],
                &[
                    keys[0], keys[4], keys[5], keys[6], keys[7], keys[8], keys[9],
                ],
            );
            for _ in 0..2 {
                assert!(store.delete(rows[1], keys[2]).unwrap());
                check(&store, rows[1], &[keys[0]]);
                store.set(rows[1], keys[2], Scalar::Bool(true)).unwrap();
                check(&store, rows[1], &[keys[0], keys[2]]);
            }
        });
    }

    fn verify_storage<'d, L: Layout<'d>, const N: usize>(d: &mut Domain<'d>, width: usize) {
        let mut names = d.heap(128).unwrap();
        let keys: Vec<_> = (0..=width)
            .map(|_| Key::atom(names.insert(()).unwrap()))
            .collect();
        let mut objects = Objects::<L, N>::new(
            d,
            Limits {
                objects: 1,
                properties: 128,
                shapes: 129,
                shape_keys: 16384,
                escapes: 1,
            },
        )
        .unwrap();
        let id = objects.create().unwrap();
        for (i, &key) in keys[..width].iter().enumerate() {
            objects.set(id, key, Scalar::Number(i as f64)).unwrap();
        }
        let addr = |o: &Objects<'d, L, N>| o.fields(id).unwrap().cells.as_ptr();
        let ptr = addr(&objects);
        let shapes = objects.shape_count();
        let allocated = objects.retained_bytes();
        for (i, &key) in keys[..width - 1].iter().enumerate() {
            assert!(objects.delete(id, key).unwrap());
            assert_eq!(ptr, addr(&objects));
            objects.set(id, key, Scalar::Number(i as f64)).unwrap();
            if i < LOCAL_EDITS {
                assert_eq!(allocated, objects.retained_bytes());
            }
            assert_eq!(ptr, addr(&objects));
        }
        assert!(objects.delete(id, keys[0]).unwrap());
        objects.set(id, keys[width], Scalar::Bool(true)).unwrap();
        assert_eq!(addr(&objects), ptr);
        assert_eq!(objects.shape_count(), shapes);
        assert_eq!(objects.get(id, keys[0]), Ok(None));
        assert_eq!(objects.get(id, keys[width]), Ok(Some(Scalar::Bool(true))));
    }

    #[test]
    fn edits_keep_inline_and_spilled_value_addresses() {
        with_domain(NonZeroU64::MIN, |d| {
            verify_storage::<Packed, 4>(d, 4);
            verify_storage::<Wide, 4>(d, 4);
            verify_storage::<Packed, 0>(d, 65);
            verify_storage::<Wide, 2>(d, 65);
        });
    }

    #[test]
    fn moved_private_rows_repair_their_owner_and_reject_stale_handles() {
        with_domain(NonZeroU64::MIN, |d| {
            let mut names = d.heap(1).unwrap();
            let k = Key::atom(names.insert(()).unwrap());
            let mut store = Objects::<Packed, 4, 0>::new(
                d,
                Limits {
                    objects: 4,
                    properties: 4,
                    shapes: 1,
                    shape_keys: 0,
                    escapes: 0,
                },
            )
            .unwrap();
            let [a, b, c] = core::array::from_fn(|_| store.create().unwrap());
            let invalid = Scalar::Number(f64::from_bits(0xffff_0000_0000_1234));
            assert_eq!(store.set(a, k, invalid), Err(Error::Limit));
            assert!(store.edits.is_empty());
            for (i, id) in [a, b, c].into_iter().enumerate() {
                store.set(id, k, Scalar::Number(i as f64)).unwrap();
            }
            store.remove(b).unwrap();
            assert_eq!(store.get(c, k), Ok(Some(Scalar::Number(2.0))));
            let next = store.create().unwrap();
            store.set(next, k, Scalar::Null).unwrap();
            assert_eq!(store.get(b, k), Err(Error::Invalid));
            assert!(store.delete(a, k).unwrap());
            assert_eq!(store.get(next, k), Ok(Some(Scalar::Null)));
            assert_eq!(store.set(c, k, invalid), Err(Error::Limit));
            assert_eq!(store.get(c, k), Ok(Some(Scalar::Number(2.0))));
            store.remove(next).unwrap();
            assert!(store.delete(c, k).unwrap());
            assert_eq!(store.edits.capacity(), 0);
        });
    }

    #[test]
    fn first_private_names_share_the_overlay_and_recycle_cells() {
        with_domain(NonZeroU64::MIN, |d| {
            let mut names = d.heap(8).unwrap();
            let keys: Vec<_> = (0..8)
                .map(|_| Key::atom(names.insert(()).unwrap()))
                .collect();
            let mut store = Objects::<Packed, 4>::new(
                d,
                Limits {
                    objects: 1,
                    properties: 4,
                    shapes: 5,
                    shape_keys: 16,
                    escapes: 0,
                },
            )
            .unwrap();
            let row = store.create().unwrap();
            for &key in &keys[..4] {
                store.set(row, key, Scalar::Null).unwrap();
            }
            let before = store.retained_bytes();
            for i in 0..3 {
                store.delete(row, keys[i]).unwrap();
                store.set(row, keys[4 + i], Scalar::Bool(true)).unwrap();
                let record = store.rows.get(row).unwrap();
                let edits = &store.edits[record.changes as usize];
                assert_eq!(edits.free.count(), 0);
                assert_eq!(edits.free.retained_bytes(), 0);
                assert!(matches!(edits.tail, Tail::Small { .. }));
                assert_eq!(edits.tail.entries()[i].slot as usize, i);
                assert_eq!(store.retained_bytes(), before + size_of::<Changes<'_>>());
            }
            assert!(store.keys(row).unwrap().eq(keys[3..7].iter().copied()));
            store.delete(row, keys[3]).unwrap();
            store.set(row, keys[7], Scalar::Null).unwrap();
            assert!(matches!(
                store.edits[store.rows.get(row).unwrap().changes as usize].tail,
                Tail::Table(_)
            ));
            assert!(store.keys(row).unwrap().eq(keys[4..8].iter().copied()));
        });
    }

    #[test]
    fn order_log_growth_preserves_the_vacant_bucket_and_live_slots() {
        with_domain(NonZeroU64::MIN, |d| {
            let mut names = d.heap(6).unwrap();
            let mut table = Tail::new();
            let mut keys = Vec::new();
            table.reserve_initial(4).unwrap();
            for slot in 0..4 {
                let name = Key::atom(names.insert(()).unwrap());
                keys.push(name);
                table.publish(name, table.probe(name).0, slot);
            }
            let extra = Key::atom(names.insert(()).unwrap());
            let pos = table.probe(extra).0;
            let buckets = table.parts().1.to_vec();
            assert_eq!(table.prepare(extra, pos), Ok(pos));
            assert_eq!(table.parts().1, buckets);
            table.publish(extra, pos, 4);
            for (slot, key) in keys.into_iter().chain([extra]).enumerate() {
                assert_eq!(table.probe(key).1, Some(slot as u32));
            }
        });
    }
}
