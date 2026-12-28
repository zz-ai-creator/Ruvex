//! Contiguous own data properties. A row shares the store's append-only
//! names while its keys are a prefix. A divergent row copies its keys once.
//! Values stay in insertion order and never belong to a descriptor.
use super::{Descriptor, Key, Limits, feedback::Access};
use alloc::boxed::Box;
use ruvex_identity::{Domain, Error, Heap, Local, SLOTS};
use ruvex_memory::{reserve_one, reserve_to, try_box};
use ruvex_sequence::StdVec;
use ruvex_table::positions::Index;
use ruvex_value::{Escapes, Layout, Scalar, Slot};

/// An ordinal is a prediction only. Its validity never depends on the
/// lifetime of a particular receiver, allocation, domain or layout.
pub struct Position(usize);
impl Default for Position {
    fn default() -> Self {
        Self(usize::MAX)
    }
}
impl Position {
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

pub use super::direct::Attributes;

// Omitted trailing flags have the ordinary writable, enumerable and
// configurable defaults. Shared rows need no flags or per-row index.
struct Private<'d> {
    names: Descriptor<'d>,
    flags: StdVec<Attributes>,
}

struct Row<'d, C> {
    values: StdVec<C>,
    private: Option<Box<[Private<'d>; 1]>>,
}

impl<'d, C> Row<'d, C> {
    #[inline(always)]
    fn names<'a>(&'a self, shared: &'a Descriptor<'d>) -> &'a Descriptor<'d> {
        self.private.as_deref().map_or(shared, |[p]| &p.names)
    }

    #[inline(always)]
    fn locate(&self, shared: &Descriptor<'d>, key: Key<'d>, hint: &mut Position) -> Option<bool> {
        let names = self.names(shared);
        let len = self.values.len();
        if hint.0 < len && names.keys[hint.0] == key {
            return Some(true);
        }
        hint.0 = names.find_prefix(key, len)?;
        Some(false)
    }

    fn attributes(&self, i: usize) -> Attributes {
        self.private
            .as_deref()
            .and_then(|[p]| p.flags.get(i))
            .copied()
            .unwrap_or_default()
    }
    fn detach(
        &mut self,
        shared: &Descriptor<'d>,
        omit: Option<usize>,
    ) -> Result<&mut Private<'d>, Error> {
        if self.private.is_none() {
            let mut keys = StdVec::new();
            let n = self.values.len();
            reserve_to(&mut keys, n, usize::MAX)?;
            // Keep capacity for the old width. Build just one private
            // index, after excluding a removed property.
            let end = omit.unwrap_or(n);
            keys.copy_reserved(&shared.keys[..end]);
            if let Some(i) = omit {
                keys.copy_reserved(&shared.keys[i + 1..n]);
            }
            let by_key = Index::new(&keys)?;
            self.private = Some(
                try_box(Private {
                    names: Descriptor { keys, by_key },
                    flags: StdVec::new(),
                })
                .map_err(|_| Error::Allocation)?,
            );
        }
        Ok(&mut self.private.as_deref_mut().unwrap()[0])
    }
}

impl<'d> Descriptor<'d> {
    fn push_key(&mut self, key: Key<'d>, limit: u32) -> Result<(), Error> {
        reserve_one(&mut self.keys, limit)?;
        self.keys.push_reserved(key);
        if self.by_key.accepts(self.keys.len()) {
            self.by_key.append(key, self.keys.len());
        } else {
            match Index::new(&self.keys) {
                Ok(index) => self.by_key = index,
                Err(e) => {
                    self.keys.pop();
                    return Err(e);
                }
            }
        }
        Ok(())
    }
}

/// One shared path per store. The shape_keys limit bounds its length.
/// Private names are bounded by live properties. No shape IDs are allocated.
pub struct Objects<'d, L: Layout<'d>> {
    shared: Descriptor<'d>,
    rows: Heap<'d, Row<'d, L::Cell>>,
    escapes: Escapes<'d>,
    count: u32,
    limit: u32,
    share: u32,
}

impl<'d, L: Layout<'d>> Objects<'d, L> {
    pub fn new(d: &mut Domain<'d>, limits: Limits) -> Result<Self, Error> {
        if limits.objects > SLOTS
            || limits.escapes > SLOTS
            || d.remaining_owners() < 1 + usize::from(L::Cell::PACKED && limits.escapes != 0)
        {
            return Err(Error::Limit);
        }
        Ok(Self {
            shared: Descriptor::default(),
            rows: d.heap(limits.objects)?,
            escapes: Escapes::new(d, limits.escapes, L::Cell::PACKED)?,
            count: 0,
            limit: limits.properties,
            share: limits.shape_keys.min(limits.properties),
        })
    }
    pub fn create(&mut self) -> Result<Local<'d>, Error> {
        self.rows.insert(Row {
            values: StdVec::new(),
            private: None,
        })
    }
    pub fn remove(&mut self, id: Local<'d>) -> Result<(), Error> {
        let row = self.rows.get_mut(id).ok_or(Error::Invalid)?;
        if !self.escapes.is_empty() {
            for cell in row.values.iter_mut() {
                cell.put(Scalar::Undefined, &mut self.escapes)?;
            }
        }
        self.count -= row.values.len() as u32;
        self.rows.remove(id);
        if self.rows.is_empty() {
            self.shared = Descriptor::default();
        }
        Ok(())
    }
    pub fn retained_bytes(&self) -> usize {
        self.shared.retained_bytes()
            + self.escapes.retained_bytes()
            + self.rows.retained_bytes()
            + self
                .rows
                .iter()
                .map(|(_, r)| {
                    r.values.retained_bytes()
                        + r.private.as_deref().map_or(0, |[p]| {
                            size_of_val(p) + p.names.retained_bytes() + p.flags.retained_bytes()
                        })
                })
                .sum::<usize>()
    }
    pub fn property_count(&self) -> u32 {
        self.count
    }
    pub fn escapes(&self) -> usize {
        self.escapes.len()
    }

    #[inline(always)]
    pub fn get(&self, id: Local<'d>, key: Key<'d>) -> Result<Option<Scalar<'d>>, Error> {
        self.read_at(id, key, &mut Position::default())
            .map(|r| r.value)
    }
    #[inline(always)]
    pub fn read_at(
        &self,
        id: Local<'d>,
        key: Key<'d>,
        hint: &mut Position,
    ) -> Result<Access<Option<Scalar<'d>>>, Error> {
        let row = self.rows.get(id).ok_or(Error::Invalid)?;
        let Some(hit) = row.locate(&self.shared, key, hint) else {
            return Ok(Access {
                value: None,
                hit: false,
            });
        };
        let value = row.values[hint.0].read(&self.escapes)?;
        Ok(Access {
            value: Some(value),
            hit,
        })
    }
    #[inline(always)]
    pub fn set(&mut self, id: Local<'d>, key: Key<'d>, value: Scalar<'d>) -> Result<(), Error> {
        self.write_at(id, key, value, &mut Position::default())
            .map(|_| ())
    }
    #[inline(always)]
    pub fn write_at(
        &mut self,
        id: Local<'d>,
        key: Key<'d>,
        value: Scalar<'d>,
        hint: &mut Position,
    ) -> Result<bool, Error> {
        let row = self.rows.get_mut(id).ok_or(Error::Invalid)?;
        if let Some(hit) = row.locate(&self.shared, key, hint) {
            if !row.attributes(hint.0).writable {
                return Err(Error::Invalid);
            }
            row.values[hint.0].put(value, &mut self.escapes)?;
            return Ok(hit);
        }
        if self.count == self.limit {
            return Err(Error::Limit);
        }
        let n = row.values.len();
        reserve_one(&mut row.values, self.limit)?;
        let mut word = L::Cell::EMPTY;
        word.put(value, &mut self.escapes)?;
        let append = if row.private.is_none() && self.shared.keys.get(n) == Some(&key) {
            Ok(())
        } else if row.private.is_none() && self.shared.keys.len() == n && n < self.share as usize {
            self.shared.push_key(key, self.share)
        } else {
            row.detach(&self.shared, None)
                .and_then(|p| p.names.push_key(key, self.limit))
        };
        if let Err(e) = append {
            word.put(Scalar::Undefined, &mut self.escapes)?;
            return Err(e);
        }
        row.values.push_reserved(word);
        self.count += 1;
        hint.0 = n;
        Ok(false)
    }
}

impl<'d, L: Layout<'d>> Objects<'d, L> {
    /// Compact both columns in insertion order. Only a non-tail removal
    /// needs to detach a shared prefix. Prepare the index before releasing
    /// an escape root. On allocation failure restore the previous key order.
    pub fn delete(&mut self, id: Local<'d>, key: Key<'d>) -> Result<bool, Error> {
        let row = self.rows.get_mut(id).ok_or(Error::Invalid)?;
        let n = row.values.len();
        let Some(i) = row.names(&self.shared).find_prefix(key, n) else {
            return Ok(false);
        };
        if !row.attributes(i).configurable {
            return Ok(false);
        }
        if let Some([private]) = row.private.as_deref_mut() {
            let p = &mut private.names;
            p.keys.remove(i);
            match p.by_key.without(&p.keys, key, i) {
                Ok(index) => p.by_key = index,
                Err(e) => {
                    p.keys.insert_reserved(i, key);
                    return Err(e);
                }
            }
            if i < private.flags.len() {
                private.flags.remove(i);
            }
        } else if i + 1 < n {
            row.detach(&self.shared, Some(i))?;
        }
        row.values[i].put(Scalar::Undefined, &mut self.escapes)?;
        row.values.remove(i);
        self.count -= 1;
        Ok(true)
    }

    pub fn attributes(&self, id: Local<'d>, key: Key<'d>) -> Result<Option<Attributes>, Error> {
        let row = self.rows.get(id).ok_or(Error::Invalid)?;
        Ok(row
            .names(&self.shared)
            .find_prefix(key, row.values.len())
            .map(|i| row.attributes(i)))
    }

    /// Change flags on an existing own data property. The position never
    /// grants write permission. Each write observes the current descriptor.
    pub fn set_attributes(
        &mut self,
        id: Local<'d>,
        key: Key<'d>,
        next: Attributes,
    ) -> Result<(), Error> {
        let row = self.rows.get_mut(id).ok_or(Error::Invalid)?;
        let i = row
            .names(&self.shared)
            .find_prefix(key, row.values.len())
            .ok_or(Error::Invalid)?;
        let old = row.attributes(i);
        if old == next {
            return Ok(());
        }
        if !old.configurable
            && (next.configurable
                || next.enumerable != old.enumerable
                || (!old.writable && next.writable))
        {
            return Err(Error::Invalid);
        }
        let flags = &mut row.detach(&self.shared, None)?.flags;
        if flags.len() <= i {
            reserve_to(flags, i + 1, self.limit as usize)?;
            flags.resize_reserved(i + 1, Attributes::default());
        }
        flags[i] = next;
        Ok(())
    }

    /// Enumerable own string names only, in insertion order.
    pub fn enumerable_names(
        &self,
        id: Local<'d>,
    ) -> Result<impl Iterator<Item = Key<'d>> + '_, Error> {
        let row = self.rows.get(id).ok_or(Error::Invalid)?;
        Ok(row.names(&self.shared).keys[..row.values.len()]
            .iter()
            .enumerate()
            .filter_map(move |(i, &k)| {
                (!k.is_symbol() && row.attributes(i).enumerable).then_some(k)
            }))
    }

    /// Visit all own data entries in physical insertion order.
    pub fn entries(
        &self,
        id: Local<'d>,
    ) -> Result<impl ExactSizeIterator<Item = Result<(Key<'d>, Scalar<'d>), Error>> + '_, Error>
    {
        let row = self.rows.get(id).ok_or(Error::Invalid)?;
        Ok(row
            .names(&self.shared)
            .keys
            .iter()
            .zip(row.values.iter())
            .map(|(&k, &v)| Ok((k, v.read(&self.escapes)?))))
    }

    /// Non-index names in ECMAScript own-key order.
    pub fn own_keys(&self, id: Local<'d>) -> Result<impl Iterator<Item = Key<'d>> + '_, Error> {
        let row = self.rows.get(id).ok_or(Error::Invalid)?;
        Ok(super::atoms_first(
            row.names(&self.shared).keys[..row.values.len()]
                .iter()
                .copied(),
        ))
    }
}
