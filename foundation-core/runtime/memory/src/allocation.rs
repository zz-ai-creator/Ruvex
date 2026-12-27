use super::Error;
use alloc::{boxed::Box, vec::Vec};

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
    let ceiling = limit.min(isize::MAX as usize / size_of::<T>().max(1));
    if need > ceiling || current > ceiling {
        return Err(Error::Limit);
    }
    if need <= current {
        return Ok(current);
    }
    Ok(current.saturating_mul(2).max(need).min(ceiling))
}

/// Reserve an absolute element count. No mutation of the live prefix.
pub fn reserve_to<T>(v: &mut Vec<T>, target: usize, limit: usize) -> Result<(), Error> {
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
    let mut one = Vec::new();
    if one.try_reserve_exact(1).is_err() || (size_of::<T>() != 0 && one.capacity() != 1) {
        return Err(value);
    }
    one.push(value);
    Ok(one
        .into_boxed_slice()
        .try_into()
        .unwrap_or_else(|_| unreachable!()))
}
