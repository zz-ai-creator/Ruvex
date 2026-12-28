//! Bounded, point-in-time projections of ordered fields.
use ruvex_identity::Error;
use ruvex_memory::StdVec;

/// Contiguous copies for repeated scans. A projection does not keep handles
/// alive or observe later edits. Store owned data or borrow immutable owners.
pub struct Projection<T> {
    lengths: StdVec<usize>,
    count: usize,
    items: StdVec<T>,
    uniform: Option<usize>,
    row_limit: usize,
    item_limit: usize,
}

impl<T> Projection<T> {
    /// Reserve the item budget. Uniform rows require no length array.
    pub fn new(rows: usize, items: usize) -> Result<Self, Error> {
        let lengths = StdVec::new();
        let mut data = StdVec::new();
        data.try_reserve_exact(items)
            .map_err(|_| Error::Allocation)?;
        Ok(Self {
            count: 0,
            uniform: Some(0),
            lengths,
            items: data,
            row_limit: rows,
            item_limit: items,
        })
    }

    pub fn clear(&mut self) {
        self.count = 0;
        self.uniform = Some(0);
        self.lengths.clear();
        self.items.clear();
    }

    /// Append one complete row. A failed conversion drops its partial row.
    pub fn append(
        &mut self,
        entries: impl ExactSizeIterator<Item = Result<T, Error>>,
    ) -> Result<(), Error> {
        let start = self.items.len();
        let n = entries.len();
        if self.count == self.row_limit || n > self.item_limit - start {
            return Err(Error::Limit);
        }
        let mixed = self.count != 0 && self.uniform != Some(n);
        if mixed && self.lengths.capacity() == 0 {
            self.lengths
                .try_reserve_exact(self.row_limit)
                .map_err(|_| Error::Allocation)?;
        }
        // Restore the previous row boundary even if a producer unwinds.
        struct Pending<'a, T>(&'a mut StdVec<T>, usize);
        impl<T> Drop for Pending<'_, T> {
            fn drop(&mut self) {
                self.0.truncate(self.1);
            }
        }
        let mut pending = Pending(&mut self.items, start);
        let end = start + n;
        for item in entries {
            let value = item?;
            if pending.0.len() == end {
                return Err(Error::Invalid);
            }
            pending.0.push_reserved(value);
        }
        if pending.0.len() != end {
            return Err(Error::Invalid);
        }
        pending.1 = end;
        if mixed {
            if let Some(previous) = self.uniform.take() {
                self.lengths.resize_reserved(self.count, previous);
            }
            self.lengths.push_reserved(n);
        } else {
            self.uniform = Some(n);
        }
        self.count += 1;
        Ok(())
    }

    /// Visit populated rows and empty rows in append order.
    pub fn rows(&self) -> impl ExactSizeIterator<Item = &[T]> {
        let mut rest = self.items.as_slice();
        (0..self.count).map(move |i| {
            let n = self.uniform.unwrap_or_else(|| self.lengths[i]);
            let (row, tail) = rest.split_at(n);
            rest = tail;
            row
        })
    }

    /// Traverse without a per-row width lookup when all rows have equal length.
    pub fn for_each_row(&self, mut visit: impl FnMut(&[T])) {
        if let Some(n) = self.uniform
            && n != 0
        {
            let mut data = self.items.as_slice();
            if let Some(block) = n.checked_mul(4) {
                while data.len() >= block {
                    let (group, tail) = data.split_at(block);
                    let (first, group) = group.split_at(n);
                    let (second, group) = group.split_at(n);
                    let (third, fourth) = group.split_at(n);
                    visit(first);
                    visit(second);
                    visit(third);
                    visit(fourth);
                    data = tail;
                }
            }
            while !data.is_empty() {
                let (row, tail) = data.split_at(n);
                visit(row);
                data = tail;
            }
        } else {
            for row in self.rows() {
                visit(row);
            }
        }
    }

    /// Dynamic backing capacity only. Excludes storage owned by each item.
    pub fn retained_bytes(&self) -> usize {
        self.items
            .capacity()
            .saturating_mul(size_of::<T>())
            .saturating_add(self.lengths.capacity().saturating_mul(size_of::<usize>()))
    }
}
