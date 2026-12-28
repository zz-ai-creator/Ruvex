//! Ordered suffix of additions over an immutable prefix. Prepare before
//! publishing a new name. Positions expire on any intervening mutation.
use super::positions::{Identity, Index};
use ruvex_memory::StdVec;
use ruvex_memory::{Error, bytes, reserve_one};
fn reserve<T>(v: &mut StdVec<T>, n: usize) -> Result<(), Error> {
    ruvex_memory::reserve_to(v, n, usize::MAX)
}
#[derive(Clone, Copy)]
pub struct Entry<K> {
    pub name: Option<K>,
    pub slot: u32,
}

// Table entries hold one-based indices into the ordered suffix. A deletion
// closes the probe cluster immediately but leaves a gap in insertion order.
// Repack the suffix at capacity when at least half of it is dead.
impl<K> Default for Entry<K> {
    fn default() -> Self {
        Self {
            name: None,
            slot: 0,
        }
    }
}
impl<K> Default for Table<K> {
    fn default() -> Self {
        Self {
            entries: StdVec::new(),
            buckets: StdVec::new(),
            live: 0,
        }
    }
}
pub struct Table<K> {
    entries: StdVec<Entry<K>>,
    buckets: StdVec<u32>,
    live: usize,
}

impl<K: Identity> Table<K> {
    // Return both the insertion bucket and the resolved value slot.
    #[inline(always)]
    fn probe(&self, key: K) -> (usize, Option<u32>) {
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
    fn prepare(&mut self, key: K, pos: usize) -> Result<usize, Error> {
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
    fn make_room(&mut self, key: K, pos: usize) -> Result<usize, Error> {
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
            // Moving the StdVec preserves both the ordinals and the vacant bucket.
            if !grow {
                return Ok(pos);
            }
        } else {
            self.entries.retain(|e| e.name.is_some());
        }
        self.buckets.clear();
        self.buckets.resize_reserved(capacity, 0);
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

    fn publish(&mut self, key: K, pos: usize, slot: u32) {
        self.entries.push_reserved(Entry {
            name: Some(key),
            slot,
        });
        self.buckets[pos] = self.entries.len() as u32;
        self.live += 1;
    }
}

// Linear search is bounded by the space already needed by an external
// table. Spill only on the next distinct insertion, preserving live order.
const LOCAL_NAMES: usize = 2;
pub enum Tail<K> {
    Small {
        entries: [Entry<K>; LOCAL_NAMES],
        len: u8,
    },
    Table(Table<K>),
}
impl<K: Identity> Default for Tail<K> {
    fn default() -> Self {
        Self::new()
    }
}
impl<K: Identity> Tail<K> {
    pub fn parts(&self) -> (&[Entry<K>], &[u32]) {
        match self {
            Self::Small { .. } => (self.entries(), &[]),
            Self::Table(t) => (&t.entries, &t.buckets),
        }
    }
    pub fn retained_bytes(&self) -> usize {
        match self {
            Self::Small { .. } => 0,
            Self::Table(t) => bytes(&t.entries) + bytes(&t.buckets),
        }
    }
}
impl<K: Identity> Tail<K> {
    pub fn new() -> Self {
        Self::Small {
            entries: [Entry::default(); LOCAL_NAMES],
            len: 0,
        }
    }
    #[inline]
    pub fn entries(&self) -> &[Entry<K>] {
        match self {
            Self::Small { entries, len } => &entries[..*len as usize],
            Self::Table(t) => &t.entries,
        }
    }
    #[inline(always)]
    pub fn probe(&self, key: K) -> (usize, Option<u32>) {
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
    pub fn remove(&mut self, pos: usize) {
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
    pub fn reserve_initial(&mut self, n: usize) -> Result<(), Error> {
        if !matches!(self, Self::Small { .. }) {
            return Err(Error::Invalid);
        }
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
        t.buckets.resize_reserved(size, 0);
        for entry in self.entries() {
            let key = entry.name.expect("dense local names");
            let pos = t.probe(key).0;
            t.publish(key, pos, entry.slot);
        }
        *self = Self::Table(t);
        Ok(())
    }
    #[inline]
    pub fn prepare(&mut self, key: K, pos: usize) -> Result<usize, Error> {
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
    pub fn publish(&mut self, key: K, pos: usize, slot: u32) {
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
