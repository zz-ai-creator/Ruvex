use super::Error;
use crate::{Balanced, Profile, StdVec};
use alloc::boxed::Box;

/// Owned capacities only. Excludes the header on the stack and allocator bookkeeping.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Footprint {
    pub payload: usize,
    pub metadata: usize,
}

impl Footprint {
    pub const fn bytes(self) -> usize {
        self.payload.saturating_add(self.metadata)
    }
}

/// Next geometric capacity within a logical and addressable element limit.
pub fn grow_to<T>(current: usize, need: usize, limit: usize) -> Result<usize, Error> {
    grow_with_floor::<T>(current, need, limit, 0)
}

/// Apply a preferred minimum only when growth is required. Unlike the
/// requested length, the preference can be clipped to either ceiling.
pub fn grow_with_floor<T>(
    current: usize,
    need: usize,
    limit: usize,
    floor: usize,
) -> Result<usize, Error> {
    Balanced::grow::<T>(current, need, limit, floor)
}

/// Reserve an absolute element count. No mutation of the live prefix.
pub fn reserve_to<T>(v: &mut StdVec<T>, target: usize, limit: usize) -> Result<(), Error> {
    if target > limit || target > isize::MAX as usize / size_of::<T>().max(1) {
        return Err(Error::Limit);
    }
    if target > v.capacity() {
        v.try_reserve_exact(target - v.len())
            .map_err(|_| Error::Allocation)?;
    }
    Ok(())
}

/// The returned allocation never needs to shrink. Return the original
/// value on failure so the owner can cancel or restore a pending transfer.
pub fn try_box<T>(value: T) -> Result<Box<[T; 1]>, T> {
    let mut one = StdVec::new();
    if one.try_reserve_exact(1).is_err() || (size_of::<T>() != 0 && one.capacity() != 1) {
        return Err(value);
    }
    one.push_reserved(value);
    Ok(one
        .into_boxed_slice()
        .try_into()
        .unwrap_or_else(|_| unreachable!()))
}

/// Additional capacity for algorithms charging work in logical units.
pub trait Reserve {
    fn reserve_additional(&mut self, extra: usize) -> Result<(), Error>;
}
impl<T> Reserve for StdVec<T> {
    #[inline]
    fn reserve_additional(&mut self, extra: usize) -> Result<(), Error> {
        self.try_reserve_exact(extra).map_err(|_| Error::Allocation)
    }
}
/// Resize an initialized scratch buffer, retaining capacity on shrink.
/// A failed reservation leaves the previous length and contents intact.
#[inline]
pub fn resize_exact<T: Clone>(v: &mut StdVec<T>, n: usize, fill: T) -> Result<(), Error> {
    reserve_to(v, n, usize::MAX)?;
    v.resize_reserved(n, fill);
    Ok(())
}

/// Allocate one initialized column with an exact logical length.
#[inline]
pub fn filled<T: Clone>(n: usize, fill: T) -> Result<StdVec<T>, Error> {
    let mut v = StdVec::new();
    resize_exact(&mut v, n, fill)?;
    Ok(v)
}

/// Never shorten a live prefix.
#[inline]
pub fn ensure_len<T: Clone>(v: &mut StdVec<T>, n: usize, empty: T) -> Result<(), Error> {
    if n > v.len() {
        resize_exact(v, n, empty)?;
    }
    Ok(())
}
/// Reserve parallel columns before either live length changes.
pub fn reserve_pair<K, V>(
    keys: &mut StdVec<K>,
    values: &mut StdVec<V>,
    count: usize,
    limit: usize,
) -> Result<(), Error> {
    reserve_pair_for::<Balanced, _, _>(keys, values, count, limit)
}

/// Keep sparse keys and values under one growth policy.
pub fn reserve_pair_for<P: Profile, K, V>(
    keys: &mut StdVec<K>,
    values: &mut StdVec<V>,
    count: usize,
    limit: usize,
) -> Result<(), Error> {
    let cap = keys.capacity().min(values.capacity());
    if count > limit {
        return Err(Error::Limit);
    }
    if count > cap {
        let target = P::grow::<V>(cap, count, limit, 0)?;
        reserve_to(keys, target, limit)?;
        reserve_to(values, target, limit)?;
    }
    Ok(())
}
#[inline]
pub fn reserve_one<T>(v: &mut StdVec<T>, limit: u32) -> Result<(), Error> {
    let n = v.len();
    if n >= limit as usize {
        return Err(Error::Limit);
    }
    if n == v.capacity() {
        reserve_to(v, grow_to::<T>(n, n + 1, limit as usize)?, limit as usize)?;
    }
    Ok(())
}
/// Exact capacity for exports that cannot afford a second allocation on boxing.
pub fn exact<T>(len: usize, budget: usize) -> Result<StdVec<T>, Error> {
    let mut data = StdVec::new();
    reserve_to(&mut data, len, budget / size_of::<T>().max(1))?;
    if data.capacity() != len {
        return Err(Error::Allocation);
    }
    Ok(data)
}
/// Grow parallel index and payload allocations under a per-allocation ceiling.
pub fn row_growth<T>(
    rows: usize,
    limit: usize,
    max_bytes: usize,
    row_bytes: usize,
    stride: usize,
) -> Result<(usize, usize), Error> {
    row_growth_for::<Balanced, T>(rows, limit, max_bytes, row_bytes, stride, 2)
}

/// Check the row and all payload lanes before growing either allocation.
pub fn row_growth_for<P: Profile, T>(
    rows: usize,
    limit: usize,
    max_bytes: usize,
    row_bytes: usize,
    stride: usize,
    floor: usize,
) -> Result<(usize, usize), Error> {
    let width = size_of::<T>()
        .checked_mul(stride)
        .ok_or(Error::Limit)?
        .max(row_bytes);
    if stride == 0 || width == 0 {
        return Err(Error::Invalid);
    }
    let ceiling = limit.min(max_bytes / width);
    if rows >= ceiling {
        return Err(Error::Limit);
    }
    let target = P::grow::<u8>(rows, rows + 1, ceiling, floor)?;
    Ok((target, target.checked_mul(stride).ok_or(Error::Limit)?))
}

#[inline]
pub fn bytes<T>(v: &StdVec<T>) -> usize {
    v.retained_bytes()
}

/// The first allocation may have a minimum size. The caller verifies
/// that the logical count fits before publishing any new elements.
#[inline]
pub fn next_capacity(current: usize, minimum: usize, limit: usize) -> usize {
    current.saturating_mul(2).max(minimum).min(limit)
}
/// Optional lookahead for large paired columns with explicit spare capacity.
pub fn lookahead(
    end: usize,
    current: usize,
    row_bytes: usize,
    spare: usize,
    limit: usize,
) -> Option<usize> {
    if spare == 0 || current.saturating_mul(row_bytes) < 16 * 1024 {
        return None;
    }
    let ahead = next_capacity(end, 0, limit);
    (ahead > end && ahead - end <= spare).then_some(ahead)
}
