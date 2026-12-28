//! Compile-time reservation policies. All profiles share the same limits,
//! publication order and fallible storage operations.
use crate::Error;

mod sealed {
    pub trait Sealed {}
}

/// Static choices keep each owner the same size and keep reads policy-free.
/// Consumers supply their own initial reservation in elements.
pub trait Profile: sealed::Sealed + Copy {
    /// Select a consumer preference in order of increasing spare capacity.
    fn choose(compact: usize, balanced: usize, throughput: usize) -> usize;

    /// A floor is a preference. Only the requested length is mandatory.
    #[inline]
    fn grow<T>(current: usize, need: usize, limit: usize, floor: usize) -> Result<usize, Error> {
        let ceiling = limit.min(isize::MAX as usize / size_of::<T>().max(1));
        if need > ceiling || current > ceiling {
            return Err(Error::Limit);
        }
        if need <= current {
            return Ok(current);
        }
        // Keep intermediate compact steps within the next doubling boundary.
        let half = current.div_ceil(2);
        let compact = if current.is_power_of_two() {
            half
        } else {
            half.min(current.checked_next_power_of_two().unwrap_or(usize::MAX) - current)
        };
        let increment = Self::choose(compact, current, current);
        Ok(current
            .saturating_add(increment)
            .max(need)
            .max(floor)
            .min(ceiling))
    }
}

/// Prefer smaller increments for populations with many idle owners.
#[derive(Clone, Copy, Debug, Default)]
pub struct Compact;
/// Use geometric growth with conservative initial reservations.
#[derive(Clone, Copy, Debug, Default)]
pub struct Balanced;
/// Reserve additional space for successive writes.
#[derive(Clone, Copy, Debug, Default)]
pub struct Throughput;

impl sealed::Sealed for Compact {}
impl sealed::Sealed for Balanced {}
impl sealed::Sealed for Throughput {}
impl Profile for Compact {
    #[inline]
    fn choose(compact: usize, _: usize, _: usize) -> usize {
        compact
    }
}
impl Profile for Balanced {
    #[inline]
    fn choose(_: usize, balanced: usize, _: usize) -> usize {
        balanced
    }
}
impl Profile for Throughput {
    #[inline]
    fn choose(_: usize, _: usize, throughput: usize) -> usize {
        throughput
    }
}
