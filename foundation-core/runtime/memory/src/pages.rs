//! Owner-scoped typed pages. Slots are linear capabilities. A slot that is
//! discarded instead of returned stays charged until the pool is destroyed.
use super::{Budget, Error, class};
use crate::StdVec;
use core::marker::PhantomData;
const END: u32 = u32::MAX;
const PAGE: usize = 4096;
type Brand<'p> = PhantomData<fn(&'p ()) -> &'p ()>;

#[must_use = "return the slot to its owner to release the space"]
pub struct Slot<'p> {
    page: u32,
    index: u16,
    len: u16,
    brand: Brand<'p>,
}
struct Page<T> {
    data: StdVec<T>,
    free: StdVec<u16>,
    cursor: u16,
    width: usize,
    prev: u32,
    next: u32,
}
impl<T> Page<T> {
    fn bytes(&self) -> usize {
        self.data.capacity() * size_of::<T>() + self.free.capacity() * 2
    }
}
enum Entry<T> {
    Vacant(u32),
    Active(Page<T>),
}
pub struct PagePool<'p, T> {
    pages: StdVec<Entry<T>>,
    free: u32,
    heads: [u32; 13],
    budget: Budget,
    keep_empty: bool,
    brand: Brand<'p>,
}

/// Reserve a bounded directory. Buffers are allocated on first use.
/// The invariant lifetime prevents moving slots between pools.
/// ```compile_fail
/// use ruvex_memory::with_pages;
/// let escaped=with_pages::<u8,_>(8192,1,|p|p.take(3).unwrap());
/// ```
pub fn with_pages<T: Default + Copy, R>(
    limit: usize,
    max_pages: u32,
    run: impl for<'p> FnOnce(&mut PagePool<'p, T>) -> R,
) -> Result<R, Error> {
    if size_of::<T>() == 0 || size_of::<T>() > PAGE {
        return Err(Error::Invalid);
    }
    let mut budget = Budget::new(limit);
    let n = max_pages as usize;
    if n.checked_mul(size_of::<Entry<T>>())
        .is_none_or(|v| v > limit)
    {
        return Err(Error::Limit);
    }
    let mut pages = StdVec::new();
    pages.try_reserve_exact(n).map_err(|_| Error::Allocation)?;
    budget.charge(pages.capacity() * size_of::<Entry<T>>())?;
    for i in 0..max_pages {
        pages.push_reserved(Entry::Vacant(if i + 1 == max_pages { END } else { i + 1 }));
    }
    Ok(run(&mut PagePool {
        pages,
        free: if n == 0 { END } else { 0 },
        heads: [END; 13],
        budget,
        keep_empty: false,
        brand: PhantomData,
    }))
}
impl<'p, T: Copy + Default> PagePool<'p, T> {
    pub fn retained_bytes(&self) -> usize {
        self.budget.used()
    }
    fn page(&mut self, i: u32) -> &mut Page<T> {
        let Entry::Active(page) = &mut self.pages[i as usize] else {
            unreachable!()
        };
        page
    }
    fn link(&mut self, k: usize, i: u32) {
        let next = self.heads[k];
        self.heads[k] = i;
        if next != END {
            self.page(next).prev = i;
        }
        let page = self.page(i);
        page.next = next;
        page.prev = END;
    }
    fn unlink(&mut self, k: usize, i: u32) {
        let page = self.page(i);
        let (prev, next) = (page.prev, page.next);
        if prev == END {
            self.heads[k] = next;
        } else {
            self.page(prev).next = next;
        }
        if next != END {
            self.page(next).prev = prev;
        }
    }
    /// Enable reuse across bursts. Idle pages count toward both limits.
    pub fn retain_empty(&mut self, enabled: bool) {
        self.keep_empty = enabled;
        if !enabled {
            self.trim();
        }
    }
    /// Release idle pages without moving live slots. Linear in directory size.
    pub fn trim(&mut self) {
        for i in 0..self.pages.len() {
            if let Entry::Active(p) = &self.pages[i]
                && p.free.len() == p.cursor as usize
            {
                self.discard(i as u32, p.width.ilog2() as usize, false);
            }
        }
    }
    fn discard(&mut self, i: u32, k: usize, full: bool) {
        let bytes = self.page(i).bytes();
        if !full {
            self.unlink(k, i);
        }
        self.pages[i as usize] = Entry::Vacant(self.free);
        self.free = i;
        self.budget.release(bytes);
    }
    #[inline(never)]
    fn grow(&mut self, k: usize, width: usize) -> Result<u32, Error> {
        let n = (PAGE / size_of::<T>()) >> k;
        let total = n * width;
        let bytes = total * size_of::<T>() + 2 * n;
        if self.keep_empty && (self.free == END || bytes > self.budget.remaining()) {
            self.trim();
        }
        let id = self.free;
        if id == END {
            return Err(Error::Limit);
        }
        let Entry::Vacant(next) = self.pages[id as usize] else {
            unreachable!()
        };
        if bytes > self.budget.remaining() {
            return Err(Error::Limit);
        }
        let mut data = StdVec::new();
        let mut free = StdVec::new();
        data.try_reserve_exact(total)
            .map_err(|_| Error::Allocation)?;
        free.try_reserve_exact(n).map_err(|_| Error::Allocation)?;
        data.resize_reserved(total, T::default());
        let page = Page {
            cursor: 0,
            data,
            free,
            width,
            prev: END,
            next: END,
        };
        self.budget.charge(page.bytes())?;
        self.pages[id as usize] = Entry::Active(page);
        self.free = next;
        self.link(k, id);
        Ok(id)
    }
    /// Only initialized elements are exposed. Recycled contents can be stale.
    pub fn take(&mut self, len: usize) -> Result<Slot<'p>, Error> {
        let width = class(len)?;
        if width > PAGE / size_of::<T>() {
            return Err(Error::Limit);
        }
        let k = width.ilog2() as usize;
        let mut page = self.heads[k];
        if page == END {
            page = self.grow(k, width)?;
        }
        let p = self.page(page);
        let index = p.free.pop().unwrap_or_else(|| {
            let index = p.cursor;
            p.cursor += 1;
            index
        });
        if p.free.is_empty() && p.cursor as usize == p.data.len() >> k {
            self.unlink(k, page);
        }
        Ok(Slot {
            page,
            index,
            len: len as u16,
            brand: PhantomData,
        })
    }
    pub fn get(&self, id: &Slot<'p>) -> &[T] {
        let Entry::Active(page) = &self.pages[id.page as usize] else {
            unreachable!()
        };
        let start = page.width * id.index as usize;
        &page.data[start..start + id.len as usize]
    }
    pub fn get_mut(&mut self, id: &Slot<'p>) -> &mut [T] {
        let page = self.page(id.page);
        let start = page.width * id.index as usize;
        &mut page.data[start..start + id.len as usize]
    }
    pub fn release(&mut self, id: Slot<'p>) {
        let i = id.page;
        let keep = self.keep_empty;
        let p = self.page(i);
        let k = p.width.ilog2() as usize;
        let full = p.free.is_empty() && p.cursor as usize == p.data.len() >> k;
        p.free.push_reserved(id.index);
        if !keep && p.free.len() == p.cursor as usize {
            self.discard(i, k, full);
        } else if full {
            self.link(k, i);
        }
    }
}
