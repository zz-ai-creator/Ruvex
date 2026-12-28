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
        let limit = limit as usize;
        if len >= limit {
            return Err(Error::Limit);
        }
        match self {
            Self::Inline(_) if len < N => return Ok(()),
            Self::Heap(cells) if len < cells.capacity() => return Ok(()),
            _ => {}
        }
        let target = ruvex_memory::grow_to::<C>(len, len + 1, limit).map_err(|_| Error::Limit)?;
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
            Self::Heap(cells) => cells.capacity() * size_of::<C>(),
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
}
