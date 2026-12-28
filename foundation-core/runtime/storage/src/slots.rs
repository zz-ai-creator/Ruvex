//! Dense slot identifiers, narrow buckets and reusable vacant positions.
//! The caller owns logical lengths and prepares storage before publishing.
use ruvex_memory::StdVec;
use ruvex_memory::{Error, bytes, reserve_one};
const GAP: u32 = u32::MAX;
fn reserve(v: &mut StdVec<u32>, n: usize) -> Result<(), Error> {
    ruvex_memory::reserve_to(v, n, usize::MAX)
}
#[cfg(target_pointer_width = "64")]
pub const LOCAL_SLOTS: usize = 4;
#[cfg(not(target_pointer_width = "64"))]
pub const LOCAL_SLOTS: usize = 2;
pub enum Slots {
    Inline { ids: [u32; LOCAL_SLOTS] },
    Spilled(StdVec<u32>),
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
    pub fn ensure_one(&mut self, len: usize, limit: u32) -> Result<(), Error> {
        if len >= limit as usize {
            return Err(Error::Limit);
        }
        match self {
            Self::Inline { .. } if len < LOCAL_SLOTS => Ok(()),
            Self::Inline { ids, .. } => {
                let mut next = StdVec::new();
                reserve(&mut next, (LOCAL_SLOTS * 2).min(limit as usize))?;
                next.copy_reserved(ids);
                *self = Self::Spilled(next);
                Ok(())
            }
            Self::Spilled(ids) => reserve_one(ids, limit),
        }
    }
    #[inline]
    pub fn push(&mut self, len: usize, slot: u32) {
        match self {
            Self::Inline { ids } => ids[len] = slot,
            Self::Spilled(ids) => ids.push_reserved(slot),
        }
    }
    pub fn compact_after(&self, pos: usize) -> Result<Option<Self>, Error> {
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
        let mut next = StdVec::new();
        reserve(&mut next, n)?;
        next.copy_reserved(&ids[..pos]);
        next.copy_reserved(&ids[pos + 1..]);
        Ok(Some(Self::Spilled(next)))
    }
    pub fn remove(&mut self, len: usize, pos: usize) {
        match self {
            Self::Inline { ids } => ids.copy_within(pos + 1..len, pos),
            Self::Spilled(ids) => {
                ids.remove(pos);
            }
        }
    }
    pub fn retained_bytes(&self) -> usize {
        match self {
            Self::Inline { .. } => 0,
            Self::Spilled(ids) => bytes(ids),
        }
    }
}

// A small index fits in the space of a StdVec. Slot numbers are one-based.
// Compaction only moves slots downward. Growth must widen the index before
// publishing a slot that cannot fit, even when the row has few names.
pub const NARROW: usize = if usize::BITS >= 64 { 8 } else { 4 };
pub enum Buckets {
    Small([u16; NARROW]),
    Spilled(StdVec<u32>),
}
impl Default for Buckets {
    fn default() -> Self {
        Self::Small([0; NARROW])
    }
}
impl Buckets {
    #[inline]
    pub fn width(&self) -> usize {
        match self {
            Self::Small(_) => NARROW,
            Self::Spilled(v) => v.len(),
        }
    }
    #[inline]
    pub fn at(&self, i: usize) -> u32 {
        match self {
            Self::Small(a) => u32::from(a[i]),
            Self::Spilled(v) => v[i],
        }
    }
    #[inline]
    pub fn put(&mut self, i: usize, slot: u32) {
        match self {
            Self::Small(a) => a[i] = u16::try_from(slot).expect("narrow slot"),
            Self::Spilled(v) => v[i] = slot,
        }
    }
    pub fn retained_bytes(&self) -> usize {
        match self {
            Self::Small(_) => 0,
            Self::Spilled(v) => bytes(v),
        }
    }
}
// Keep the most recently freed slot directly available. Replacing a
// name with a different one no longer allocates a one-element vector.
pub struct Vacancies {
    spare: u32,
    rest: StdVec<u32>,
}

impl Vacancies {
    pub fn new(count: usize) -> Result<Self, Error> {
        let mut rest = StdVec::new();
        reserve(&mut rest, count.saturating_sub(1))?;
        Ok(Self { spare: GAP, rest })
    }
    pub fn retained_bytes(&self) -> usize {
        bytes(&self.rest)
    }

    #[inline]
    pub fn count(&self) -> usize {
        self.rest.len() + usize::from(self.spare != GAP)
    }
    #[inline]
    pub fn last(&self) -> Option<&u32> {
        (self.spare != GAP).then_some(&self.spare)
    }
    #[inline]
    pub fn pop(&mut self) -> Option<u32> {
        let value = *self.last()?;
        self.spare = self.rest.pop().unwrap_or(GAP);
        Some(value)
    }
    #[inline]
    pub fn push(&mut self, value: u32) {
        if self.spare != GAP {
            self.rest.push_reserved(self.spare);
        }
        self.spare = value;
    }
    #[inline]
    pub fn prepare(&mut self, limit: u32) -> Result<(), Error> {
        if self.spare == GAP {
            return Ok(());
        }
        reserve_one(&mut self.rest, limit)
    }
}
