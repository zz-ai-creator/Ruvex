//! One-based positions over insertion-ordered prefixes. Zero is empty.
use crate::GrowError;
use ruvex_memory::StdVec;

/// For trusted integer identities. Shift counts wrap modulo 64.
/// The caller derives the shift from a power-of-two capacity of at least two.
#[inline]
pub fn fibonacci(identity: u64, shift: u8) -> usize {
    identity
        .wrapping_mul(0x9e3779b97f4a7c15)
        .wrapping_shr(shift.into()) as usize
}
pub fn capacity(len: usize) -> Option<usize> {
    len.checked_add(len.div_ceil(2))?
        .checked_next_power_of_two()
}
pub fn build<T: Copy + Default + Into<u32> + TryFrom<usize>>(
    len: usize,
    capacity: usize,
    mut start: impl FnMut(usize) -> usize,
) -> Result<StdVec<T>, GrowError> {
    if !capacity.is_power_of_two()
        || len >= capacity
        || T::default().into() != 0
        || T::try_from(len).is_err()
    {
        return Err(GrowError::Invalid);
    }
    let mut buckets = StdVec::new();
    buckets
        .try_reserve_exact(capacity)
        .map_err(|_| GrowError::Allocation)?;
    buckets.resize_reserved(capacity, T::default());
    let mask = capacity - 1;
    for pos in 0..len {
        let mut i = start(pos) & mask;
        while buckets[i].into() != 0 {
            i = (i + 1) & mask
        }
        buckets[i] = T::try_from(pos + 1).map_err(|_| GrowError::Invalid)?;
    }
    Ok(buckets)
}
/// The first newer position terminates a search in an older prefix.
/// Use a power-of-two table returned by build. Limit the probe count even for a malformed full table.
#[inline]
pub fn find<T: Copy + Into<u32>, K: Eq>(
    buckets: &[T],
    keys: &[K],
    key: &K,
    start: usize,
) -> Option<usize> {
    let mask = buckets.len().wrapping_sub(1);
    let mut i = start & mask;
    for _ in 0..buckets.len() {
        let pos = (buckets[i].into() as usize).wrapping_sub(1);
        if keys.get(pos)? == key {
            return Some(pos);
        }
        i = (i + 1) & mask;
    }
    None
}
