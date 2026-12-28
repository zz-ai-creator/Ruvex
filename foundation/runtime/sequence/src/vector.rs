use super::{
    BulkWrite, Error, Growable, Reservable, Sequence, Transferable,
    api::{required, reserve_end, slice_traits},
};
use super::{Freezable, Segmented};
use core::ops::{Deref, DerefMut};
use ruvex_memory::StdVec;

pub struct FixedVec<T, const N: usize> {
    data: [T; N],
    len: usize,
}
impl<T: Copy + Default, const N: usize> Default for FixedVec<T, N> {
    fn default() -> Self {
        Self {
            data: [T::default(); N],
            len: 0,
        }
    }
}
impl<T, const N: usize> FixedVec<T, N> {
    pub fn as_slice(&self) -> &[T] {
        self
    }
}
impl<T, const N: usize> Deref for FixedVec<T, N> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        &self.data[..self.len]
    }
}
impl<T, const N: usize> DerefMut for FixedVec<T, N> {
    fn deref_mut(&mut self) -> &mut [T] {
        &mut self.data[..self.len]
    }
}
slice_traits!([T,const N:usize] FixedVec<T,N>);
impl<T: Copy, const N: usize> Sequence<T> for FixedVec<T, N> {
    fn len(&self) -> usize {
        self.len
    }
    fn limit(&self) -> usize {
        N
    }
    fn capacity(&self) -> usize {
        N
    }
    fn get(&self, i: usize) -> Option<&T> {
        self.as_slice().get(i)
    }
    fn get_mut(&mut self, i: usize) -> Option<&mut T> {
        self.as_mut().get_mut(i)
    }
}
impl<T: Copy, const N: usize> Growable<T> for FixedVec<T, N> {
    fn try_push(&mut self, v: T) -> Result<(), Error> {
        let i = self.len;
        *self.data.get_mut(i).ok_or(Error::Limit)? = v;
        self.len = i + 1;
        Ok(())
    }
    fn pop(&mut self) -> Option<T> {
        self.len = self.len.checked_sub(1)?;
        Some(self.data[self.len])
    }
    fn truncate(&mut self, n: usize) {
        self.len = self.len.min(n)
    }
}
impl<T: Copy, const N: usize> Reservable<T> for FixedVec<T, N> {
    fn try_reserve(&mut self, n: usize) -> Result<(), Error> {
        required(self.len, n, N).map(|_| ())
    }
}
impl<T: Copy, const N: usize> BulkWrite<T> for FixedVec<T, N> {
    fn try_extend_from_slice(&mut self, src: &[T]) -> Result<(), Error> {
        let end = required(self.len, src.len(), N)?;
        self.data[self.len..end].copy_from_slice(src);
        self.len = end;
        Ok(())
    }
}
impl<T: Copy, const N: usize> Transferable<T> for FixedVec<T, N> {
    fn try_into_vec(self) -> Result<StdVec<T>, Error> {
        let mut v = StdVec::new();
        ruvex_memory::reserve_to(&mut v, self.len, N)?;
        v.copy_reserved(&self);
        Ok(v)
    }
}
enum Backing<T, const N: usize> {
    Local(FixedVec<T, N>),
    Heap(StdVec<T>),
}
pub struct InlineVec<T, const N: usize> {
    storage: Backing<T, N>,
    limit: usize,
}
impl<T: Copy + Default, const N: usize> InlineVec<T, N> {
    pub fn new(limit: usize) -> Self {
        Self {
            storage: Backing::Local(FixedVec::default()),
            limit,
        }
    }
}
impl<T, const N: usize> InlineVec<T, N> {
    pub fn as_slice(&self) -> &[T] {
        self
    }
    pub fn is_inline(&self) -> bool {
        matches!(self.storage, Backing::Local(_))
    }
}
impl<T: Copy, const N: usize> InlineVec<T, N> {
    #[inline(never)]
    fn grow_one(&mut self, item: T) -> Result<(), Error> {
        self.try_reserve(1)?;
        let Backing::Heap(v) = &mut self.storage else {
            unreachable!()
        };
        v.push_reserved(item);
        Ok(())
    }
    pub fn freeze(self) -> Result<FrozenSlice<T>, Error> {
        self.try_into_vec().map(FrozenSlice)
    }
}
impl<T, const N: usize> Deref for InlineVec<T, N> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        match &self.storage {
            Backing::Local(v) => v,
            Backing::Heap(v) => v,
        }
    }
}
impl<T, const N: usize> DerefMut for InlineVec<T, N> {
    fn deref_mut(&mut self) -> &mut [T] {
        match &mut self.storage {
            Backing::Local(v) => v,
            Backing::Heap(v) => v,
        }
    }
}
slice_traits!([T,const N:usize] InlineVec<T,N>);
impl<T: Copy, const N: usize> Sequence<T> for InlineVec<T, N> {
    fn len(&self) -> usize {
        self.as_slice().len()
    }
    fn limit(&self) -> usize {
        self.limit
    }
    fn capacity(&self) -> usize {
        match &self.storage {
            Backing::Local(_) => N,
            Backing::Heap(v) => v.capacity(),
        }
        .min(self.limit)
    }
    fn get(&self, i: usize) -> Option<&T> {
        self.as_slice().get(i)
    }
    fn get_mut(&mut self, i: usize) -> Option<&mut T> {
        self.as_mut().get_mut(i)
    }
}
impl<T: Copy, const N: usize> Growable<T> for InlineVec<T, N> {
    #[inline]
    fn try_push(&mut self, item: T) -> Result<(), Error> {
        match &mut self.storage {
            Backing::Local(v) if v.len < N && v.len < self.limit => v.try_push(item),
            Backing::Heap(v) if v.len() < self.limit && v.len() < v.capacity() => {
                v.push_reserved(item);
                Ok(())
            }
            _ => self.grow_one(item),
        }
    }
    fn pop(&mut self) -> Option<T> {
        match &mut self.storage {
            Backing::Local(v) => v.pop(),
            Backing::Heap(v) => v.pop(),
        }
    }
    fn truncate(&mut self, n: usize) {
        match &mut self.storage {
            Backing::Local(v) => v.truncate(n),
            Backing::Heap(v) => v.truncate(n),
        }
    }
}
impl<T: Copy, const N: usize> Reservable<T> for InlineVec<T, N> {
    fn try_reserve(&mut self, n: usize) -> Result<(), Error> {
        match &mut self.storage {
            Backing::Heap(v) => reserve_end(v, required(v.len(), n, self.limit)?, self.limit),
            Backing::Local(v) => {
                let need = required(v.len, n, self.limit)?;
                if need > N {
                    let mut next = StdVec::new();
                    let target = ruvex_memory::grow_to::<T>(N, need, self.limit)?;
                    ruvex_memory::reserve_to(&mut next, target, self.limit)?;
                    next.copy_reserved(v.as_slice());
                    self.storage = Backing::Heap(next);
                }
                Ok(())
            }
        }
    }
}
impl<T: Copy, const N: usize> BulkWrite<T> for InlineVec<T, N> {
    fn try_extend_from_slice(&mut self, src: &[T]) -> Result<(), Error> {
        self.try_reserve(src.len())?;
        match &mut self.storage {
            Backing::Local(v) => v.try_extend_from_slice(src),
            Backing::Heap(v) => {
                v.copy_reserved(src);
                Ok(())
            }
        }
    }
}
impl<T: Copy, const N: usize> Transferable<T> for InlineVec<T, N> {
    fn try_into_vec(self) -> Result<StdVec<T>, Error> {
        match self.storage {
            Backing::Local(v) => v.try_into_vec(),
            Backing::Heap(v) => Ok(v),
        }
    }
}

/// Read-only without an implicit shrink allocation.
pub struct FrozenSlice<T>(StdVec<T>);
impl<T> FrozenSlice<T> {
    pub fn as_slice(&self) -> &[T] {
        &self.0
    }
    pub fn into_vec(self) -> StdVec<T> {
        self.0
    }
}
impl<T> From<StdVec<T>> for FrozenSlice<T> {
    fn from(v: StdVec<T>) -> Self {
        Self(v)
    }
}

/// Fixed power-of-two pages. The directory can grow without copying live items.
pub struct PagedVec<T, const N: usize> {
    pages: StdVec<StdVec<T>>,
    len: usize,
    limit: usize,
}
impl<T, const N: usize> PagedVec<T, N> {
    pub fn new(limit: usize) -> Self {
        const { assert!(N.is_power_of_two()) }
        Self {
            pages: StdVec::new(),
            len: 0,
            limit,
        }
    }
    // Keep allocation and directory growth out of the per-item loop.
    #[inline(never)]
    fn add_page(&mut self, item: T) -> Result<(), Error> {
        let mut page = StdVec::new();
        ruvex_memory::reserve_to(&mut page, N.min(self.limit - self.len), N)?;
        self.pages.try_reserve(1).map_err(|_| Error::Allocation)?;
        page.push_reserved(item);
        self.pages.push_reserved(page);
        Ok(())
    }
    pub fn chunks(&self) -> impl Iterator<Item = &[T]> {
        self.pages[..self.len.div_ceil(N)]
            .iter()
            .map(StdVec::as_slice)
    }

    /// Clear all values, retaining only the leading pages within the payload
    /// budget. Directory capacity is separate, as for ordinary clear().
    pub fn clear_retain(&mut self, mut payload_bytes: usize) {
        let mut keep = 0;
        for page in &mut self.pages {
            let Some(left) = payload_bytes.checked_sub(page.retained_bytes()) else {
                break;
            };
            payload_bytes = left;
            page.clear();
            keep += 1;
        }
        self.pages.truncate(keep);
        self.len = 0;
    }
}
impl<T, const N: usize> Growable<T> for PagedVec<T, N> {
    fn try_push(&mut self, item: T) -> Result<(), Error> {
        if self.len >= self.limit {
            return Err(Error::Limit);
        }
        let index = self.len / N;
        if let Some(page) = self.pages.get_mut(index) {
            page.push_reserved(item);
        } else {
            self.add_page(item)?;
        }
        self.len += 1;
        Ok(())
    }
    fn pop(&mut self) -> Option<T> {
        let last = self.len.checked_sub(1)?;
        let index = last / N;
        let page = &mut self.pages[index];
        let item = page.pop()?;
        if page.is_empty() {
            self.pages.truncate(index);
        }
        self.len = last;
        Some(item)
    }
    fn truncate(&mut self, n: usize) {
        if n == 0 {
            // Also release idle pages left by clear_retain.
            self.pages.clear();
            self.len = 0;
            return;
        }
        if n >= self.len {
            return;
        }
        self.pages.truncate(n.div_ceil(N));
        if let Some(last) = self.pages.last_mut() {
            last.truncate(1 + ((n - 1) & (N - 1)));
        }
        self.len = n;
    }
}
impl<T, const N: usize> Sequence<T> for PagedVec<T, N> {
    fn len(&self) -> usize {
        self.len
    }
    fn limit(&self) -> usize {
        self.limit
    }
    fn capacity(&self) -> usize {
        self.pages.len().saturating_mul(N).min(self.limit)
    }
    fn get_mut(&mut self, i: usize) -> Option<&mut T> {
        self.pages
            .get_mut(i >> N.trailing_zeros())?
            .get_mut(i & (N - 1))
    }
    fn get(&self, i: usize) -> Option<&T> {
        self.pages.get(i >> N.trailing_zeros())?.get(i & (N - 1))
    }
}

impl<T, const N: usize> FixedVec<T, N> {
    /// Adopt an initialized array at its full length, without a default fill.
    pub const fn from_array(data: [T; N]) -> Self {
        Self { data, len: N }
    }
    pub fn into_array(self) -> Result<[T; N], Self> {
        if self.len == N {
            Ok(self.data)
        } else {
            Err(self)
        }
    }
}
impl<T: Copy + Default, const N: usize> InlineVec<T, N> {
    /// Return small data to inline storage only at an explicit phase boundary.
    pub fn try_reinline(&mut self) -> bool {
        if let Backing::Heap(v) = &self.storage {
            if v.len() > N {
                return false;
            }
            let mut local = FixedVec::default();
            local.data[..v.len()].copy_from_slice(v);
            local.len = v.len();
            self.storage = Backing::Local(local);
        }
        true
    }
}
impl<T, const N: usize> PagedVec<T, N> {
    pub fn chunks_mut(&mut self) -> impl Iterator<Item = &mut [T]> {
        self.pages[..self.len.div_ceil(N)]
            .iter_mut()
            .map(StdVec::as_mut_slice)
    }
    /// Reserve all missing pages before publishing any element. Existing
    /// page addresses survive directory growth, including on rollback.
    pub fn try_append_pages(&mut self, mut src: &[T]) -> Result<(), Error>
    where
        T: Copy,
    {
        let end = required(self.len, src.len(), self.limit)?;
        let old = self.pages.len();
        let target = end.div_ceil(N);
        self.pages
            .try_reserve(target.saturating_sub(old))
            .map_err(|_| Error::Allocation)?;
        for i in old..target {
            let mut page = StdVec::new();
            if let Err(e) = ruvex_memory::reserve_to(&mut page, N.min(self.limit - i * N), N) {
                self.pages.truncate(old);
                return Err(e);
            }
            self.pages.push_reserved(page);
        }
        for page in &mut self.pages[self.len / N..target] {
            let (prefix, rest) = src.split_at(src.len().min(N - page.len()));
            page.copy_reserved(prefix);
            src = rest;
        }
        self.len = end;
        Ok(())
    }
}

impl<T, const N: usize> BulkWrite<T> for PagedVec<T, N> {
    fn try_extend_from_slice(&mut self, src: &[T]) -> Result<(), Error>
    where
        T: Copy,
    {
        self.try_append_pages(src)
    }
}
impl<T, const N: usize> Segmented<T> for PagedVec<T, N> {
    fn chunks<'a>(&'a self) -> impl Iterator<Item = &'a [T]>
    where
        T: 'a,
    {
        self.chunks()
    }
    fn chunks_mut<'a>(&'a mut self) -> impl Iterator<Item = &'a mut [T]>
    where
        T: 'a,
    {
        self.chunks_mut()
    }
}
impl<T> AsRef<[T]> for FrozenSlice<T> {
    fn as_ref(&self) -> &[T] {
        self.as_slice()
    }
}
impl<T: Copy, const N: usize> Freezable<T> for InlineVec<T, N> {
    type Frozen = FrozenSlice<T>;
    fn freeze(self) -> Result<Self::Frozen, Error> {
        self.freeze()
    }
}

impl<T: Copy, const N: usize> super::Writable<T> for FixedVec<T, N> {
    fn try_writer(&mut self, additional: usize) -> Result<super::BatchWriter<'_, T>, Error> {
        super::BatchWriter::local(&mut self.data, &mut self.len, additional)
    }
}

impl<T: Copy, const N: usize> super::Writable<T> for InlineVec<T, N> {
    fn try_writer(&mut self, additional: usize) -> Result<super::BatchWriter<'_, T>, Error> {
        self.try_reserve(additional)?;
        match &mut self.storage {
            Backing::Local(v) => v.try_writer(additional),
            Backing::Heap(v) => super::BatchWriter::reserved(v, additional),
        }
    }
}
