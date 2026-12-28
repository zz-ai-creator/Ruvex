//! Lazy pages for collections larger than one local identity namespace.
//! Each page owns a disjoint owner number. The page table never exposes
//! physical addresses, including when a page relocates its rows.
use super::{Arena, Brand, Domain, END, Error, Heap, Local, OWNERS, SLOTS, Ticket};
use core::num::NonZeroU16;
use ruvex_memory::StdVec;
struct Page<'id, T> {
    heap: Heap<'id, T>,
    next: u32,
}
pub struct Pages<'id, T> {
    pages: StdVec<Page<'id, T>>,
    first_owner: u16,
    available: u32,
    live: u32,
}
impl<'id> Domain<'id> {
    /// Reserve disjoint owner numbers in one step. The table is allocated
    /// up front. Row storage is lazy and bounded by the requested slot count.
    /// This consumes one owner per nonempty page, including the final partial page.
    pub fn pages<T>(&mut self, limit: u32) -> Result<Pages<'id, T>, Error> {
        self.paged(limit, SLOTS)
    }
    fn paged<T>(&mut self, limit: u32, per_page: u32) -> Result<Pages<'id, T>, Error> {
        if per_page == 0 || per_page > SLOTS {
            return Err(Error::Invalid);
        }
        let count = limit.div_ceil(per_page);
        if count > u32::from(OWNERS - self.issued) {
            return Err(Error::Limit);
        }
        let mut pages = StdVec::new();
        pages
            .try_reserve_exact(count as usize)
            .map_err(|_| Error::Allocation)?;
        let first_owner = self.issued + 1;
        let mut remaining = limit;
        for i in 0..count {
            let owner = NonZeroU16::new(first_owner + i as u16).ok_or(Error::Invalid)?;
            let slots = remaining.min(per_page);
            remaining -= slots;
            let heap = Heap {
                arena: Arena::new(owner, slots)?,
                id: self.id,
                exports: None,
                brand: Brand::default(),
            };
            pages.push_reserved(Page {
                heap,
                next: if i + 1 == count { END } else { i + 1 },
            });
        }
        self.issued += count as u16;
        Ok(Pages {
            pages,
            first_owner,
            available: if count == 0 { END } else { 0 },
            live: 0,
        })
    }
}
impl<'id, T> Pages<'id, T> {
    #[inline(always)]
    fn page_index(&self, key: Local<'id>) -> usize {
        ((key.0.stamp() >> 16) as u16).wrapping_sub(self.first_owner) as usize
    }
    pub fn len(&self) -> usize {
        self.live as usize
    }
    pub fn is_empty(&self) -> bool {
        self.live == 0
    }
    pub fn retained_bytes(&self) -> usize {
        self.pages
            .iter()
            .fold(self.pages.capacity() * size_of::<Page<T>>(), |n, p| {
                n.saturating_add(p.heap.retained_bytes())
            })
    }
    pub fn try_insert(&mut self, value: T) -> Result<Local<'id>, (Error, T)> {
        if self.available == END {
            return Err((Error::Limit, value));
        }
        let p = &mut self.pages[self.available as usize];
        let key = p.heap.try_insert(value)?;
        self.live += 1;
        if !p.heap.can_insert() {
            self.available = p.next;
            p.next = END;
        }
        Ok(key)
    }
    #[inline]
    pub fn get(&self, key: Local<'id>) -> Option<&T> {
        self.pages.get(self.page_index(key))?.heap.get(key)
    }
    pub fn get_mut(&mut self, key: Local<'id>) -> Option<&mut T> {
        let i = self.page_index(key);
        self.pages.get_mut(i)?.heap.get_mut(key)
    }
    pub fn remove(&mut self, key: Local<'id>) -> Option<T> {
        let i = self.page_index(key);
        let page = self.pages.get_mut(i)?;
        let was_full = !page.heap.can_insert();
        let v = page.heap.remove(key)?;
        self.live -= 1;
        if was_full && page.heap.can_insert() {
            page.next = self.available;
            self.available = i as u32;
        }
        Some(v)
    }
    pub fn export(&mut self, key: Local<'id>) -> Option<Ticket> {
        let i = self.page_index(key);
        self.pages.get_mut(i)?.heap.export(key)
    }
    pub fn import(&self, ticket: &Ticket) -> Option<Local<'id>> {
        // Select a candidate page only. A process-local ticket must still
        // match the page's export token and current generation.
        let i = self.page_index(Local(ticket.key, Brand::default()));
        self.pages.get(i)?.heap.import(ticket)
    }
    pub fn iter(&self) -> impl Iterator<Item = (Local<'id>, &T)> {
        self.pages.iter().flat_map(|p| p.heap.iter())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::with_domain;
    use alloc::vec::Vec;
    use core::num::NonZeroU64;
    #[test]
    fn partial_page_holes_do_not_duplicate_free_pages() {
        with_domain(NonZeroU64::MIN, |d| {
            let other = d.heap(1).unwrap().insert(0).unwrap();
            let mut store = d.paged(11, 4).unwrap();
            let cells = (0..11)
                .map(|i| store.try_insert(i).unwrap())
                .collect::<Vec<_>>();
            let later = d.heap(1).unwrap().insert(88).unwrap();
            assert_eq!(store.get(other), None);
            assert_eq!(store.get(later), None);
            assert_eq!(store.try_insert(55), Err((Error::Limit, 55)));
            for i in [10, 7, 4, 0, 2] {
                assert_eq!(store.remove(cells[i]), Some(i));
                assert_eq!(store.remove(cells[i]), None);
            }
            let keys = (11..16)
                .map(|v| store.try_insert(v).unwrap())
                .collect::<Vec<_>>();
            for (i, k) in keys.iter().enumerate() {
                assert_eq!(store.get(*k), Some(&(i + 11)));
            }
            assert_eq!(store.iter().count(), 11);
            assert_eq!(store.try_insert(22), Err((Error::Limit, 22)));
            for (k, v) in store.iter() {
                assert_eq!(store.get(k), Some(v))
            }
        })
    }
    #[test]
    fn page_reservation_is_atomic() {
        with_domain(NonZeroU64::MIN, |d| {
            assert!(matches!(d.pages::<u8>(u32::MAX), Err(Error::Limit)));
            let mut empty = d.pages::<u8>(0).unwrap();
            assert_eq!(empty.try_insert(1), Err((Error::Limit, 1)));
            let all = d.pages::<u8>(SLOTS * u32::from(OWNERS)).unwrap();
            assert!(all.is_empty());
            assert!(d.heap::<u8>(1).is_err());
        });
    }
}
