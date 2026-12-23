//! Strong and weak keyed collections. Bucket heads and insertion-order slots share
//! one allocation. Cursors are sequence numbers, never vector offsets.
use super::*;
use crate::arena::NONE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CollectionKind {
    Map,
    Set,
    WeakMap,
    WeakSet,
}
impl CollectionKind {
    pub fn weak(self) -> bool {
        matches!(self, Self::WeakMap | Self::WeakSet)
    }
}

#[derive(Clone, Copy)]
struct Node {
    head: u32,
    next: u32,
    hash: u64,
    order: u64,
    pair: Option<(PropertyValue, PropertyValue)>,
}

impl Node {
    const EMPTY: Self = Self {
        head: NONE,
        next: NONE,
        hash: 0,
        order: 0,
        pair: None,
    };
}

pub(crate) struct Ordered {
    kind: CollectionKind,
    slots: Vec<Node>,
    used: usize,
    live: usize,
    sequence: u64,
}

impl Ordered {
    pub(crate) fn bytes(&self) -> usize {
        size_of::<Self>() + size_of_val(self.slots.as_slice())
    }
    pub(crate) fn weak_len(&self) -> usize {
        if self.kind.weak() { self.used } else { 0 }
    }
    pub(crate) fn association(&self, i: usize) -> Option<(Handle, Option<Handle>)> {
        let (key, value) = self.slots[i].pair?;
        Some((
            crate::environment::root(Some(key))?,
            crate::environment::root(Some(value)),
        ))
    }
    // Rebuild chains only if a key died. Preserve capacity and its charge.
    pub(crate) fn sweep(&mut self, marked: impl Fn(Handle) -> bool) {
        let mut changed = false;
        for i in 0..self.used {
            if let Some((key, _)) = self.association(i)
                && !marked(key)
            {
                self.slots[i].pair = None;
                self.live -= 1;
                changed = true;
            }
        }
        if !changed {
            return;
        }
        for i in 0..self.used {
            let b = self.bucket(self.slots[i].hash);
            self.slots[b].head = NONE;
        }
        let mut dst = 0;
        for i in 0..self.used {
            if self.slots[i].pair.is_some() {
                self.slots[dst] = self.slots[i];
                dst += 1;
            }
        }
        self.slots[dst..self.used].fill(Node::EMPTY);
        self.used = dst;
        for i in 0..dst {
            self.link(i)
        }
    }
    pub(crate) fn edge(&self, cursor: usize) -> Option<Option<Handle>> {
        if self.kind.weak() {
            return None;
        }
        let node = self.slots[..self.used].get(cursor / 2)?;
        let value = node
            .pair
            .map(|(k, v)| if cursor.is_multiple_of(2) { k } else { v });
        Some(crate::environment::root(value))
    }
    fn bucket(&self, hash: u64) -> usize {
        hash as usize & (self.slots.len() - 1)
    }
    fn find(
        &self,
        heap: &Heap,
        hash: u64,
        matches: impl Fn(&Heap, PropertyValue) -> bool,
    ) -> Option<(usize, u32)> {
        if self.live == 0 {
            return None;
        }
        let mut prev = NONE;
        let mut link = self.slots[self.bucket(hash)].head;
        while link != NONE {
            let n = &self.slots[link as usize];
            if n.hash == hash && n.pair.is_some_and(|(k, _)| matches(heap, k)) {
                return Some((link as usize, prev));
            }
            prev = link;
            link = n.next;
        }
        None
    }
    fn link(&mut self, i: usize) {
        let bucket = self.bucket(self.slots[i].hash);
        self.slots[i].next = self.slots[bucket].head;
        self.slots[bucket].head = i as u32;
    }
    fn room(
        &mut self,
        admit: impl FnOnce(usize) -> Result<(), StorageError>,
    ) -> Result<usize, StorageError> {
        if self.used < self.slots.len() {
            return Ok(0);
        }
        let mut bytes = 0;
        if self.used == 0 || self.live > self.used / 2 {
            let extra = self.used.max(4);
            let len = self
                .used
                .checked_add(extra)
                .filter(|&n| n <= u32::MAX as usize && n <= usize::MAX / 2)
                .ok_or(StorageError::Limit)?;
            bytes = extra
                .checked_mul(size_of::<Node>())
                .ok_or(StorageError::Limit)?;
            admit(bytes)?;
            self.slots.try_reserve_exact(extra)?;
            self.slots.resize(len, Node::EMPTY);
        }
        let mut dst = 0;
        for i in 0..self.used {
            if self.slots[i].pair.is_some() {
                self.slots[dst] = self.slots[i];
                self.slots[dst].head = NONE;
                dst += 1;
            }
        }
        self.slots[dst..].fill(Node::EMPTY);
        self.used = dst;
        for i in 0..dst {
            self.link(i)
        }
        Ok(bytes)
    }
}

impl Heap {
    pub fn collection(
        &mut self,
        kind: CollectionKind,
        proto: Handle,
    ) -> Result<Handle, StorageError> {
        self.header(proto)?;
        self.preflight(size_of::<Ordered>())?;
        self.reservation()?;
        let mut data = Vec::new();
        data.try_reserve_exact(1)?;
        data.push(Ordered {
            kind,
            slots: Vec::new(),
            used: 0,
            live: 0,
            sequence: 0,
        });
        let id = self.publish(Payload::Ordered(data), false)?;
        let h = self.object()?;
        let header = self.header_mut(h)?;
        header.identity = Identity::Collection(id);
        header.set_parent(h, Prototype::Link(proto))?;
        Ok(h)
    }
    fn ordered_id(&self, h: Handle) -> Result<usize, StorageError> {
        let Identity::Collection(id) = self.header(h)?.identity else {
            return Err(StorageError::Kind);
        };
        self.check(id)
    }
    fn ordered(&self, h: Handle) -> Result<&Ordered, StorageError> {
        self.ordered_at(self.ordered_id(h)?)
    }
    fn ordered_at(&self, id: usize) -> Result<&Ordered, StorageError> {
        let Some(Payload::Ordered(data)) = &self.entries[id].payload else {
            return Err(StorageError::Kind);
        };
        Ok(&data[0])
    }
    pub fn collection_info(
        &self,
        h: Handle,
    ) -> Result<Option<(CollectionKind, u32)>, StorageError> {
        let Identity::Collection(id) = self.header(h)?.identity else {
            return Ok(None);
        };
        let t = self.ordered_at(self.check(id)?)?;
        Ok(Some((t.kind, t.live as u32)))
    }
    /// The VM supplies equality and hashing because literals live in its program.
    pub fn collection_get(
        &self,
        h: Handle,
        hash: u64,
        matches: impl Fn(&Heap, PropertyValue) -> bool,
    ) -> Result<Option<PropertyValue>, StorageError> {
        let t = self.ordered(h)?;
        Ok(t.find(self, hash, matches)
            .and_then(|(i, _)| t.slots[i].pair.map(|(_, v)| v)))
    }
    pub fn collection_put(
        &mut self,
        h: Handle,
        hash: u64,
        key: PropertyValue,
        value: PropertyValue,
        matches: impl Fn(&Heap, PropertyValue) -> bool,
    ) -> Result<bool, StorageError> {
        self.validate_member(key)?;
        let id = self.ordered_id(h)?;
        let table = self.ordered_at(id)?;
        if table.kind.weak() && !matches!(key, Value::Object(_) | Value::Symbol(_)) {
            return Err(StorageError::Kind);
        }
        let value = if matches!(table.kind, CollectionKind::Set | CollectionKind::WeakSet) {
            key
        } else {
            self.validate_member(value)?;
            value
        };
        let found = table.find(self, hash, matches);
        let (entry, admit) = self.entry_with_budget(id);
        let Some(Payload::Ordered(data)) = &mut entry.payload else {
            return Err(StorageError::Kind);
        };
        let t = &mut data[0];
        if let Some((i, _)) = found {
            if matches!(t.kind, CollectionKind::Map | CollectionKind::WeakMap) {
                t.slots[i].pair.as_mut().ok_or(StorageError::Kind)?.1 = value;
            }
            return Ok(false);
        }
        let order = t
            .sequence
            .checked_add(1)
            .filter(|&n| n < (1 << 53))
            .ok_or(StorageError::Limit)?;
        let bytes = t.room(admit)?;
        let i = t.used;
        t.sequence = order;
        t.slots[i].order = order;
        t.slots[i].hash = hash;
        t.slots[i].pair = Some((key, value));
        t.link(i);
        t.used += 1;
        t.live += 1;
        self.charge(bytes);
        Ok(true)
    }
    pub fn collection_delete(
        &mut self,
        h: Handle,
        hash: u64,
        matches: impl Fn(&Heap, PropertyValue) -> bool,
    ) -> Result<bool, StorageError> {
        let id = self.ordered_id(h)?;
        let Some((i, prev)) = self.ordered_at(id)?.find(self, hash, matches) else {
            return Ok(false);
        };
        let Some(Payload::Ordered(data)) = &mut self.entries[id].payload else {
            return Err(StorageError::Kind);
        };
        let t = &mut data[0];
        let next = t.slots[i].next;
        if prev == NONE {
            let b = t.bucket(hash);
            t.slots[b].head = next;
        } else {
            t.slots[prev as usize].next = next;
        }
        t.slots[i].pair = None;
        t.live -= 1;
        Ok(true)
    }
    pub fn collection_clear(&mut self, h: Handle) -> Result<(), StorageError> {
        let id = self.ordered_id(h)?;
        let Some(Payload::Ordered(data)) = &mut self.entries[id].payload else {
            return Err(StorageError::Kind);
        };
        let t = &mut data[0];
        t.slots.fill(Node::EMPTY);
        t.used = 0;
        t.live = 0;
        Ok(())
    }
    pub fn collection_next(
        &self,
        h: Handle,
        after: u64,
    ) -> Result<Option<(u64, PropertyValue, PropertyValue)>, StorageError> {
        let t = self.ordered(h)?;
        if t.kind.weak() {
            return Err(StorageError::Kind);
        }
        let slots = &t.slots[..t.used];
        let start = slots.partition_point(|slot| slot.order <= after);
        Ok(slots[start..]
            .iter()
            .find_map(|n| n.pair.map(|(k, v)| (n.order, k, v))))
    }
}
