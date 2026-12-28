//! Ordered data properties with one shared name sequence per store.
//! A divergent receiver indexes just its own suffix. Deleted slots can be
//! reused without materializing the shared prefix.
//! Values stay local to their receiver when names become private.

use super::{FieldRef, Key, Limits};
use alloc::boxed::Box;
use ruvex_identity::{Domain, Error, Heap, Local, SLOTS};
use ruvex_memory::{reserve_one, reserve_to, try_box};
use ruvex_sequence::StdVec;
use ruvex_storage::{
    cells::Cells,
    order::{GAP, Order, Sequence},
    slots::Vacancies,
};
use ruvex_table::{
    edits::{Entry, Tail},
    positions::Index,
};
use ruvex_value::{CellRef, Escapes, Layout, Scalar, Slot};

/// Ordinary data properties. Accessors and prototype dispatch belong to
/// the caller. These flags describe only this object's own data slots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attributes {
    pub writable: bool,
    pub enumerable: bool,
    pub configurable: bool,
}
impl Default for Attributes {
    fn default() -> Self {
        Self {
            writable: true,
            enumerable: true,
            configurable: true,
        }
    }
}

// A shorter receiver borrows a prefix. Appending never changes an
// existing position and the index stops at the first newer position.
#[derive(Default)]
struct Names<'d> {
    keys: StdVec<Key<'d>>,
    index: Index,
    limit: u32,
}
impl<'d> Names<'d> {
    #[inline(never)]
    fn append(&mut self, key: Key<'d>) -> Result<(), Error> {
        reserve_one(&mut self.keys, self.limit)?;
        self.keys.push_reserved(key);
        if self.index.accepts(self.keys.len()) {
            self.index.append(key, self.keys.len());
        } else {
            match Index::new(&self.keys) {
                Ok(index) => self.index = index,
                Err(e) => {
                    self.keys.pop();
                    return Err(e);
                }
            }
        }
        Ok(())
    }
}

struct Private<'d> {
    names: Tail<Key<'d>>,
    free: Vacancies,
    // Only non-default descriptors require a column. Missing suffix
    // entries always denote ordinary writable data properties.
    flags: StdVec<Attributes>,
}
impl<'d> Private<'d> {
    fn new(reserve: usize, gaps: usize) -> Result<Box<[Self; 1]>, Error> {
        let mut names = Tail::new();
        names.reserve_initial(reserve)?;
        try_box(Self {
            names,
            free: Vacancies::new(gaps)?,
            flags: StdVec::new(),
        })
        .map_err(|_| Error::Allocation)
    }
    // Used only when rebuilding a pre-sized index of distinct survivors.
    fn record(&mut self, key: Key<'d>, slot: usize) {
        let pos = self.names.probe(key).0;
        self.names.publish(key, pos, slot as u32);
    }
    fn attributes(&self, slot: usize) -> Attributes {
        self.flags.get(slot).copied().unwrap_or_default()
    }
    fn set_flags(&mut self, slot: usize, a: Attributes, limit: usize) -> Result<(), Error> {
        if self.flags.len() <= slot {
            let n = ruvex_memory::grow_to::<Attributes>(self.flags.len(), slot + 1, limit)?;
            reserve_to(&mut self.flags, n, limit)?;
            self.flags.resize_reserved(n, Attributes::default());
        }
        self.flags[slot] = a;
        Ok(())
    }
}

struct Row<'d, C: Copy, const N: usize> {
    cells: Cells<C, N>,
    // Physical cells include vacant slots. The prefix stops growing
    // on the first divergence. New names may reuse any vacant cell.
    width: u32,
    prefix: u32,
    order: Order,
    private: Option<Box<[Private<'d>; 1]>>,
}
impl<'d, C: Slot<'d>, const N: usize> Row<'d, C, N> {
    fn new() -> Self {
        Self {
            cells: Cells::new(C::EMPTY),
            width: 0,
            prefix: 0,
            order: Order::default(),
            private: None,
        }
    }
    fn live(&self) -> usize {
        self.width as usize
            - self
                .private
                .as_ref()
                .map_or_else(|| self.order.gaps() as usize, |p| p[0].free.count())
    }
    fn bytes(&self) -> usize {
        self.cells.retained_bytes()
            + self.order.retained_bytes()
            + self.private.as_ref().map_or(0, |p| {
                size_of::<Private>()
                    + p[0].names.retained_bytes()
                    + p[0].free.retained_bytes()
                    + p[0].flags.retained_bytes()
            })
    }
    fn attributes(&self, i: usize) -> Attributes {
        self.private
            .as_ref()
            .map_or_else(Attributes::default, |p| p[0].attributes(i))
    }

    // Return the value position and, for suffix keys, the bucket needed
    // to remove it. A point read uses only the position.
    #[inline(always)]
    fn locate(&self, names: &Names<'d>, key: Key<'d>) -> Option<(usize, Option<usize>)> {
        if let Some(i) = names.index.find(&names.keys[..self.prefix as usize], key)
            && self.order.visible(i)
        {
            return Some((i, None));
        }
        let (bucket, slot) = self.private.as_ref()?[0].names.probe(key);
        Some((slot? as usize, Some(bucket)))
    }
    // The prefix, moved slots and later additions form disjoint ranges.
    #[inline(always)]
    fn ranges(&self) -> (usize, &[u32], &[u32]) {
        match self.order.sequence() {
            Sequence::Recent { slots, used } => {
                let skip = &slots[..*used as usize];
                (
                    if skip.len() == self.prefix as usize {
                        0
                    } else {
                        self.prefix as usize
                    },
                    skip,
                    &skip[..skip.len() - self.order.gaps() as usize],
                )
            }
            Sequence::Indexed(indices) => (0, &[], &indices[self.prefix as usize..]),
        }
    }
    #[inline]
    fn additions(&self) -> &[Entry<Key<'d>>] {
        self.private.as_ref().map_or(&[], |p| p[0].names.entries())
    }
    #[inline]
    fn positions<'a>(
        &'a self,
        names: &'a Names<'d>,
    ) -> impl Iterator<Item = (Key<'d>, usize)> + Clone + 'a {
        let (head, skip, log) = self.ranges();
        let keys = &names.keys[..self.prefix as usize];
        keys[..head]
            .iter()
            .enumerate()
            .filter(move |&(i, _)| !skip.contains(&(i as u32)))
            .map(|(i, &key)| (key, i))
            .chain(
                log.iter()
                    .filter(|&&i| i != GAP)
                    .map(move |&i| (keys[i as usize], i as usize)),
            )
            .chain(
                self.additions()
                    .iter()
                    .filter_map(|e| Some((e.name?, e.slot as usize))),
            )
    }
    // Once a suffix exists, every inserted name goes there, including
    // restored prefix names. Hidden positions then stay hidden even when
    // their value slots hold new properties.
    #[inline(never)]
    fn ensure_private(&mut self, hint: usize) -> Result<&mut Private<'d>, Error> {
        if self.private.is_none() {
            let gaps = self.order.gaps() as usize;
            let mut next = Private::new(0, gaps)?;
            // An estimate must never make an otherwise affordable edit fail.
            let _ = next[0].names.reserve_initial(hint);
            if gaps != 0 {
                match self.order.sequence() {
                    Sequence::Recent { slots, used } => {
                        for &slot in &slots[*used as usize - gaps..*used as usize] {
                            next[0].free.push(slot);
                        }
                    }
                    Sequence::Indexed(indices) => {
                        for (i, &rank) in indices[..self.prefix as usize].iter().enumerate() {
                            if rank == GAP {
                                next[0].free.push(i as u32);
                            }
                        }
                    }
                }
            }
            self.private = Some(next);
        }
        Ok(&mut self.private.as_mut().expect("initialized")[0])
    }

    // Build the survivors before releasing any roots. Copied cells
    // transfer their ownership only once all fallible work succeeds.
    #[inline(never)]
    fn smaller(&self, names: &Names<'d>, skip: usize) -> Result<Self, Error> {
        let n = self.live() - 1;
        if n == 0 {
            return Ok(Self::new());
        }
        let mut cells = Cells::with_capacity(n, C::EMPTY)?;
        let mut next = Private::new(n, 0)?;
        let mut len = 0;
        for (key, i) in self.positions(names) {
            if i == skip {
                continue;
            }
            let a = self.attributes(i);
            if a != Attributes::default() {
                next[0].set_flags(len, a, n)?;
            }
            cells.push(len, self.cells.slice(self.width as usize)[i]);
            next[0].record(key, len);
            len += 1;
        }
        Ok(Self {
            cells,
            width: n as u32,
            prefix: 0,
            order: Order::default(),
            private: Some(next),
        })
    }
}
/// At most one shared name sequence, bounded by shape_keys. Zero disables
/// sharing. No shape IDs are consumed. The object, live property and escape
/// quotas apply across all rows, including writes through borrowed views.
pub struct Objects<'d, L: Layout<'d>, const N: usize = 2> {
    names: Names<'d>,
    rows: Heap<'d, Row<'d, L::Cell, N>>,
    escapes: Escapes<'d>,
    limit: usize,
    count: usize,
}

struct Entries<I> {
    inner: I,
    left: usize,
}

impl<I: Iterator> Iterator for Entries<I> {
    type Item = I::Item;
    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let item = self.inner.next()?;
        self.left -= 1;
        Some(item)
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.left, Some(self.left))
    }
}
impl<I: Iterator> ExactSizeIterator for Entries<I> {}

pub struct Fields<'s, 'd, L: Layout<'d>, const N: usize> {
    names: &'s Names<'d>,
    row: &'s Row<'d, L::Cell, N>,
    escapes: &'s Escapes<'d>,
}

impl<'s, 'd, L: Layout<'d>, const N: usize> Fields<'s, 'd, L, N> {
    #[inline(always)]
    pub fn get(&self, key: Key<'d>) -> Result<Option<Scalar<'d>>, Error> {
        self.get_ref(key).map(|field| field.value()).transpose()
    }
    #[inline(always)]
    pub fn get_ref(&self, key: Key<'d>) -> Option<FieldRef<'s, 'd, L>> {
        let i = self.row.locate(self.names, key)?.0;
        Some(FieldRef {
            key,
            slot: CellRef::new(
                &self.row.cells.slice(self.row.width as usize)[i],
                Some(self.escapes),
            ),
        })
    }
    pub fn attributes(&self, key: Key<'d>) -> Option<Attributes> {
        self.row
            .locate(self.names, key)
            .map(|(i, _)| self.row.attributes(i))
    }
    /// Iterate live pairs in insertion order without decoding their values.
    #[inline]
    pub fn refs(&self) -> impl ExactSizeIterator<Item = FieldRef<'s, 'd, L>> + use<'s, 'd, L, N> {
        let escapes = self.escapes;
        let values = self.row.cells.slice(self.row.width as usize);
        Entries {
            inner: self
                .row
                .positions(self.names)
                .map(move |(key, i)| FieldRef {
                    key,
                    slot: CellRef::new(&values[i], Some(escapes)),
                }),
            left: self.row.live(),
        }
    }
    #[inline]
    pub fn entries(
        &self,
    ) -> impl ExactSizeIterator<Item = Result<(Key<'d>, Scalar<'d>), Error>> + use<'s, 'd, L, N>
    {
        self.refs().map(|field| Ok((field.key(), field.value()?)))
    }
    /// Enumerable own string names in creation order. Indices are external.
    pub fn enumerable_keys(&self) -> impl Iterator<Item = Key<'d>> + '_ {
        self.row.positions(self.names).filter_map(|(key, i)| {
            (!key.is_symbol() && self.row.attributes(i).enumerable).then_some(key)
        })
    }
    #[inline(always)]
    pub fn try_for_each_ref(
        &self,
        mut visit: impl FnMut(FieldRef<'s, 'd, L>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let row = self.row;
        let width = row.prefix as usize;
        let keys = &self.names.keys[..width];
        let cells = row.cells.slice(row.width as usize);
        let values = &cells[..width];
        let mut emit = |key, cell| {
            visit(FieldRef {
                key,
                slot: CellRef::new(cell, Some(self.escapes)),
            })
        };
        let (head, skip, log) = row.ranges();
        for (i, (&key, cell)) in keys[..head].iter().zip(values).enumerate() {
            if !skip.contains(&(i as u32)) {
                emit(key, cell)?;
            }
        }
        for &pos in log {
            let i = pos as usize;
            if let Some(&key) = keys.get(i) {
                emit(key, &values[i])?;
            }
        }
        for entry in row.additions() {
            if let Some(key) = entry.name {
                emit(key, &cells[entry.slot as usize])?;
            }
        }
        Ok(())
    }
}

pub struct Edit<'s, 'd, L: Layout<'d>, const N: usize> {
    names: &'s mut Names<'d>,
    row: &'s mut Row<'d, L::Cell, N>,
    escapes: &'s mut Escapes<'d>,
    count: &'s mut usize,
    limit: usize,
}

impl<'d, L: Layout<'d>, const N: usize> Edit<'_, 'd, L, N> {
    pub fn fields(&self) -> Fields<'_, 'd, L, N> {
        Fields {
            names: self.names,
            row: self.row,
            escapes: self.escapes,
        }
    }

    #[inline]
    pub fn set(&mut self, key: Key<'d>, v: Scalar<'d>) -> Result<(), Error> {
        let width = self.row.width as usize;
        let prefix = self.row.prefix as usize;
        let next = self.names.keys.get(prefix);
        if next != Some(&key)
            && let Some(i) = self.names.index.find(&self.names.keys[..prefix], key)
        {
            if self.row.order.visible(i) {
                return self.overwrite(i, v);
            }
            if self.row.private.is_none() {
                if *self.count == self.limit {
                    return Err(Error::Limit);
                }
                self.row.cells.slice_mut(width)[i].put(v, self.escapes)?;
                self.row.order.restore(prefix, i);
                *self.count += 1;
                return Ok(());
            }
        }
        if self.row.private.is_some() {
            return self.set_private(key, v);
        }
        if *self.count == self.limit {
            return Err(Error::Limit);
        }
        if !self.row.order.original()
            || (next != Some(&key) && (next.is_some() || self.row.width >= self.names.limit))
        {
            // Estimate divergence from the observed prefix only. A
            // long unrelated sequence cannot force a large reservation.
            let hint = if self.row.order.original() {
                width.min(self.names.keys.len() - prefix)
            } else {
                0
            };
            self.row.ensure_private(hint)?;
            return self.set_private(key, v);
        }
        self.row
            .cells
            .ensure_one_for::<ruvex_memory::Throughput>(width, self.limit as u32)?;
        let mut cell = L::Cell::EMPTY;
        cell.put(v, self.escapes)?;
        if next.is_none()
            && let Err(error) = self.names.append(key)
        {
            cell.put(Scalar::Undefined, self.escapes)?;
            return Err(error);
        }
        self.row.cells.push(width, cell);
        self.row.width += 1;
        self.row.prefix = self.row.width;
        *self.count += 1;
        Ok(())
    }
    #[inline]
    fn overwrite(&mut self, i: usize, v: Scalar<'d>) -> Result<(), Error> {
        if !self.row.attributes(i).writable {
            return Err(Error::Invalid);
        }
        self.row.cells.slice_mut(self.row.width as usize)[i].put(v, self.escapes)
    }
    #[inline(never)]
    fn set_private(&mut self, key: Key<'d>, v: Scalar<'d>) -> Result<(), Error> {
        let width = self.row.width as usize;
        let p = &mut self.row.private.as_mut().expect("private names")[0];
        let (pos, old) = p.names.probe(key);
        if let Some(i) = old {
            return self.overwrite(i as usize, v);
        }
        if *self.count == self.limit {
            return Err(Error::Limit);
        }
        let pos = p.names.prepare(key, pos)?;
        if p.free.count() == 0 {
            self.row
                .cells
                .ensure_one_for::<ruvex_memory::Throughput>(width, self.limit as u32)?;
        }
        let mut cell = L::Cell::EMPTY;
        cell.put(v, self.escapes)?;
        let slot = if let Some(i) = p.free.pop() {
            self.row.cells.slice_mut(width)[i as usize] = cell;
            i
        } else {
            self.row.cells.push(width, cell);
            self.row.width += 1;
            width as u32
        };
        p.names.publish(key, pos, slot);
        *self.count += 1;
        Ok(())
    }

    /// Update the flags of an existing data slot, respecting non-configurability.
    pub fn set_attributes(&mut self, key: Key<'d>, a: Attributes) -> Result<(), Error> {
        let (i, _) = self.row.locate(self.names, key).ok_or(Error::Invalid)?;
        let old = self.row.attributes(i);
        if a == old {
            return Ok(());
        }
        if !old.configurable
            && (a.configurable || a.enumerable != old.enumerable || (!old.writable && a.writable))
        {
            return Err(Error::Invalid);
        }
        self.row.ensure_private(0)?.set_flags(i, a, self.limit)
    }

    #[inline]
    pub fn delete(&mut self, key: Key<'d>) -> Result<bool, Error> {
        let width = self.row.width as usize;
        let Some((i, bucket)) = self.row.locate(self.names, key) else {
            return Ok(false);
        };
        if !self.row.attributes(i).configurable {
            return Ok(false);
        }
        if width > N && self.row.live() - 1 <= width / 4 {
            let next = self.row.smaller(self.names, i)?;
            self.row.cells.slice_mut(width)[i].put(Scalar::Undefined, self.escapes)?;
            *self.row = next;
        } else {
            let prefix = self.row.prefix as usize;
            if bucket.is_none() {
                self.row.order.prepare_hide(prefix, i)?;
            }
            if let Some(p) = &mut self.row.private {
                p[0].free.prepare(self.limit as u32)?;
            }
            self.row.cells.slice_mut(width)[i].put(Scalar::Undefined, self.escapes)?;
            if bucket.is_none() {
                self.row.order.hide(prefix, i);
            }
            if let Some(p) = &mut self.row.private {
                let p = &mut p[0];
                if let Some(pos) = bucket {
                    p.names.remove(pos);
                }
                if let Some(a) = p.flags.get_mut(i) {
                    *a = Attributes::default();
                }
                p.free.push(i as u32);
            }
        }
        *self.count -= 1;
        Ok(true)
    }
}
impl<'d, L: Layout<'d>, const N: usize> Objects<'d, L, N> {
    pub fn new(d: &mut Domain<'d>, limits: Limits) -> Result<Self, Error> {
        if limits.objects > SLOTS
            || limits.escapes > SLOTS
            || d.remaining_owners() < 1 + usize::from(L::Cell::PACKED && limits.escapes != 0)
        {
            return Err(Error::Limit);
        }
        Ok(Self {
            names: Names {
                limit: limits.shape_keys.min(limits.properties),
                ..Default::default()
            },
            rows: d.heap(limits.objects)?,
            escapes: Escapes::new(d, limits.escapes, L::Cell::PACKED)?,
            limit: limits.properties as usize,
            count: 0,
        })
    }
    pub fn create(&mut self) -> Result<Local<'d>, Error> {
        self.rows.insert(Row::new())
    }
    pub fn remove(&mut self, id: Local<'d>) -> Result<(), Error> {
        let row = self.rows.get_mut(id).ok_or(Error::Invalid)?;
        if !self.escapes.is_empty() {
            for p in row.cells.slice_mut(row.width as usize) {
                p.put(Scalar::Undefined, &mut self.escapes)?;
            }
        }
        self.count -= row.live();
        self.rows.remove(id);
        if self.rows.is_empty() {
            self.names.keys = StdVec::new();
            self.names.index = Index::default();
        }
        Ok(())
    }
    pub fn retained_bytes(&self) -> usize {
        self.names.keys.retained_bytes()
            + self.names.index.retained_bytes()
            + self.rows.retained_bytes()
            + self.escapes.retained_bytes()
            + self.rows.iter().map(|(_, r)| r.bytes()).sum::<usize>()
    }
    pub fn property_count(&self) -> usize {
        self.count
    }
    pub fn escapes(&self) -> usize {
        self.escapes.len()
    }
    #[inline]
    /// Check the receiver once. The view cannot outlive this shared borrow.
    pub fn fields(&self, id: Local<'d>) -> Result<Fields<'_, 'd, L, N>, Error> {
        Ok(Fields {
            names: &self.names,
            row: self.rows.get(id).ok_or(Error::Invalid)?,
            escapes: &self.escapes,
        })
    }
    /// Live names in insertion order, including non-enumerable names.
    pub fn keys(&self, id: Local<'d>) -> Result<impl Iterator<Item = Key<'d>> + Clone + '_, Error> {
        Ok(self
            .rows
            .get(id)
            .ok_or(Error::Invalid)?
            .positions(&self.names)
            .map(|(key, _)| key))
    }
    /// Non-index strings, then symbols, in creation order within each family.
    pub fn own_keys(&self, id: Local<'d>) -> Result<impl Iterator<Item = Key<'d>> + '_, Error> {
        Ok(super::atoms_first(self.keys(id)?))
    }
    #[inline]
    /// Exclusive checked access for a sequence of writes to one receiver.
    pub fn edit(&mut self, id: Local<'d>) -> Result<Edit<'_, 'd, L, N>, Error> {
        Ok(Edit {
            names: &mut self.names,
            row: self.rows.get_mut(id).ok_or(Error::Invalid)?,
            escapes: &mut self.escapes,
            count: &mut self.count,
            limit: self.limit,
        })
    }
    #[inline]
    pub fn set(&mut self, id: Local<'d>, key: Key<'d>, v: Scalar<'d>) -> Result<(), Error> {
        self.edit(id)?.set(key, v)
    }
    #[inline]
    pub fn delete(&mut self, id: Local<'d>, key: Key<'d>) -> Result<bool, Error> {
        self.edit(id)?.delete(key)
    }
}

/// A shared-prefix ordinal is just a hint. Revalidate the actual name and
/// visibility on each access, including after a store reset or slot reuse.
#[derive(Default)]
pub struct Position(Option<u32>);
impl Position {
    pub fn clear(&mut self) {
        self.0 = None;
    }
}

impl<'d, L: Layout<'d>, const N: usize> Fields<'_, 'd, L, N> {
    #[inline]
    fn predicted(&self, key: Key<'d>, hint: &Position) -> Option<usize> {
        let p = hint.0?;
        let i = p as usize;
        (p < self.row.prefix && self.names.keys[i] == key && self.row.order.visible(i)).then_some(i)
    }
    #[inline]
    pub fn read_at(
        &self,
        key: Key<'d>,
        hint: &mut Position,
    ) -> Result<super::feedback::Access<Option<Scalar<'d>>>, Error> {
        let cached = self.predicted(key, hint);
        let i = if let Some(i) = cached {
            i
        } else {
            let Some((i, bucket)) = self.row.locate(self.names, key) else {
                return Ok(super::feedback::Access {
                    value: None,
                    hit: false,
                });
            };
            if bucket.is_none() {
                hint.0 = Some(i as u32);
            }
            i
        };
        let value = self.row.cells.slice(self.row.width as usize)[i].read(self.escapes)?;
        Ok(super::feedback::Access {
            value: Some(value),
            hit: cached.is_some(),
        })
    }
}

impl<'d, L: Layout<'d>, const N: usize> Edit<'_, 'd, L, N> {
    /// Cached offsets never authorize writes. Recheck current flags.
    #[inline]
    pub fn write_at(
        &mut self,
        key: Key<'d>,
        v: Scalar<'d>,
        hint: &mut Position,
    ) -> Result<bool, Error> {
        if let Some(i) = self.fields().predicted(key, hint) {
            self.overwrite(i, v)?;
            return Ok(true);
        }
        if let Some((i, bucket)) = self.row.locate(self.names, key) {
            self.overwrite(i, v)?;
            if bucket.is_none() {
                hint.0 = Some(i as u32);
            }
        } else {
            self.set(key, v)?;
        }
        Ok(false)
    }
}
