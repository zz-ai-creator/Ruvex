//! Append-only position indexes with immutable prefix lookup.
use ruvex_memory::Error;
use ruvex_memory::StdVec;
pub trait Identity: Copy + Eq {
    fn identity(self) -> u64;
    #[inline]
    fn start(self, shift: u8) -> usize {
        crate::compact::fibonacci(self.identity(), shift)
    }
    #[inline]
    fn bucket(self, mask: usize) -> usize {
        self.start((mask as u64).leading_zeros() as u8)
    }
}
// Store one-based insertion positions. Zero terminates every probe since
// immutable shapes have no tombstones and every table has a vacant bucket.
// Width depends solely on the number of distinct positions to represent.
// Cache the high-bit shift beside the width tag. It is invariant while
// the bucket count stays fixed, including during appends and deletion repair.
pub enum Index {
    Byte(StdVec<u8>, u8),
    Short(StdVec<u16>, u8),
    Word(StdVec<u32>, u8),
}

impl Default for Index {
    fn default() -> Self {
        Self::Byte(StdVec::new(), 0)
    }
}

impl Index {
    #[inline(always)]
    pub fn find<K: Identity>(&self, keys: &[K], key: K) -> Option<usize> {
        if keys.is_empty() {
            return None;
        }
        match self {
            Index::Byte(v, shift) => Index::probe(v, keys, key, *shift),
            Index::Short(v, shift) => Index::probe(v, keys, key, *shift),
            Index::Word(v, shift) => Index::probe(v, keys, key, *shift),
        }
    }

    pub fn capacity_for(len: usize) -> Result<usize, Error> {
        crate::compact::capacity(len).ok_or(Error::Limit)
    }

    pub fn new<K: Identity>(keys: &[K]) -> Result<Self, Error> {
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
    pub fn without<K: Identity>(&self, keys: &[K], removed: K, pos: usize) -> Result<Self, Error> {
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

    fn erase<K: Identity, T>(
        parent: &[T],
        keys: &[K],
        removed: K,
        pos: usize,
    ) -> Result<StdVec<T>, Error>
    where
        T: Copy + Ord + From<u8> + Into<u32> + TryFrom<usize> + core::ops::Sub<Output = T>,
    {
        if pos > keys.len() || parent.is_empty() {
            return Err(Error::Invalid);
        }
        let old = T::try_from(pos + 1).map_err(|_| Error::Limit)?;
        let mask = parent.len() - 1;
        let mut hole = removed.bucket(mask);
        for _ in 0..parent.len() {
            if parent[hole] == old {
                break;
            }
            if parent[hole] == T::from(0) {
                return Err(Error::Invalid);
            }
            hole = (hole + 1) & mask;
        }
        if parent[hole] != old {
            return Err(Error::Invalid);
        }
        let mut table = StdVec::new();
        ruvex_memory::reserve_to(&mut table, parent.len(), usize::MAX)?;
        table.extend_reserved(parent.iter().map(|&v| v - T::from(u8::from(v > old))));
        // Backward shift in cyclic probe order. A key moves only across
        // buckets it passed during insertion. Any later key needing the
        // vacated bucket must also have passed the moved key. Thus a lookup
        // in an older prefix can still stop at the first newer position.
        let mut scan = (hole + 1) & mask;
        for _ in 0..table.len() {
            if table[scan] == T::from(0) {
                break;
            }
            let key = *keys
                .get(table[scan].into() as usize - 1)
                .ok_or(Error::Invalid)?;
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

    fn build<K: Identity, T: Copy + Default + Into<u32> + TryFrom<usize>>(
        keys: &[K],
        capacity: usize,
    ) -> Result<StdVec<T>, Error> {
        crate::compact::build(keys.len(), capacity, |i| keys[i].bucket(capacity - 1)).map_err(|e| {
            match e {
                crate::GrowError::Invalid => Error::Limit,
                crate::GrowError::Allocation => Error::Allocation,
            }
        })
    }

    #[inline(always)]
    fn probe<K: Identity, T: Copy + Into<u32>>(
        buckets: &[T],
        keys: &[K],
        key: K,
        shift: u8,
    ) -> Option<usize> {
        let mask = buckets.len() - 1;
        debug_assert_eq!(shift as u32, (mask as u64).leading_zeros());
        crate::compact::find(buckets, keys, &key, key.start(shift))
    }

    // Append only at a path tip. Rebuild when crossing a load or
    // position-width boundary, never on a read from an earlier prefix.
    pub fn accepts(&self, len: usize) -> bool {
        let capacity = match self {
            Self::Byte(v, _) if len <= u8::MAX as usize => v.len(),
            Self::Short(v, _) if len <= u16::MAX as usize => v.len(),
            Self::Word(v, _) => v.len(),
            _ => return false,
        };
        len <= capacity && len.div_ceil(2) <= capacity - len
    }
    pub fn append<K: Identity>(&mut self, key: K, len: usize) {
        fn add<K: Identity, T: Copy + Into<u32>>(v: &mut [T], k: K, pos: T, shift: u8) {
            let mask = v.len() - 1;
            let mut i = k.start(shift);
            for _ in 0..v.len() {
                if v[i].into() == 0 {
                    v[i] = pos;
                    return;
                }
                i = (i + 1) & mask;
            }
            panic!("full position table");
        }
        assert!(len != 0 && self.accepts(len));
        match self {
            Self::Byte(v, shift) => add(v, key, len as u8, *shift),
            Self::Short(v, shift) => add(v, key, len as u16, *shift),
            Self::Word(v, shift) => add(v, key, len as u32, *shift),
        }
    }

    pub fn retained_bytes(&self) -> usize {
        match self {
            Self::Byte(v, _) => ruvex_memory::bytes(v),
            Self::Short(v, _) => ruvex_memory::bytes(v),
            Self::Word(v, _) => ruvex_memory::bytes(v),
        }
    }
}
