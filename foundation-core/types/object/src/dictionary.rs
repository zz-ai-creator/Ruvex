//! Insertion-ordered private dictionaries for independent property edits.
//!
//! Uses the same canonical key and value contracts as [shared layouts](super).
//! There is no public slot identity. Only live names are retained. Receivers
//! have independent probe tables and share the store's value and link capacity.
//! The caller chooses the storage contract explicitly at construction.

use super::{Index, Key, Root, bytes, reserve};
use crate::{
    identity::{Domain, Error, Heap, Local, SLOTS},
    value::{Column, Layout, Scalar},
};
use alloc::vec::Vec;

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub objects: u32,
    /// Live properties across all receivers, including undefined values.
    pub properties: u32,
    /// Simultaneously live conflicting numeric payloads.
    pub escapes: u32,
}

// Only buckets use one-based slots, reserving zero for an empty bucket.
// All order and free-list links use direct indices, including row endpoints.
const END: u32 = u32::MAX;

// The same index addresses both the order link and its value column slot.
// A live link points one position back and two positions ahead. A vacant
// link owns no name or value and uses ahead for the store free list.
struct Link<'d> {
    key: Option<Key<'d>>,
    prev: u32,
    ahead: u32,
}

// Two interleaved forward chains keep consecutive loads independent.
// Both slots are END at exhaustion, and the last entry has second = END.
#[derive(Clone, Copy)]
struct Cursor {
    first: u32,
    second: u32,
}
impl Cursor {
    const EMPTY: Self = Self {
        first: END,
        second: END,
    };

    #[inline]
    fn advance(&mut self, link: &Link<'_>) {
        self.first = self.second;
        self.second = link.ahead;
    }
}

// A small index fits in the space of a Vec. Slot numbers are one-based.
// Compaction only moves slots downward. Growth must widen the index before
// publishing a slot that cannot fit, even when the row has few names.
const LOCAL_SLOTS: usize = if usize::BITS >= 64 { 8 } else { 4 };
enum Slots {
    Small([u16; LOCAL_SLOTS]),
    Spilled(Vec<u32>),
}
impl Default for Slots {
    fn default() -> Self {
        Self::Small([0; LOCAL_SLOTS])
    }
}
impl Slots {
    #[inline]
    fn len(&self) -> usize {
        match self {
            Self::Small(_) => LOCAL_SLOTS,
            Self::Spilled(v) => v.len(),
        }
    }
    #[inline]
    fn at(&self, i: usize) -> u32 {
        match self {
            Self::Small(a) => u32::from(a[i]),
            Self::Spilled(v) => v[i],
        }
    }
    #[inline]
    fn put(&mut self, i: usize, slot: u32) {
        match self {
            Self::Small(a) => a[i] = u16::try_from(slot).expect("narrow slot"),
            Self::Spilled(v) => v[i] = slot,
        }
    }
    fn retained_bytes(&self) -> usize {
        match self {
            Self::Small(_) => 0,
            Self::Spilled(v) => bytes(v),
        }
    }
}
struct Row {
    buckets: Slots,
    start: Cursor,
    tail: u32,
    len: u32,
    // Valid only through LinearScan. Recomputed for all rows on acquisition.
    linear: bool,
    // True guarantees there are no atoms. Deletions need no maintenance:
    // a false negative only costs the normal enumeration pass. Reset at
    // the first insertion into an empty row.
    symbols_only: bool,
    shift: u8,
}

impl Default for Row {
    fn default() -> Self {
        Self {
            buckets: Slots::default(),
            start: Cursor::EMPTY,
            tail: END,
            len: 0,
            linear: false,
            symbols_only: false,
            shift: ((LOCAL_SLOTS - 1) as u64).leading_zeros() as u8,
        }
    }
}

#[inline]
fn index(slot: u32) -> usize {
    slot as usize - 1
}

fn vacant(buckets: &Slots, mut pos: usize) -> usize {
    while buckets.at(pos) != 0 {
        pos = (pos + 1) & (buckets.len() - 1);
    }
    pos
}

impl Row {
    // For the entry preceded by prev, its immediate successor is stored
    // two positions ahead of prev. At the head the row supplies this link.
    #[inline]
    fn successor(&self, links: &[Link<'_>], prev: u32) -> u32 {
        if prev == END {
            self.start.second
        } else {
            links[prev as usize].ahead
        }
    }

    #[inline]
    fn set_successor(&mut self, links: &mut [Link<'_>], prev: u32, next: u32) {
        if prev == END {
            self.start.second = next;
        } else {
            links[prev as usize].ahead = next;
        }
    }

    // Repair both references to a relocated or removed entry. Removal
    // connects its two neighbors and also shifts the second forward chain.
    #[inline]
    fn redirect(&mut self, links: &mut [Link<'_>], slot: u32, relocated: bool) {
        let Link { prev, ahead, .. } = links[slot as usize];
        let next = self.successor(links, prev);
        let (forward, backward) = if relocated {
            (slot, slot)
        } else {
            self.set_successor(links, prev, ahead);
            (next, prev)
        };
        if prev == END {
            self.start.first = forward;
        } else {
            let before = links[prev as usize].prev;
            self.set_successor(links, before, forward);
        }
        if next == END {
            self.tail = backward;
        } else {
            links[next as usize].prev = backward;
        }
    }

    #[inline]
    fn order<'a, 'd>(
        &'a self,
        links: &'a [Link<'d>],
    ) -> impl ExactSizeIterator<Item = (usize, Key<'d>)> + 'a {
        let mut cursor = self.start;
        (0..self.len).map(move |_| {
            let i = cursor.first as usize;
            let link = &links[i];
            cursor.advance(link);
            (i, link.key.expect("linked name"))
        })
    }

    // Return both the probe position and its slot. On a miss an insertion
    // can reuse the probe position unless it must first resize the table.
    #[inline]
    fn locate<'d>(&self, links: &[Link<'d>], key: Key<'d>) -> (usize, u32) {
        self.probe(links).locate(key)
    }

    #[inline]
    fn probe<'s, 'd>(&'s self, links: &'s [Link<'d>]) -> Probe<'s, 'd> {
        Probe {
            buckets: &self.buckets,
            shift: self.shift,
            links,
        }
    }

    // Only the index moves. Iteration order and values keep their positions.
    // Allocate before editing so a failed shrink cannot delete a property.
    #[inline(never)]
    fn resize(&mut self, links: &[Link<'_>], capacity: usize) -> Result<(), Error> {
        debug_assert!(capacity.is_power_of_two() && capacity > self.len as usize);
        let mut buckets =
            if capacity <= LOCAL_SLOTS && self.order(links).all(|(i, _)| i < u16::MAX as usize) {
                Slots::default()
            } else {
                let mut space = Vec::new();
                reserve(&mut space, capacity)?;
                space.resize(capacity, 0);
                Slots::Spilled(space)
            };
        let capacity = buckets.len();
        let shift = ((capacity - 1) as u64).leading_zeros() as u8;
        for (i, key) in self.order(links) {
            buckets.put(vacant(&buckets, key.start(shift)), i as u32 + 1);
        }
        self.buckets = buckets;
        self.shift = shift;
        Ok(())
    }

    // Repair a linear-probe cluster, including clusters across the mask.
    // Move a slot precisely when the hole is on its path from home.
    fn erase(&mut self, links: &[Link<'_>], mut hole: usize) {
        let buckets = &mut self.buckets;
        let mask = buckets.len() - 1;
        let mut pos = (hole + 1) & mask;
        while buckets.at(pos) != 0 {
            let slot = buckets.at(pos);
            let home = links[index(slot)]
                .key
                .expect("indexed name")
                .start(self.shift);
            if (hole.wrapping_sub(home) & mask) < (pos.wrapping_sub(home) & mask) {
                buckets.put(hole, slot);
                hole = pos;
            }
            pos = (pos + 1) & mask;
        }
        buckets.put(hole, 0);
    }
}

// The borrow ends before any insertion. Neither a table pointer nor a slot
// survives a rehash, removal, or column growth across this boundary.
struct Probe<'s, 'd> {
    buckets: &'s Slots,
    links: &'s [Link<'d>],
    shift: u8,
}
impl<'d> Probe<'_, 'd> {
    #[inline]
    fn locate(&self, key: Key<'d>) -> (usize, u32) {
        let buckets = self.buckets;
        let mut pos = key.start(self.shift);
        loop {
            let slot = buckets.at(pos);
            if slot == 0 || self.links[index(slot)].key == Some(key) {
                return (pos, slot);
            }
            pos = (pos + 1) & (buckets.len() - 1);
        }
    }
    #[inline]
    // Select the index width once for a read-only probe. Edits use locate
    // because their index can change representation between assignments.
    fn lookup(&self, key: Key<'d>) -> (usize, u32) {
        #[inline(always)]
        fn find<'d, T: Copy + Into<u32>>(
            buckets: &[T],
            links: &[Link<'d>],
            key: Key<'d>,
            mut pos: usize,
        ) -> (usize, u32) {
            loop {
                let slot = buckets[pos].into();
                if slot == 0 || links[index(slot)].key == Some(key) {
                    return (pos, slot);
                }
                pos = (pos + 1) & (buckets.len() - 1);
            }
        }
        let pos = key.start(self.shift);
        match self.buckets {
            Slots::Small(ids) => find(ids, self.links, key, pos),
            Slots::Spilled(ids) => find(ids, self.links, key, pos),
        }
    }
}

/// Exclusive maintenance has finished. Borrowing the store prevents edits
/// until the final traversal. No auxiliary field buffer is retained.
pub struct LinearScan<'s, 'd, L: Layout<'d>>(&'s Dictionary<'d, L>);
impl<'d, L: Layout<'d>> LinearScan<'_, 'd, L> {
    /// Visit keys in raw insertion order without reading the value column.
    /// This preserves the order of Dictionary::keys, including symbols.
    /// A visitor error stops traversal immediately.
    #[inline]
    pub fn try_for_each_key(
        &self,
        object: Local<'d>,
        mut visit: impl FnMut(Key<'d>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let fields = self.0.fields(object)?;
        let row = fields.row;
        if row.len == 0 {
            return Ok(());
        }
        if row.linear {
            let start = row.start.first as usize;
            for link in &fields.links[start..start + row.len as usize] {
                visit(link.key.expect("live name"))?;
            }
        } else {
            for (_, key) in row.order(fields.links) {
                visit(key)?;
            }
        }
        Ok(())
    }

    /// Visit the current fields in insertion order, reading contiguous rows
    /// as two slices. A fragmented row follows the same links as entries().
    #[inline]
    pub fn try_for_each(
        &self,
        object: Local<'d>,
        mut visit: impl FnMut(Key<'d>, Scalar<'d>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let fields = self.0.fields(object)?;
        if fields.row.linear && fields.row.len != 0 {
            let start = fields.row.start.first as usize;
            let range = start..start + fields.row.len as usize;
            for (link, word) in fields.links[range.clone()]
                .iter()
                .zip(fields.values.range(range))
            {
                visit(link.key.expect("live name"), word?)?;
            }
        } else {
            for item in fields.entries() {
                let (key, value) = item?;
                visit(key, value)?;
            }
        }
        Ok(())
    }
}

/// A checked, immutable view of a single receiver.
pub struct Fields<'s, 'd, L: Layout<'d>> {
    row: &'s Row,
    links: &'s [Link<'d>],
    values: &'s Column<'d, L>,
}

impl<'d, L: Layout<'d>> Fields<'_, 'd, L> {
    /// Select by insertion position from the nearer end, without allocating.
    /// Only the selected value is decoded. An out-of-range index yields None.
    #[inline]
    pub fn entry_at(&self, position: usize) -> Result<Option<(Key<'d>, Scalar<'d>)>, Error> {
        if position >= self.row.len as usize {
            return Ok(None);
        }
        let distance = self.row.len as usize - 1 - position;
        let mut slot;
        if position / 2 <= distance {
            slot = if position.is_multiple_of(2) {
                self.row.start.first
            } else {
                self.row.start.second
            };
            for _ in 0..position / 2 {
                slot = self.links[slot as usize].ahead;
            }
        } else {
            slot = self.row.tail;
            for _ in 0..distance {
                slot = self.links[slot as usize].prev;
            }
        }
        let index = slot as usize;
        Ok(Some((
            self.links[index].key.expect("linked name"),
            self.values.get(index)?,
        )))
    }

    #[inline]
    pub fn entries(
        &self,
    ) -> impl ExactSizeIterator<Item = Result<(Key<'d>, Scalar<'d>), Error>> + '_ {
        self.row
            .order(self.links)
            .map(move |(i, key)| self.values.get(i).map(|value| (key, value)))
    }

    #[inline]
    pub fn get(&self, key: Key<'d>) -> Result<Option<Scalar<'d>>, Error> {
        match self.row.probe(self.links).lookup(key).1 {
            0 => Ok(None),
            slot => self.values.get(index(slot)).map(Some),
        }
    }
}

pub struct Dictionary<'d, L: Layout<'d>> {
    rows: Heap<'d, Row>,
    space: Space<'d, L>,
}

struct Space<'d, L: Layout<'d>> {
    links: Vec<Link<'d>>,
    values: Column<'d, L>,
    free: u32,
    count: u32,
    limit: u32,
    extra_slots: u32,
}

/// A prepared insertion-order traversal. Only keys are projected. Each
/// traversal reads the current value column. The exclusive borrow prevents
/// structural edits, compaction and reuse until the scan is dropped.
pub struct Scan<'s, 'd, L: Layout<'d>, T> {
    store: &'s mut Dictionary<'d, L>,
    order: super::projection::Projection<(u32, T)>,
}

/// A borrowed row of a prepared scan, including empty receivers.
pub struct ScanRow<'s, 'd, L: Layout<'d>, T> {
    values: &'s Column<'d, L>,
    fields: &'s [(u32, T)],
}

impl<'d, L: Layout<'d>, T> ScanRow<'_, 'd, L, T> {
    /// The token is fixed at preparation. Only reading the live value
    /// can fail, so an error remains associated with its projected key.
    #[inline]
    pub fn entries(&self) -> impl ExactSizeIterator<Item = (&T, Result<Scalar<'d>, Error>)> {
        self.fields
            .iter()
            .map(|(slot, token)| (token, self.values.get(*slot as usize)))
    }
}

impl<'d, L: Layout<'d>, T> Scan<'_, 'd, L, T> {
    /// Update an existing field without changing its position. A missing
    /// name returns false. The receiver need not be part of the selection.
    pub fn replace(
        &mut self,
        object: Local<'d>,
        key: Key<'d>,
        value: Scalar<'d>,
    ) -> Result<bool, Error> {
        self.store.edit(object)?.replace(key, value)
    }

    #[inline]
    pub fn for_each_row(&self, mut visit: impl FnMut(ScanRow<'_, 'd, L, T>)) {
        let values = &self.store.space.values;
        self.order
            .for_each_row(|fields| visit(ScanRow { values, fields }));
    }

    /// Release the store and discard every projected token. Keep only
    /// empty storage within the caller's byte ceiling and the original
    /// row and entry limits. Oversized buffers are dropped.
    pub fn recycle(mut self, max_bytes: usize) -> Option<ScanBuffer<T>> {
        if self.retained_bytes() > max_bytes {
            return None;
        }
        self.order.clear();
        Some(ScanBuffer(self.order))
    }

    /// Additional storage excluding allocations owned by projected tokens.
    pub fn retained_bytes(&self) -> usize {
        self.order.retained_bytes()
    }
}

/// Empty storage for rebuilding an ordered scan. No previous slot,
/// projected token or receiver is reused. Errors release the buffer.
pub struct ScanBuffer<T>(super::projection::Projection<(u32, T)>);

impl<T> ScanBuffer<T> {
    pub fn prepare<'s, 'd, L: Layout<'d>>(
        self,
        store: &'s mut Dictionary<'d, L>,
        objects: &[Local<'d>],
        mut token: impl FnMut(Key<'d>) -> Result<T, Error>,
    ) -> Result<Scan<'s, 'd, L, T>, Error> {
        let mut order = self.0;
        for &id in objects {
            let row = store.rows.get(id).ok_or(Error::Invalid)?;
            order.append(
                row.order(&store.space.links)
                    .map(|(i, key)| Ok((i as u32, token(key)?))),
            )?;
        }
        Ok(Scan { store, order })
    }
}

impl<'d, L: Layout<'d>> Dictionary<'d, L> {
    /// Prepare repeated scans with a caller-specified entry budget. Duplicate
    /// receivers count each time. The token callback runs once per occurrence
    /// and must supply stable metadata for the duration of the scan.
    /// Callback side effects are not rolled back on error.
    pub fn prepare_scan<T>(
        &mut self,
        objects: &[Local<'d>],
        entries: usize,
        token: impl FnMut(Key<'d>) -> Result<T, Error>,
    ) -> Result<Scan<'_, 'd, L, T>, Error> {
        ScanBuffer(super::projection::Projection::new(objects.len(), entries)?)
            .prepare(self, objects, token)
    }

    /// Fold independent rows without allocating or copying a field buffer.
    /// Every receiver is checked before the first callback. Insertion order
    /// is preserved within each row, including duplicate receivers. Calls
    /// across rows interleave, so use independent accumulators and avoid
    /// observable cross-row effects. Errors do not roll back callbacks.
    #[inline]
    pub fn reduce_rows<const N: usize, T: Copy>(
        &self,
        objects: [Local<'d>; N],
        initial: T,
        mut step: impl FnMut(T, Key<'d>, Scalar<'d>) -> T,
    ) -> Result<[T; N], Error> {
        let mut cursors = [Cursor::EMPTY; N];
        let mut n = usize::MAX;
        for (i, id) in objects.into_iter().enumerate() {
            let r = self.rows.get(id).ok_or(Error::Invalid)?;
            cursors[i] = r.start;
            n = n.min(r.len as usize);
        }
        let mut state = [initial; N];
        if N == 0 {
            return Ok(state);
        }
        for _ in 0..n {
            for i in 0..N {
                let pos = cursors[i].first as usize;
                let link = &self.space.links[pos];
                cursors[i].advance(link);
                let value = self.space.values.get(pos)?;
                state[i] = step(state[i], link.key.expect("live name"), value);
            }
        }
        for i in 0..N {
            while cursors[i].first != END {
                let pos = cursors[i].first as usize;
                let link = &self.space.links[pos];
                cursors[i].advance(link);
                state[i] = step(
                    state[i],
                    link.key.expect("live name"),
                    self.space.values.get(pos)?,
                );
            }
        }
        Ok(state)
    }

    pub fn required_owners(limits: Limits) -> usize {
        1 + Column::<L>::required_owners(limits.escapes)
    }

    pub fn new(domain: &mut Domain<'d>, limits: Limits) -> Result<Self, Error> {
        if limits.objects > SLOTS
            || limits.escapes > SLOTS
            || domain.remaining_owners() < Self::required_owners(limits)
        {
            return Err(Error::Limit);
        }
        Ok(Self {
            rows: domain.heap(limits.objects)?,
            space: Space {
                links: Vec::new(),
                values: Column::new(domain, 0, 0, limits.escapes)?,
                free: END,
                count: 0,
                extra_slots: 0,
                limit: limits.properties,
            },
        })
    }

    /// Permit one additional doubling per automatic growth of the shared
    /// link and value buffers once they span at least 16 KiB. The allowance
    /// bounds the extra requested bytes above ordinary doubling per growth,
    /// not total store memory or allocator overhead. Zero is the default.
    /// Changing the allowance never shrinks existing capacity. Use trim to
    /// release unused space. Explicit reservations are unaffected.
    pub fn set_growth_allowance(&mut self, bytes: usize) {
        let pair = size_of::<Link<'d>>() + size_of::<L::Cell>();
        self.space.extra_slots = (bytes / pair).min(self.space.limit as usize) as u32;
    }

    /// Reserve shared storage for a target total of live properties.
    /// This leaves per-object indices and insertion order unchanged.
    pub fn reserve_properties(&mut self, total: usize) -> Result<(), Error> {
        if total > self.space.limit as usize {
            return Err(Error::Limit);
        }
        reserve(&mut self.space.links, total)?;
        self.space.values.reserve_cells(total)
    }

    pub fn create(&mut self) -> Result<Local<'d>, Error> {
        self.rows.insert(Row::default())
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
    pub fn property_count(&self) -> usize {
        self.space.count as usize
    }
    pub fn escapes(&self) -> usize {
        self.space.values.escapes()
    }
    pub fn reclaim_escapes(&mut self, domain: &mut Domain<'d>) -> Result<u32, Error> {
        self.space.values.reclaim_escapes(domain)
    }
    pub fn refresh_escapes(&mut self, domain: &mut Domain<'d>) -> Result<bool, Error> {
        self.space.values.refresh_escapes(domain)
    }

    /// Raw insertion order, without sorting the two name families.
    pub fn keys(
        &self,
        object: Local<'d>,
    ) -> Result<impl ExactSizeIterator<Item = Key<'d>> + '_, Error> {
        Ok(self
            .rows
            .get(object)
            .ok_or(Error::Invalid)?
            .order(&self.space.links)
            .map(|(_, key)| key))
    }

    /// Named atoms followed by symbols, both in insertion order.
    pub fn own_keys(&self, object: Local<'d>) -> Result<impl Iterator<Item = Key<'d>> + '_, Error> {
        let row = self.rows.get(object).ok_or(Error::Invalid)?;
        let links = &self.space.links;
        // Walk atoms once. Defer symbols until no atom remains and skip
        // the entire atom-only prefix on the second pass.
        let (mut atoms, mut symbols) = if row.symbols_only {
            (Cursor::EMPTY, row.start)
        } else {
            (row.start, Cursor::EMPTY)
        };
        Ok(core::iter::from_fn(move || {
            while atoms.first != END {
                let current = atoms;
                let link = &links[current.first as usize];
                atoms.advance(link);
                let key = link.key.expect("live name");
                if !key.is_symbol() {
                    return Some(key);
                }
                if symbols.first == END {
                    symbols = current;
                }
            }
            while symbols.first != END {
                let link = &links[symbols.first as usize];
                symbols.advance(link);
                let key = link.key.expect("live name");
                if key.is_symbol() {
                    return Some(key);
                }
            }
            None
        }))
    }

    #[inline]
    pub fn fields(&self, object: Local<'d>) -> Result<Fields<'_, 'd, L>, Error> {
        Ok(Fields {
            row: self.rows.get(object).ok_or(Error::Invalid)?,
            links: &self.space.links,
            values: &self.space.values,
        })
    }

    #[inline]
    pub fn get(&self, object: Local<'d>, key: Key<'d>) -> Result<Option<Scalar<'d>>, Error> {
        self.fields(object)?.get(key)
    }

    /// Validate the receiver once. A mutable borrow prevents removal or
    /// rebinding of this receiver throughout a batch of arbitrary edits.
    #[inline]
    pub fn edit(&mut self, object: Local<'d>) -> Result<Edit<'_, 'd, L>, Error> {
        Ok(Edit {
            row: self.rows.get_mut(object).ok_or(Error::Invalid)?,
            space: &mut self.space,
        })
    }

    #[inline(always)]
    pub fn set(&mut self, object: Local<'d>, key: Key<'d>, value: Scalar<'d>) -> Result<(), Error> {
        self.edit(object)?.set(key, value)
    }

    #[inline]
    pub fn delete(&mut self, object: Local<'d>, key: Key<'d>) -> Result<bool, Error> {
        self.edit(object)?.delete(key)
    }

    /// Recycle every property without rebuilding or rehashing the index.
    pub fn remove(&mut self, object: Local<'d>) -> Result<(), Error> {
        let row = self.rows.get(object).ok_or(Error::Invalid)?;
        let mut cursor = row.start;
        while cursor.first != END {
            let slot = cursor.first;
            let i = slot as usize;
            self.space.values.set(i, Scalar::Undefined)?;
            cursor.advance(&self.space.links[i]);
            self.space.links[i] = Link {
                key: None,
                prev: END,
                ahead: self.space.free,
            };
            self.space.free = slot;
        }
        self.space.count -= row.len;
        self.rows.remove(object);
        Ok(())
    }

    /// Reorder each contiguous set of slots in place. Fragmented rows keep
    /// their linked traversal. No allocation or ownership changes.
    pub fn linearize(&mut self) -> LinearScan<'_, 'd, L> {
        let space = &mut self.space;
        self.rows.retain_mut(|_, row| {
            row.linear = row.len < 2;
            if row.linear {
                return true;
            }
            // A contiguous row of distinct slots spans exactly len - 1.
            // Reject fragmentation as soon as any pair exceeds that span.
            let head = row.start.first;
            if row.tail.abs_diff(head) >= row.len {
                return true;
            }
            // Check both forward chains in physical order. The final
            // two links have no successor two positions ahead.
            if row.tail.checked_sub(head) == Some(row.len - 1)
                && row.start.second == head + 1
                && space.links[head as usize..row.tail as usize - 1]
                    .iter()
                    .zip(head + 2..)
                    .all(|(link, ahead)| link.ahead == ahead)
            {
                row.linear = true;
                return true;
            }
            // Include both endpoints before walking the interior. If the
            // span never exceeds len - 1, every position must be occupied.
            let mut lo = head.min(row.tail);
            let mut hi = head.max(row.tail);
            let mut cursor = row.start;
            while cursor.second != row.tail {
                lo = lo.min(cursor.second);
                hi = hi.max(cursor.second);
                if hi - lo >= row.len {
                    return true;
                }
                cursor.advance(&space.links[cursor.first as usize]);
            }
            // A full interval belongs to this row alone. Borrow predecessor
            // fields as permutation targets until links are restored.
            let mut cursor = row.start;
            for target in lo..=hi {
                let link = &mut space.links[cursor.first as usize];
                link.prev = target;
                cursor.advance(link);
            }
            for pos in 0..row.buckets.len() {
                let slot = row.buckets.at(pos);
                if slot != 0 {
                    row.buckets.put(pos, space.links[index(slot)].prev + 1);
                }
            }
            for i in lo..=hi {
                let j = i as usize;
                while space.links[j].prev != i {
                    let target = space.links[j].prev as usize;
                    space.links.swap(j, target);
                    space.values.swap(j, target).expect("live columns");
                }
                space.links[j].prev = if i == lo { END } else { i - 1 };
                space.links[j].ahead = if hi - i < 2 { END } else { i + 2 };
            }
            row.start = Cursor {
                first: lo,
                second: lo + 1,
            };
            row.tail = hi;
            row.linear = true;
            true
        });
        LinearScan(self)
    }

    /// Move live fields into a dense prefix at an explicit maintenance point.
    /// This preserves all receiver identities, key order and raw numeric bits.
    /// No allocation, hashing or value decoding is required. Returns the number
    /// of vacant positions removed from future scans. Capacity stays reusable.
    ///
    /// Work is linear in the allocated receiver slots, their bucket counts and
    /// the number of live fields. Use after large deletions, outside edits.
    pub fn compact(&mut self) -> usize {
        let space = &mut self.space;
        let end = space.count;
        let holes = space.links.len() - end as usize;
        if holes == 0 {
            return 0;
        }
        if end != 0 {
            // Search the prefix once. Walking the free list instead can
            // touch every historical hole before reaching a usable one.
            let mut vacancy = 0;
            self.rows.retain_mut(|_, row| {
                for pos in 0..row.buckets.len() {
                    let slot = row.buckets.at(pos);
                    if slot <= end {
                        continue;
                    }
                    // Every live suffix slot has one vacant prefix partner.
                    // Pairs are disjoint. A bucket always names the current
                    // position, even if its neighbors have already moved.
                    while space.links[vacancy].key.is_some() {
                        vacancy += 1;
                    }
                    let i = vacancy;
                    vacancy += 1;
                    let to = i as u32;
                    let from = index(slot);
                    space.values.swap(i, from).expect("slot in value column");
                    space.links.swap(i, from);
                    row.redirect(&mut space.links, to, true);
                    row.buckets.put(pos, to + 1);
                }
                true
            });
        }
        space.links.truncate(end as usize);
        space.free = END;
        holes
    }

    /// Compact and release surplus link and value capacity. This can require
    /// temporary backing storage for the live prefix. A failed allocation
    /// leaves the store compact, with its original capacity and contents.
    /// Receiver storage, probe tables and the escape heap remain independent.
    pub fn trim(&mut self) -> Result<(), Error> {
        self.compact();
        let space = &mut self.space;
        let len = space.links.len();
        let mut links = Vec::new();
        if len < space.links.capacity() {
            reserve(&mut links, len)?;
        }
        space.values.trim_empty_tail(len)?;
        if len < space.links.capacity() {
            links.append(&mut space.links);
            space.links = links;
        }
        Ok(())
    }

    /// One key per live field and one value per reference-valued field.
    /// Order is unspecified. External handle owners check their own keys.
    pub fn visit_roots(&self, mut visit: impl FnMut(Root<'d>)) -> Result<usize, Error> {
        for link in &self.space.links {
            if let Some(key) = link.key {
                visit(Root::Key(key));
            }
        }
        let refs = self
            .space
            .values
            .visit_prefix(self.space.links.len(), |value| visit(Root::Value(value)))?;
        self.property_count().checked_add(refs).ok_or(Error::Limit)
    }

    /// All dynamic capacities, including unused slots and receiver buckets.
    pub fn retained_bytes(&self) -> usize {
        self.rows.retained_bytes()
            + self.space.values.retained_bytes()
            + bytes(&self.space.links)
            + self
                .rows
                .iter()
                .map(|(_, row)| row.buckets.retained_bytes())
                .sum::<usize>()
    }
}

/// Exclusive checked receiver. Edits have the same guarantees as single writes.
pub struct Edit<'s, 'd, L: Layout<'d>> {
    row: &'s mut Row,
    space: &'s mut Space<'d, L>,
}

impl<'d, L: Layout<'d>> Edit<'_, 'd, L> {
    /// Reserve hash buckets for a known total number of names on this row.
    /// This does not acquire live slots, reserve the shared column or prevent
    /// shrinkage after deletion. An inline index can still need widening when
    /// assigned a high shared slot. Smaller requests leave capacity unchanged.
    pub fn reserve_index(&mut self, total: usize) -> Result<(), Error> {
        if total > (self.space.limit - self.space.count + self.row.len) as usize {
            return Err(Error::Limit);
        }
        let capacity = Index::capacity_for(total)?;
        if capacity > self.row.buckets.len() {
            self.row.resize(&self.space.links, capacity)?;
        }
        Ok(())
    }

    /// Assign to an existing slot. A miss returns false without insertion,
    /// reordering, allocating a name, or acquiring an escape for the value.
    #[inline]
    pub fn replace(&mut self, key: Key<'d>, value: Scalar<'d>) -> Result<bool, Error> {
        let (_, slot) = self.row.locate(&self.space.links, key);
        if slot == 0 {
            return Ok(false);
        }
        self.space.values.set(index(slot), value)?;
        Ok(true)
    }

    /// Apply an arbitrary ordered stream of assignments. Inputs are consumed
    /// exactly once. On failure the successful prefix remains visible, the
    /// failed item has been consumed, and later items are not requested.
    #[inline]
    pub fn set_many(
        &mut self,
        items: impl IntoIterator<Item = (Key<'d>, Scalar<'d>)>,
    ) -> Result<(), Error> {
        let mut probe = self.row.probe(&self.space.links);
        for (key, value) in items {
            let (pos, slot) = probe.locate(key);
            if slot == 0 {
                self.space.append(self.row, key, value, pos)?;
                probe = self.row.probe(&self.space.links);
            } else {
                self.space.values.set(index(slot), value)?;
            }
        }
        Ok(())
    }

    /// Failures may grow spare capacity, but never publish a name, reorder
    /// entries, consume a vacant slot or discard a previous value.
    #[inline(always)]
    pub fn set(&mut self, key: Key<'d>, value: Scalar<'d>) -> Result<(), Error> {
        let row = &mut *self.row;
        let (pos, old) = row.locate(&self.space.links, key);
        if old != 0 {
            return self.space.values.set(index(old), value);
        }
        self.space.append(row, key, value, pos)
    }

    pub fn delete(&mut self, key: Key<'d>) -> Result<bool, Error> {
        let row = &mut *self.row;
        let (mut pos, slot) = row.locate(&self.space.links, key);
        if slot == 0 {
            return Ok(false);
        }
        // Hysteresis bounds spare buckets when a fixed property budget
        // migrates across receivers. Shrink before changing visible state.
        if row.buckets.len() > LOCAL_SLOTS && row.len as usize <= row.buckets.len() >> 3 {
            row.resize(&self.space.links, Index::capacity_for(row.len as usize)?)?;
            pos = row.locate(&self.space.links, key).0;
        }
        let i = index(slot);
        self.space.values.set(i, Scalar::Undefined)?;
        row.erase(&self.space.links, pos);
        row.redirect(&mut self.space.links, i as u32, false);
        self.space.links[i] = Link {
            key: None,
            prev: END,
            ahead: self.space.free,
        };
        self.space.free = i as u32;
        row.len -= 1;
        self.space.count -= 1;
        Ok(true)
    }
}

impl<'d, L: Layout<'d>> Space<'d, L> {
    #[inline(never)]
    fn grow(&mut self) -> Result<(), Error> {
        let n = self.links.len();
        let limit = self.limit as usize;
        let end = n.saturating_mul(2).max(4).min(limit);
        let pair = size_of::<Link<'d>>() + size_of::<L::Cell>();
        if self.extra_slots != 0 && n >= (16 * 1024usize).div_ceil(pair) {
            let ahead = end.saturating_mul(2).min(limit);
            if ahead > end
                && ahead - end <= self.extra_slots as usize
                && reserve(&mut self.links, ahead).is_ok()
                && self.values.reserve_cells(ahead).is_ok()
            {
                return Ok(());
            }
        }
        reserve(&mut self.links, end)?;
        self.values.reserve_cells(end)
    }

    // Keep the value in the caller through acquisition. Only capacity
    // growth needs to cross a function boundary before writing the slot.
    #[inline(always)]
    fn append(
        &mut self,
        row: &mut Row,
        key: Key<'d>,
        value: Scalar<'d>,
        mut pos: usize,
    ) -> Result<(), Error> {
        if self.count == self.limit {
            return Err(Error::Limit);
        }
        let width = row.len as usize + 1;
        if width + width.div_ceil(2) > row.buckets.len() {
            row.resize(&self.links, Index::capacity_for(width)?)?;
            // Resizing preserves membership. The original miss is still
            // valid, so probing a second time needs only bucket occupancy.
            pos = vacant(&row.buckets, key.start(row.shift));
        }
        let fresh = self.free == END;
        let i = if fresh {
            self.links.len()
        } else {
            self.free as usize
        };
        if i >= u16::MAX as usize
            && let Slots::Small(a) = &row.buckets
        {
            let mut v = Vec::new();
            reserve(&mut v, LOCAL_SLOTS)?;
            v.extend(a.iter().copied().map(u32::from));
            row.buckets = Slots::Spilled(v);
        }
        // Compaction can leave empty cells beyond the live link prefix.
        if i == self.values.len() {
            if self.values.full() || i == self.links.capacity() {
                self.grow()?;
            }
            self.values.push_reserved(value)?;
        } else {
            self.values.set(i, value)?;
        }
        self.publish(row, key, pos, i);
        Ok(())
    }

    // No fallible work remains. The value is now owned by its column.
    #[inline(always)]
    fn publish(&mut self, row: &mut Row, key: Key<'d>, pos: usize, i: usize) {
        let link = Link {
            key: Some(key),
            prev: row.tail,
            ahead: END,
        };
        if self.free != END {
            self.free = self.links[i].ahead;
            self.links[i] = link;
        } else {
            self.links.push(link);
        }
        let slot = i as u32;
        if row.tail == END {
            row.start.first = slot;
            row.symbols_only = key.is_symbol();
        } else {
            if row.symbols_only {
                row.symbols_only = key.is_symbol();
            }
            let prev = self.links[row.tail as usize].prev;
            row.set_successor(&mut self.links, prev, slot);
        }
        row.tail = slot;
        row.buckets.put(pos, slot + 1);
        row.len += 1;
        self.count += 1;
    }
}
