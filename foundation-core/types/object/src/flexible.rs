//! Shared append-only layouts with a per-receiver edit overlay.
//!
//! A receiver keeps the same value buffer across the transition. A permutation
//! tracks edits to existing names. Only new names after the transition need
//! private index entries, and their values reuse free slots. Shape identity
//! is deliberately private here. Use the parent store for historical IDs.

use super::{Edges, Index, Key, Layouts, Limits, Root, bytes, cells::Cells, reserve, reserve_one};
use crate::{
    identity::{Domain, Error, Heap, Local, SLOTS},
    value::{Escapes, Layout, Scalar, Slot},
};
use alloc::{boxed::Box, vec::Vec};

#[derive(Clone, Copy, Default)]
struct Entry<'d> {
    name: Option<Key<'d>>,
    slot: u32,
}

// Table entries hold one-based indices into the ordered suffix. A deletion
// closes the probe cluster immediately but leaves a gap in insertion order.
// Repack the suffix at capacity when at least half of it is dead.
#[derive(Default)]
struct Table<'d> {
    entries: Vec<Entry<'d>>,
    buckets: Vec<u32>,
    live: usize,
}

impl<'d> Table<'d> {
    // Return both the insertion bucket and the resolved value slot.
    #[inline(always)]
    fn probe(&self, key: Key<'d>) -> (usize, Option<u32>) {
        let mask = self.buckets.len() - 1;
        let mut p = key.bucket(mask);
        loop {
            let id = self.buckets[p];
            if id == 0 {
                return (p, None);
            }
            let entry = &self.entries[id as usize - 1];
            if entry.name == Some(key) {
                return (p, Some(entry.slot));
            }
            p = (p + 1) & mask;
        }
    }

    fn remove(&mut self, mut hole: usize) {
        let i = self.buckets[hole] as usize - 1;
        self.entries[i].name = None;
        self.live -= 1;
        let mask = self.buckets.len() - 1;
        let mut next = (hole + 1) & mask;
        while self.buckets[next] != 0 {
            let id = self.buckets[next];
            let home = self.entries[id as usize - 1]
                .name
                .expect("live entry")
                .bucket(mask);
            if (hole.wrapping_sub(home) & mask) < (next.wrapping_sub(home) & mask) {
                self.buckets[hole] = id;
                hole = next;
            }
            next = (next + 1) & mask;
        }
        self.buckets[hole] = 0;
    }

    #[inline]
    fn prepare(&mut self, key: Key<'d>, pos: usize) -> Result<usize, Error> {
        let width = self.live + 1;
        if self.entries.len() < self.entries.capacity()
            && self.entries.len() < u32::MAX as usize
            && width.div_ceil(2) <= self.buckets.len().saturating_sub(width)
        {
            return Ok(pos);
        }
        self.make_room(key, pos)
    }

    #[inline(never)]
    fn make_room(&mut self, key: Key<'d>, pos: usize) -> Result<usize, Error> {
        let capacity = Index::capacity_for(self.live + 1)?;
        let grow = self.buckets.len() < capacity;
        let len = self.entries.len();
        let pack = self.live < len && (self.live <= len / 2 || len == u32::MAX as usize);
        if grow {
            reserve(&mut self.buckets, capacity)?;
        }
        if !pack {
            reserve_one(&mut self.entries, u32::MAX)?;
            // Buckets contain one-based ordinal numbers, never pointers.
            // Moving the Vec preserves both the ordinals and the vacant bucket.
            if !grow {
                return Ok(pos);
            }
        } else {
            self.entries.retain(|e| e.name.is_some());
        }
        self.buckets.clear();
        self.buckets.resize(capacity, 0);
        let mask = capacity - 1;
        for (i, entry) in self.entries.iter().enumerate() {
            if let Some(name) = entry.name {
                let mut p = name.bucket(mask);
                while self.buckets[p] != 0 {
                    p = (p + 1) & mask;
                }
                self.buckets[p] = i as u32 + 1;
            }
        }
        Ok(self.probe(key).0)
    }

    fn publish(&mut self, key: Key<'d>, pos: usize, slot: u32) {
        self.entries.push(Entry {
            name: Some(key),
            slot,
        });
        self.buckets[pos] = self.entries.len() as u32;
        self.live += 1;
    }
}

// Keep a short list of moved slots followed by absent slots. This pays
// only for edits, independently of the number of shared keys. If the list
// spills, use the first width words as inverse ranks, followed by an order
// log. Deleted log entries are gaps, distinct from a live undefined value.
const GAP: u32 = u32::MAX;
const LOCAL_EDITS: usize = 4;

enum Sequence {
    Recent { slots: [u32; LOCAL_EDITS], used: u8 },
    Indexed(Vec<u32>),
}

struct Order {
    sequence: Sequence,
    gaps: u32,
}

impl Default for Order {
    fn default() -> Self {
        Self {
            sequence: Sequence::Recent {
                slots: [0; LOCAL_EDITS],
                used: 0,
            },
            gaps: 0,
        }
    }
}

impl Order {
    #[inline]
    fn original(&self) -> bool {
        matches!(&self.sequence, Sequence::Recent { used: 0, .. })
    }

    fn retained_bytes(&self) -> usize {
        match &self.sequence {
            Sequence::Indexed(words) => bytes(words),
            _ => 0,
        }
    }

    #[inline]
    fn visible(&self, slot: usize) -> bool {
        if self.gaps == 0 {
            return true;
        }
        match &self.sequence {
            Sequence::Recent { slots, used } => {
                !slots[*used as usize - self.gaps as usize..*used as usize].contains(&(slot as u32))
            }
            Sequence::Indexed(words) => words[slot] != GAP,
        }
    }

    #[inline(never)]
    fn promote(&mut self, width: usize) -> Result<(), Error> {
        let Sequence::Recent { slots, used } = self.sequence else {
            unreachable!()
        };
        let mut words = Vec::new();
        let slack = width.div_ceil(4).max(LOCAL_EDITS);
        reserve(
            &mut words,
            width
                .checked_mul(2)
                .and_then(|w| w.checked_add(slack))
                .ok_or(Error::Limit)?,
        )?;
        words.extend(0..width as u32);
        words.extend(0..width as u32);
        for &i in &slots[..used as usize] {
            words[i as usize] = GAP;
            words[width + i as usize] = GAP;
        }
        // The first half is also the reverse map for restored slots.
        for &i in &slots[..used as usize - self.gaps as usize] {
            words[i as usize] = (words.len() - width) as u32;
            words.push(i);
        }
        self.sequence = Sequence::Indexed(words);
        Ok(())
    }

    #[inline]
    fn prepare_hide(&mut self, width: usize, slot: usize) -> Result<(), Error> {
        if let Sequence::Recent { slots, used } = &self.sequence
            && *used as usize == LOCAL_EDITS
            && !slots.contains(&(slot as u32))
        {
            self.promote(width)?;
        }
        Ok(())
    }

    #[inline]
    fn hide(&mut self, width: usize, slot: usize) {
        if let Sequence::Recent { slots, used } = &mut self.sequence {
            let n = *used as usize;
            let moved = n - self.gaps as usize;
            if let Some(i) = slots[..moved].iter().position(|&s| s as usize == slot) {
                slots.copy_within(i + 1..moved, i);
                slots[moved - 1] = slot as u32;
                self.gaps += 1;
                return;
            }
            if n < LOCAL_EDITS {
                slots[n] = slot as u32;
                *used += 1;
                self.gaps += 1;
                return;
            }
        }
        let Sequence::Indexed(indices) = &mut self.sequence else {
            unreachable!()
        };
        let i = core::mem::replace(&mut indices[slot], GAP);
        indices[width + i as usize] = GAP;
        self.gaps += 1;
    }

    #[inline]
    fn restore(&mut self, width: usize, slot: usize) {
        match &mut self.sequence {
            Sequence::Recent { slots, used } => {
                let i = *used as usize - self.gaps as usize;
                if slots[i] != slot as u32 {
                    let j = slots[i..*used as usize]
                        .iter()
                        .position(|&s| s as usize == slot)
                        .expect("absent key");
                    slots.swap(i, i + j);
                }
            }
            Sequence::Indexed(indices) => {
                if indices.len() == indices.capacity() || indices.len() - width >= GAP as usize {
                    Self::pack(indices, width);
                }
                indices[slot] = (indices.len() - width) as u32;
                indices.push(slot as u32);
            }
        }
        self.gaps -= 1;
    }

    #[inline(never)]
    fn pack(indices: &mut Vec<u32>, width: usize) {
        let (ranks, log) = indices.split_at_mut(width);
        let mut used = 0;
        for i in 0..log.len() {
            let slot = log[i];
            if slot != GAP {
                ranks[slot as usize] = used as u32;
                log[used] = slot;
                used += 1;
            }
        }
        indices.truncate(width + used);
    }
}

// Linear search is bounded by the space already needed by an external
// table. Spill only on the next distinct insertion, preserving live order.
const LOCAL_NAMES: usize = 2;
enum Tail<'d> {
    Small {
        entries: [Entry<'d>; LOCAL_NAMES],
        len: u8,
    },
    Table(Table<'d>),
}
impl<'d> Tail<'d> {
    fn new() -> Self {
        Self::Small {
            entries: [Entry::default(); LOCAL_NAMES],
            len: 0,
        }
    }
    #[inline]
    fn entries(&self) -> &[Entry<'d>] {
        match self {
            Self::Small { entries, len } => &entries[..*len as usize],
            Self::Table(t) => &t.entries,
        }
    }
    #[inline(always)]
    fn probe(&self, key: Key<'d>) -> (usize, Option<u32>) {
        match self {
            Self::Table(t) => t.probe(key),
            Self::Small { entries, len } => {
                for (index, entry) in entries[..*len as usize].iter().enumerate() {
                    if entry.name == Some(key) {
                        return (index, Some(entry.slot));
                    }
                }
                (*len as usize, None)
            }
        }
    }
    fn remove(&mut self, pos: usize) {
        match self {
            Self::Table(t) => t.remove(pos),
            Self::Small { entries, len } => {
                entries.copy_within(pos + 1..*len as usize, pos);
                *len -= 1;
                entries[*len as usize] = Entry::default();
            }
        }
    }
    #[inline(never)]
    fn reserve_initial(&mut self, n: usize) -> Result<(), Error> {
        debug_assert!(matches!(self, Self::Small { .. }));
        if n <= LOCAL_NAMES {
            return Ok(());
        }
        let mut t = Table::default();
        reserve(
            &mut t.entries,
            n.checked_next_power_of_two().ok_or(Error::Limit)?,
        )?;
        let size = Index::capacity_for(n)?;
        reserve(&mut t.buckets, size)?;
        t.buckets.resize(size, 0);
        for entry in self.entries() {
            let key = entry.name.expect("dense local names");
            let pos = t.probe(key).0;
            t.publish(key, pos, entry.slot);
        }
        *self = Self::Table(t);
        Ok(())
    }
    #[inline]
    fn prepare(&mut self, key: Key<'d>, pos: usize) -> Result<usize, Error> {
        match self {
            Self::Small { len, .. } if (*len as usize) < LOCAL_NAMES => Ok(pos),
            Self::Table(t) => t.prepare(key, pos),
            _ => {
                self.reserve_initial(LOCAL_NAMES + 1)?;
                Ok(self.probe(key).0)
            }
        }
    }
    #[inline]
    fn publish(&mut self, key: Key<'d>, pos: usize, slot: u32) {
        match self {
            Self::Small { entries, len } => {
                entries[*len as usize] = Entry {
                    name: Some(key),
                    slot,
                };
                *len += 1;
            }
            Self::Table(t) => t.publish(key, pos, slot),
        }
    }
}

// Keep the most recently freed slot directly available. Replacing a
// name with a different one no longer allocates a one-element vector.
struct Vacancies {
    spare: u32,
    rest: Vec<u32>,
}

impl Vacancies {
    #[inline]
    fn len(&self) -> usize {
        self.rest.len() + usize::from(self.spare != GAP)
    }
    #[inline]
    fn last(&self) -> Option<&u32> {
        (self.spare != GAP).then_some(&self.spare)
    }
    #[inline]
    fn pop(&mut self) -> Option<u32> {
        let value = *self.last()?;
        self.spare = self.rest.pop().unwrap_or(GAP);
        Some(value)
    }
    #[inline]
    fn push(&mut self, value: u32) {
        if self.spare != GAP {
            self.rest.push(self.spare);
        }
        self.spare = value;
    }
    #[inline]
    fn prepare(&mut self, limit: u32) -> Result<(), Error> {
        if self.spare == GAP {
            return Ok(());
        }
        reserve_one(&mut self.rest, limit)
    }
}

struct Changes<'d> {
    free: Vacancies,
    tail: Tail<'d>,
}

impl<'d> Changes<'d> {
    fn new(order: &Order, width: usize) -> Result<Box<[Self; 1]>, Error> {
        let mut free = Vacancies {
            spare: GAP,
            rest: Vec::new(),
        };
        if order.gaps != 0 {
            if order.gaps > 1 {
                reserve(&mut free.rest, order.gaps as usize - 1)?;
            }
            match &order.sequence {
                Sequence::Recent { slots, used } => {
                    for &slot in &slots[*used as usize - order.gaps as usize..*used as usize] {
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
        let mut one = Vec::new();
        reserve(&mut one, 1)?;
        one.push(Self {
            free,
            tail: Tail::new(),
        });
        let Ok(block) = one.into_boxed_slice().try_into() else {
            unreachable!()
        };
        Ok(block)
    }

    fn retained_bytes(&self) -> usize {
        size_of::<Self>()
            + bytes(&self.free.rest)
            + match &self.tail {
                Tail::Small { .. } => 0,
                Tail::Table(t) => bytes(&t.entries) + bytes(&t.buckets),
            }
    }
}

struct Row<'d, C: Copy, const N: usize> {
    shape: u32,
    order: Order,
    len: u32,
    cells: Cells<C, N>,
    changes: Option<Box<[Changes<'d>; 1]>>,
}

impl<'d, C: Slot<'d>, const N: usize> Row<'d, C, N> {
    fn empty() -> Self {
        Self {
            shape: 0,
            order: Order::default(),
            len: 0,
            cells: Cells::new(C::EMPTY),
            changes: None,
        }
    }

    fn live(&self) -> usize {
        self.len as usize
            - self
                .changes
                .as_ref()
                .map_or(self.order.gaps as usize, |c| c[0].free.len())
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
    fn append(
        &mut self,
        limit: u32,
        v: Scalar<'d>,
        escapes: &mut Escapes<'d>,
    ) -> Result<(), Error> {
        let len = self.len as usize;
        self.cells.ensure_one(len, limit)?;
        let mut word = C::EMPTY;
        word.put(v, escapes)?;
        self.cells.push(len, word);
        self.len += 1;
        Ok(())
    }

    #[inline(never)]
    fn start_private(
        &mut self,
        key: Key<'d>,
        value: Scalar<'d>,
        limit: u32,
        escapes: &mut Escapes<'d>,
    ) -> Result<(), Error> {
        let mut edits = Changes::new(&self.order, self.len as usize)?;
        // The empty local tail always has room for its first entry.
        let slot = if let Some(i) = edits[0].free.pop() {
            self.write(i as usize, value, escapes)?;
            i
        } else {
            let i = self.len;
            self.append(limit, value, escapes)?;
            i
        };
        edits[0].tail.publish(key, 0, slot);
        self.changes = Some(edits);
        Ok(())
    }

    fn add_private(
        &mut self,
        key: Key<'d>,
        pos: usize,
        v: Scalar<'d>,
        limit: u32,
        escapes: &mut Escapes<'d>,
    ) -> Result<(), Error> {
        let edits = &mut self.changes.as_mut().expect("private order")[0];
        let bucket = edits.tail.prepare(key, pos)?;
        let slot = if let Some(&slot) = edits.free.last() {
            self.cells.slice_mut(self.len as usize)[slot as usize].put(v, escapes)?;
            edits.free.pop();
            slot
        } else {
            let slot = self.len;
            self.append(limit, v, escapes)?;
            slot
        };
        self.changes.as_mut().expect("private order")[0]
            .tail
            .publish(key, bucket, slot);
        Ok(())
    }
}

/// An arena of own data properties. N controls how many actual cells fit
/// inside the receiver. Zero leaves all nonempty value buffers on the heap.
/// Property limits count live fields, including private suffixes.
pub struct Objects<'d, L: Layout<'d>, const N: usize = 0> {
    layouts: Layouts<'d>,
    rows: Heap<'d, Row<'d, L::Cell, N>>,
    count: u32,
    escapes: Escapes<'d>,
}

struct Positions<'s, 'd> {
    names: &'s [Key<'d>],
    start: usize,
    end: usize,
    exclude: &'s [u32],
    log: core::slice::Iter<'s, u32>,
    tail: core::slice::Iter<'s, Entry<'d>>,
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

/// A read-only view with a checked receiver and a fixed key prefix.
pub struct Fields<'s, 'd, L: Layout<'d>> {
    order: &'s Order,
    names: &'s [Key<'d>],
    index: &'s Index,
    // Resolve the suffix representation once for a batch of reads.
    private: &'s [Entry<'d>],
    buckets: &'s [u32],
    live: usize,
    cells: &'s [L::Cell],
    escapes: &'s Escapes<'d>,
}

impl<'s, 'd, L: Layout<'d>> Fields<'s, 'd, L> {
    #[inline(always)]
    pub fn get(&self, key: Key<'d>) -> Result<Option<Scalar<'d>>, Error> {
        if let Some(pos) = self.index.find(self.names, key)
            && self.order.visible(pos)
        {
            return self.cells[pos].read(self.escapes).map(Some);
        }
        let Some(slot) = self.private_slot(key) else {
            return Ok(None);
        };
        self.cells[slot].read(self.escapes).map(Some)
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
            match &self.order.sequence {
                Sequence::Recent { slots, used } => {
                    out.end = if *used as usize == names.len() {
                        0
                    } else {
                        names.len()
                    };
                    out.exclude = &slots[..*used as usize];
                    out.log = slots[..*used as usize - self.order.gaps as usize].iter();
                }
                Sequence::Indexed(words) => out.log = words[names.len()..].iter(),
            }
        }
        out
    }

    #[inline]
    pub fn entries(
        &self,
    ) -> impl ExactSizeIterator<Item = Result<(Key<'d>, Scalar<'d>), Error>> + use<'s, 'd, L> {
        let (cells, escapes) = (self.cells, self.escapes);
        Entries {
            iter: self
                .positions()
                .map(move |(key, slot)| cells[slot].read(escapes).map(|v| (key, v))),
            left: self.live,
        }
    }
}

impl<'d, L: Layout<'d>, const N: usize> Objects<'d, L, N> {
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
            layouts: Layouts::new(limits)?,
            rows: domain.heap(limits.objects)?,
            count: 0,
            escapes: Escapes::new(domain, limits.escapes, L::Cell::PACKED)?,
        })
    }
    pub fn create(&mut self) -> Result<Local<'d>, Error> {
        self.rows.insert(Row::empty())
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
    pub fn retained_bytes(&self) -> usize {
        self.layouts.retained_bytes()
            + self.rows.retained_bytes()
            + self.escapes.retained_bytes()
            + self
                .rows
                .iter()
                .map(|(_, row)| {
                    row.order.retained_bytes()
                        + row.cells.retained_bytes()
                        + row.changes.as_ref().map_or(0, |c| c[0].retained_bytes())
                })
                .sum::<usize>()
    }

    #[inline]
    pub fn fields(&self, object: Local<'d>) -> Result<Fields<'_, 'd, L>, Error> {
        let row = self.rows.get(object).ok_or(Error::Invalid)?;
        let layout = &self.layouts.shapes[row.shape as usize];
        let index = &self.layouts.paths[layout.path as usize];
        let (private, buckets) = match row.changes.as_deref() {
            Some([c]) => match &c.tail {
                Tail::Small { entries, len } => (&entries[..*len as usize], &[][..]),
                Tail::Table(table) => (&table.entries[..], &table.buckets[..]),
            },
            None => (&[][..], &[][..]),
        };
        // A reused cell can hold a different private name. Gaps count
        // hidden prefix names independently of the cell free list.
        let width = if row.order.gaps == layout.len {
            0
        } else {
            layout.len as usize
        };
        Ok(Fields {
            order: &row.order,
            names: &index.keys[..width],
            index: &index.by_key,
            private,
            buckets,
            live: row.live(),
            cells: row.cells.slice(row.len as usize),
            escapes: &self.escapes,
        })
    }
    pub fn get(&self, object: Local<'d>, key: Key<'d>) -> Result<Option<Scalar<'d>>, Error> {
        self.fields(object)?.get(key)
    }
    pub fn keys(&self, object: Local<'d>) -> Result<impl Iterator<Item = Key<'d>> + '_, Error> {
        Ok(self.fields(object)?.positions().map(|(key, _)| key))
    }
    /// Non-index strings first, then symbols, each in insertion order.
    pub fn own_keys(&self, object: Local<'d>) -> Result<impl Iterator<Item = Key<'d>> + '_, Error> {
        let fields = self.fields(object)?;
        Ok(fields
            .positions()
            .filter(|(k, _)| !k.is_symbol())
            .chain(fields.positions().filter(|(k, _)| k.is_symbol()))
            .map(|(k, _)| k))
    }

    #[inline]
    pub fn set(&mut self, object: Local<'d>, key: Key<'d>, value: Scalar<'d>) -> Result<(), Error> {
        let row = self.rows.get_mut(object).ok_or(Error::Invalid)?;
        let limit = self.layouts.limits.properties;
        let from = row.shape;
        let layout = &self.layouts.shapes[from as usize];
        let width = layout.len as usize;
        if let Some([c]) = row.changes.as_deref() {
            let (pos, found) = c.tail.probe(key);
            if let Some(slot) = found {
                return row.write(slot as usize, value, &mut self.escapes);
            }
            if row.order.gaps != layout.len
                && let Some(i) = self.layouts.paths[layout.path as usize].find_prefix(key, width)
                && row.order.visible(i)
            {
                return row.write(i, value, &mut self.escapes);
            }
            if self.count == limit {
                return Err(Error::Limit);
            }
            row.add_private(key, pos, value, limit, &mut self.escapes)?;
        } else if !row.order.original() {
            if let Some(i) = self.layouts.paths[layout.path as usize].find_prefix(key, width) {
                if row.order.visible(i) {
                    return row.write(i, value, &mut self.escapes);
                }
                if self.count == limit {
                    return Err(Error::Limit);
                }
                row.write(i, value, &mut self.escapes)?;
                row.order.restore(width, i);
            } else {
                if self.count == limit {
                    return Err(Error::Limit);
                }
                row.start_private(key, value, limit, &mut self.escapes)?;
            }
        } else if let Edges::Local {
            key: Some(name),
            next,
            removed: u32::MAX,
            ..
        } = layout.edges
            && name == key
        {
            if self.count == limit {
                return Err(Error::Limit);
            }
            row.append(limit, value, &mut self.escapes)?;
            row.shape = next;
        } else {
            if width != 0
                && let Some(i) = self.layouts.paths[layout.path as usize].find_prefix(key, width)
            {
                return row.write(i, value, &mut self.escapes);
            }
            if self.count == limit {
                return Err(Error::Limit);
            }
            match self.layouts.transition(from, key, None) {
                Ok(next) => {
                    row.append(limit, value, &mut self.escapes)?;
                    row.shape = self.layouts.publish(from, key, next, None);
                }
                Err(Error::Limit) => {
                    row.start_private(key, value, limit, &mut self.escapes)?;
                }
                Err(error) => return Err(error),
            }
        }
        self.count += 1;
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
        let mut changes = Changes::new(&next.order, 0)?;
        let tail = &mut changes[0].tail;
        tail.reserve_initial(remaining)?;
        let fields = self.fields(object)?;
        for (name, src) in fields.positions() {
            if src == slot {
                continue;
            }
            next.cells.push(next.len as usize, fields.cells[src]);
            let pos = tail.probe(name).0;
            tail.publish(name, pos, next.len);
            next.len += 1;
        }
        next.changes = Some(changes);
        let row = self.rows.get_mut(object).expect("live receiver");
        row.write(slot, Scalar::Undefined, &mut self.escapes)?;
        *row = next;
        Ok(())
    }

    #[inline]
    pub fn delete(&mut self, object: Local<'d>, key: Key<'d>) -> Result<bool, Error> {
        let row = self.rows.get_mut(object).ok_or(Error::Invalid)?;
        let layout = &self.layouts.shapes[row.shape as usize];
        let width = layout.len as usize;
        let edits = row.changes.as_deref().map(|[c]| c);
        let (bucket, private) = edits.map_or((0, None), |c| c.tail.probe(key));
        let slot = if let Some(slot) = private {
            slot as usize
        } else {
            if row.order.gaps == layout.len {
                return Ok(false);
            }
            let Some(i) = self.layouts.paths[layout.path as usize].find_prefix(key, width) else {
                return Ok(false);
            };
            if !row.order.visible(i) {
                return Ok(false);
            }
            i
        };
        let remaining = row.live() - 1;
        if remaining == 0 {
            row.write(slot, Scalar::Undefined, &mut self.escapes)?;
            *row = Row::empty();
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
            row.shape = parent;
        } else {
            if let Some([c]) = row.changes.as_deref_mut() {
                c.free.prepare(self.layouts.limits.properties)?;
            }
            if private.is_none() {
                row.order.prepare_hide(width, slot)?;
            }
            row.write(slot, Scalar::Undefined, &mut self.escapes)?;
            if private.is_none() {
                row.order.hide(width, slot);
            }
            if let Some([c]) = row.changes.as_deref_mut() {
                if private.is_some() {
                    c.tail.remove(bucket);
                }
                c.free.push(slot as u32);
            }
        }
        self.count -= 1;
        Ok(true)
    }

    /// Compact order metadata once for repeated enumeration. No value, key
    /// or reference is copied. The read borrow prevents edits during the scan.
    pub fn linearize(&mut self) -> LinearScan<'_, 'd, L, N> {
        self.rows.retain_mut(|_, row| {
            if let Sequence::Indexed(words) = &mut row.order.sequence {
                let width = self.layouts.shapes[row.shape as usize].len as usize;
                if words.len() != width * 2 - row.order.gaps as usize {
                    Order::pack(words, width);
                }
            }
            true
        });
        LinearScan(self)
    }

    pub fn remove(&mut self, object: Local<'d>) -> Result<(), Error> {
        let row = self.rows.get_mut(object).ok_or(Error::Invalid)?;
        for cell in row.cells.slice_mut(row.len as usize) {
            cell.put(Scalar::Undefined, &mut self.escapes)?;
        }
        self.count -= row.live() as u32;
        self.rows.remove(object);
        Ok(())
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
            if let Some([c]) = row.changes.as_deref() {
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
pub struct LinearScan<'s, 'd, L: Layout<'d>, const N: usize>(&'s Objects<'d, L, N>);

impl<'d, L: Layout<'d>, const N: usize> LinearScan<'_, 'd, L, N> {
    #[inline]
    pub fn try_for_each(
        &self,
        id: Local<'d>,
        mut visit: impl FnMut(Key<'d>, Scalar<'d>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let store = self.0;
        let row = store.rows.get(id).ok_or(Error::Invalid)?;
        let prefix = &store.layouts.shapes[row.shape as usize];
        let names = &store.layouts.paths[prefix.path as usize].keys[..prefix.len as usize];
        let cells = row.cells.slice(row.len as usize);
        let slots = match &row.order.sequence {
            Sequence::Indexed(words) => &words[names.len()..],
            Sequence::Recent { slots, used } => {
                let moved = &slots[..*used as usize];
                if moved.len() != names.len() {
                    for (i, (&name, &cell)) in names.iter().zip(cells).enumerate() {
                        if !moved.contains(&(i as u32)) {
                            visit(name, cell.read(&store.escapes)?)?;
                        }
                    }
                }
                &moved[..moved.len() - row.order.gaps as usize]
            }
        };
        // Use a common bound for the key and its cell. Load two independent
        // positions together, but decode and call the visitor strictly in order.
        let prefix_cells = &cells[..names.len()];
        let (pairs, last) = slots.as_chunks::<2>();
        for &[a, b] in pairs {
            let (i, j) = (a as usize, b as usize);
            let (first, second) = (names[i], names[j]);
            let (left, right) = (prefix_cells[i], prefix_cells[j]);
            visit(first, left.read(&store.escapes)?)?;
            visit(second, right.read(&store.escapes)?)?;
        }
        if let &[i] = last {
            let pos = i as usize;
            visit(names[pos], prefix_cells[pos].read(&store.escapes)?)?;
        }
        if let Some([c]) = row.changes.as_deref() {
            for entry in c.tail.entries() {
                if let Some(k) = entry.name {
                    visit(k, cells[entry.slot as usize].read(&store.escapes)?)?;
                }
            }
        }
        Ok(())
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
            for i in 0..2 {
                store.delete(row, keys[i]).unwrap();
                store.set(row, keys[4 + i], Scalar::Bool(true)).unwrap();
                let record = store.rows.get(row).unwrap();
                let edits = &record.changes.as_ref().unwrap()[0];
                assert_eq!(edits.free.len(), 0);
                assert_eq!(edits.free.rest.capacity(), 0);
                assert!(matches!(edits.tail, Tail::Small { .. }));
                assert_eq!(edits.tail.entries()[i].slot as usize, i);
                assert_eq!(store.retained_bytes(), before + size_of::<Changes<'_>>());
            }
            store.delete(row, keys[2]).unwrap();
            store.set(row, keys[6], Scalar::Null).unwrap();
            assert!(matches!(
                store.rows.get(row).unwrap().changes.as_ref().unwrap()[0].tail,
                Tail::Table(_)
            ));
            assert!(store.keys(row).unwrap().eq(keys[3..7].iter().copied()));
        });
    }

    #[test]
    fn order_log_growth_preserves_the_vacant_bucket_and_live_slots() {
        with_domain(NonZeroU64::MIN, |d| {
            let mut names = d.heap(6).unwrap();
            let mut table = Table::default();
            let mut keys = Vec::new();
            table.entries.try_reserve_exact(4).unwrap();
            table.buckets.resize(8, 0);
            for slot in 0..4 {
                let name = Key::atom(names.insert(()).unwrap());
                keys.push(name);
                table.publish(name, table.probe(name).0, slot);
            }
            let extra = Key::atom(names.insert(()).unwrap());
            let pos = table.probe(extra).0;
            let buckets = table.buckets.clone();
            assert_eq!(table.prepare(extra, pos), Ok(pos));
            assert_eq!(table.buckets, buckets);
            table.publish(extra, pos, 4);
            for (slot, key) in keys.into_iter().chain([extra]).enumerate() {
                assert_eq!(table.probe(key).1, Some(slot as u32));
            }
        });
    }
}
