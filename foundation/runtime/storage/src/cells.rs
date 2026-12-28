use ruvex_identity::Error;
use ruvex_memory::StdVec;

/// The owner supplies the live length. It fits the inline array or equals
/// the heap vector's length. Only the live prefix owns value resources.
pub enum Cells<C: Copy, const N: usize> {
    Inline([C; N]),
    Heap(StdVec<C>),
}

impl<C: Copy, const N: usize> Cells<C, N> {
    pub fn new(empty: C) -> Self {
        Self::Inline([empty; N])
    }

    pub fn with_capacity(n: usize, empty: C) -> Result<Self, Error> {
        if n <= N {
            return Ok(Self::new(empty));
        }
        let mut cells = StdVec::new();
        ruvex_memory::reserve_to(&mut cells, n, usize::MAX).map_err(|e| match e {
            ruvex_memory::Error::Limit => Error::Limit,
            _ => Error::Allocation,
        })?;
        Ok(Self::Heap(cells))
    }

    pub fn compact_after(&self, n: usize, empty: C) -> Result<Option<Self>, Error> {
        let Self::Heap(values) = self else {
            return Ok(None);
        };
        if n.saturating_mul(4) >= values.capacity() || n <= N / 2 {
            return Ok(None);
        }
        let mut next = Self::with_capacity(n, empty)?;
        match &mut next {
            Self::Inline(cells) => cells[..n].copy_from_slice(&values[..n]),
            Self::Heap(cells) => cells.copy_reserved(&values[..n]),
        }
        Ok(Some(next))
    }

    pub fn slice(&self, len: usize) -> &[C] {
        match self {
            Self::Inline(cells) => &cells[..len],
            Self::Heap(cells) => cells,
        }
    }

    pub fn slice_mut(&mut self, len: usize) -> &mut [C] {
        match self {
            Self::Inline(cells) => &mut cells[..len],
            Self::Heap(cells) => cells,
        }
    }

    pub fn ensure_one(&mut self, len: usize, limit: u32) -> Result<(), Error> {
        self.ensure_one_for::<ruvex_memory::Balanced>(len, limit)
    }

    /// Capacity depends only on prior storage and the selected profile.
    #[inline]
    pub fn ensure_one_for<P: ruvex_memory::Profile>(
        &mut self,
        len: usize,
        limit: u32,
    ) -> Result<(), Error> {
        let limit = limit as usize;
        if len >= limit {
            return Err(Error::Limit);
        }
        match self {
            Self::Inline(_) if len < N => return Ok(()),
            Self::Heap(cells) if len < cells.capacity() => return Ok(()),
            _ => {}
        }
        self.grow::<P>(len, limit)
    }

    // Keep reservation policy and allocation outside the common append.
    #[inline(never)]
    fn grow<P: ruvex_memory::Profile>(&mut self, len: usize, limit: usize) -> Result<(), Error> {
        // Amortize the first spill without imposing a large minimum on wide cells.
        let floor = match self {
            Self::Inline(_) => P::choose(0, 0, 16).min(256 / size_of::<C>().max(1)),
            Self::Heap(_) => 0,
        };
        let target = P::grow::<C>(len, len + 1, limit, floor).map_err(|_| Error::Limit)?;
        match self {
            Self::Inline(cells) => {
                let mut next = StdVec::new();
                next.try_reserve_exact(target)
                    .map_err(|_| Error::Allocation)?;
                next.copy_reserved(cells);
                *self = Self::Heap(next);
                Ok(())
            }
            Self::Heap(cells) => cells
                .try_reserve_exact(target - len)
                .map_err(|_| Error::Allocation),
        }
    }

    /// Requires a successful ensure_one at this length with no intervening resize.
    pub fn push(&mut self, len: usize, cell: C) {
        match self {
            Self::Inline(cells) => cells[len] = cell,
            Self::Heap(cells) => cells.push_reserved(cell),
        }
    }

    pub fn retained_bytes(&self) -> usize {
        match self {
            Self::Inline(_) => 0,
            Self::Heap(cells) => cells.retained_bytes(),
        }
    }

    /// The owner has already cleared the discarded cells. Leave room for
    /// regrowth before returning to inline storage to avoid boundary churn.
    pub fn truncate(&mut self, len: usize, empty: C) {
        if let Self::Heap(cells) = self {
            cells.truncate(len);
            if len <= N / 2 {
                let mut local = [empty; N];
                local[..len].copy_from_slice(cells);
                *self = Self::Inline(local);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn growth_limits_and_shrink_preserve_the_live_prefix() {
        fn check<const N: usize>() {
            let mut cells = Cells::<u32, N>::new(0);
            assert_eq!(cells.ensure_one(0, 0), Err(Error::Limit));
            for len in 0..7 {
                cells.ensure_one(len, 7).unwrap();
                cells.push(len, len as u32 + 1);
                assert_eq!(cells.retained_bytes() == 0, len < N);
            }
            assert_eq!(cells.ensure_one(7, 7), Err(Error::Limit));
            assert_eq!(cells.slice(7), &[1, 2, 3, 4, 5, 6, 7]);
            if N > 0 {
                let bytes = cells.retained_bytes();
                cells.slice_mut(7)[N..].fill(0);
                cells.truncate(N, 0);
                assert_eq!(cells.retained_bytes(), bytes);
            }
            let keep = N / 2;
            let len = if N == 0 { 7 } else { N };
            cells.slice_mut(len)[keep..].fill(0);
            cells.truncate(keep, 0);
            assert_eq!(cells.retained_bytes(), 0);
            assert_eq!(cells.slice(keep), &[1, 2][..keep]);
        }
        check::<0>();
        check::<1>();
        check::<2>();
        check::<4>();
    }

    #[test]
    fn spill_preferences_respect_a_shorter_budget() {
        use ruvex_memory::{Balanced, Compact, Profile, Throughput};
        fn check<P: Profile>(expected: usize, limit: u32) {
            let mut cells = Cells::<u64, 4>::new(0);
            for i in 0..5 {
                cells.ensure_one_for::<P>(i, limit).unwrap();
                cells.push(i, i as u64);
            }
            assert_eq!(cells.slice(5), &[0, 1, 2, 3, 4]);
            assert_eq!(cells.retained_bytes(), expected * 8);
        }
        check::<Compact>(6, 40);
        check::<Balanced>(8, 40);
        check::<Throughput>(16, 40);
        check::<Throughput>(5, 5);
    }
}
