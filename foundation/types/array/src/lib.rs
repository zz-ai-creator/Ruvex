//! Bounded own indexed elements. Length is independent of allocation.
//! An unoccupied cell differs from a present undefined value. The array
//! keeps a contiguous dense range and a separate ordered sparse tail.
//! Descriptors, inherited properties and the non-index key 2^32-1 belong
//! to the object layer.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;
use crate::identity::{Domain, Error, Heap, Local};
use crate::value::{Escapes, Layout, Scalar, Slot};
use alloc::boxed::Box;
use ruvex_identity as identity;
use ruvex_memory::StdVec;
pub use ruvex_memory::{Balanced, Compact, Profile, Throughput};
use ruvex_value as value;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Limits {
    /// Maximum number of directly addressed cells, including holes.
    pub dense: u32,
    /// Maximum number of populated keys outside the dense range.
    pub sparse: u32,
    /// Maximum live numeric payloads requiring an escape in packed storage.
    pub escapes: u32,
}

// Each occupied word owns exactly one value. Both supported cell widths
// have a spare representation for None, including when the value is a
// conflicting numeric NaN. A hole never borrows or owns an escape root.
const _: () = {
    assert!(size_of::<Option<Scalar<'_>>>() == size_of::<Scalar<'_>>());
    assert!(size_of::<Option<crate::value::Boxed<'_>>>() == size_of::<crate::value::Boxed<'_>>());
};

// Keep the common array header independent of a private heap, extra
// register storage and a second allocation for presence metadata. A side
// record is created only when a private numeric owner is requested or a
// sparse index is first admitted. Its size is independent of the element count.
struct Side<'d, L: Layout<'d>> {
    escapes: Escapes<'d>,
    // Keep the two lanes in lockstep. Separate keys avoid per-entry padding
    // and let binary search touch only the index lane.
    keys: StdVec<u32>,
    sparse: StdVec<L::Cell>,
}

impl<'d, L: Layout<'d>> Side<'d, L> {
    // Use a fallible single-record allocation. A vector with capacity equal
    // to its length converts to a boxed slice without reallocating.
    fn allocate() -> Result<Box<[Self; 1]>, Error> {
        ruvex_memory::try_box(Self {
            escapes: Escapes::empty(),
            keys: StdVec::new(),
            sparse: StdVec::new(),
        })
        .map_err(|_| Error::Allocation)
    }
}

pub struct Array<'d, L: Layout<'d>, P: Profile = Balanced> {
    profile: core::marker::PhantomData<P>,
    cells: StdVec<Option<L::Cell>>,
    side: Option<Box<[Side<'d, L>; 1]>>,
    dense_limit: u32,
    sparse_limit: u32,
    length: u32,
    live: u32,
}

impl<'d, L: Layout<'d>, P: Profile> Array<'d, L, P> {
    pub fn new(domain: &mut Domain<'d>, limits: Limits) -> Result<Self, Error> {
        if limits.escapes > crate::identity::SLOTS {
            return Err(Error::Limit);
        }
        let mut side = None;
        if limits.escapes != 0 && (L::Cell::PACKED || L::Register::PACKED) {
            if domain.remaining_owners() == 0 {
                return Err(Error::Limit);
            }
            let mut extra = Side::allocate()?;
            extra[0].escapes = Escapes::new(domain, limits.escapes, true)?;
            side = Some(extra);
        }
        Ok(Self {
            profile: core::marker::PhantomData,
            cells: StdVec::new(),
            side,
            dense_limit: limits.dense,
            sparse_limit: limits.sparse,
            length: 0,
            live: 0,
        })
    }

    fn tail(&self) -> &[u32] {
        self.side.as_deref().map_or(&[], |[side]| &side.keys)
    }

    fn ensure_side(&mut self) -> Result<&mut Side<'d, L>, Error> {
        if self.side.is_none() {
            self.side = Some(Side::allocate()?);
        }
        Ok(&mut self.side.as_deref_mut().expect("side allocated")[0])
    }

    #[inline(always)]
    fn put(
        cell: &mut Option<L::Cell>,
        side: Option<&mut [Side<'d, L>; 1]>,
        value: Scalar<'d>,
    ) -> Result<bool, Error> {
        let owner = side.map(|[s]| &mut s.escapes);
        if let Some(word) = cell {
            word.put_in(value, owner)?;
            return Ok(false);
        }
        *cell = Some(Self::fresh(value, owner)?);
        Ok(true)
    }

    pub fn len(&self) -> u32 {
        self.length
    }

    pub fn is_empty(&self) -> bool {
        self.length == 0
    }

    pub fn populated(&self) -> usize {
        self.live as usize
    }

    /// Addressable range, including holes. Shrinking length retains capacity.
    pub fn dense_len(&self) -> usize {
        self.cells.len()
    }

    pub fn sparse_len(&self) -> usize {
        self.tail().len()
    }

    pub fn escapes(&self) -> usize {
        self.side.as_deref().map_or(0, |[s]| s.escapes.len())
    }

    /// Recover retired numeric slots after clearing the last escaped element.
    pub fn reclaim_escapes(&mut self, domain: &mut Domain<'d>) -> Result<u32, Error> {
        self.side
            .as_deref_mut()
            .map_or(Ok(0), |[s]| s.escapes.reclaim(domain))
    }

    /// Rotate exhausted generations and remap both regions without allocation.
    pub fn refresh_escapes(&mut self, domain: &mut Domain<'d>) -> Result<bool, Error> {
        let Some([side]) = self.side.as_deref_mut() else {
            return Ok(false);
        };
        let Some(remap) = side.escapes.rotate(domain)? else {
            return Ok(false);
        };
        for word in self
            .cells
            .iter_mut()
            .flatten()
            .chain(side.sparse.iter_mut())
        {
            word.remap_escape(&remap);
        }
        Ok(true)
    }

    #[cfg(feature = "storage-audit")]
    #[doc(hidden)]
    pub fn storage_observation(&self) -> (usize, usize, usize) {
        (
            self.cells.as_ptr().addr(),
            self.cells.capacity(),
            self.cells.len() * size_of::<Option<L::Cell>>(),
        )
    }

    pub fn retained_bytes(&self) -> usize {
        self.cells.retained_bytes()
            + usize::from(self.side.is_some()) * size_of::<Side<'d, L>>()
            + self.side.as_deref().map_or(0, |[s]| {
                s.escapes.retained_bytes() + s.sparse.retained_bytes() + s.keys.retained_bytes()
            })
    }

    fn distant(&self, index: u32) -> Result<Option<usize>, Error> {
        if index >= self.length {
            return if index == u32::MAX {
                Err(Error::Invalid)
            } else {
                Ok(None)
            };
        }
        Ok(self.tail().binary_search(&index).ok())
    }

    #[inline]
    pub fn has(&self, index: u32) -> Result<bool, Error> {
        if let Some(cell) = self.cells.get(index as usize) {
            return Ok(cell.is_some());
        }
        Ok(self.distant(index)?.is_some())
    }

    /// Borrow one existing element, preserving the distinction between
    /// a hole and an occupied slot whose value is undefined.
    #[inline]
    pub fn get_ref(&self, index: u32) -> Result<Option<value::CellRef<'_, 'd, L::Cell>>, Error> {
        let cell = match self.cells.get(index as usize) {
            Some(cell) => cell.as_ref(),
            None => self.sparse_word(index)?,
        };
        Ok(cell.map(|v| value::CellRef::new(v, self.side.as_deref().map(|[s]| &s.escapes))))
    }

    /// None means no own element, including positions beyond the length.
    #[inline]
    pub fn get(&self, index: u32) -> Result<Option<Scalar<'d>>, Error> {
        let cell = match self.cells.get(index as usize) {
            Some(cell) => *cell,
            None => self.sparse_word(index)?.copied(),
        };
        L::Cell::read_cell(cell, self.side.as_deref().map(|[s]| &s.escapes))
    }

    #[inline(never)]
    fn sparse_word(&self, index: u32) -> Result<Option<&L::Cell>, Error> {
        Ok(self
            .distant(index)?
            .map(|slot| &self.side.as_deref().expect("sparse region")[0].sparse[slot]))
    }

    #[inline(always)]
    fn fresh(value: Scalar<'d>, escapes: Option<&mut Escapes<'d>>) -> Result<L::Cell, Error> {
        let mut word = L::Cell::EMPTY;
        word.put_in(value, escapes)?;
        Ok(word)
    }

    #[inline(always)]
    pub fn set(&mut self, index: u32, value: Scalar<'d>) -> Result<(), Error> {
        if let Some(cell) = self.cells.get_mut(index as usize) {
            if !Self::put(cell, self.side.as_deref_mut(), value)? {
                return Ok(());
            }
        } else if index == u32::MAX {
            return Err(Error::Invalid);
        } else if index >= self.length {
            self.insert(index, self.tail().len(), value)?;
        } else {
            match self.tail().binary_search(&index) {
                Ok(pos) => {
                    let s = &mut self.side.as_deref_mut().expect("sparse region")[0];
                    return s.sparse[pos].put(value, &mut s.escapes);
                }
                Err(pos) => self.insert(index, pos, value)?,
            }
        }
        self.length = self.length.max(index + 1);
        self.live += 1;
        Ok(())
    }

    #[inline]
    pub fn push(&mut self, value: Scalar<'d>) -> Result<u32, Error> {
        let index = self.length;
        if let Some(cell) = self.cells.get_mut(index as usize) {
            *cell = Some(Self::fresh(
                value,
                self.side.as_deref_mut().map(|[s]| &mut s.escapes),
            )?);
        } else if index == u32::MAX {
            return Err(Error::Limit);
        } else {
            self.insert(index, self.tail().len(), value)?;
        }
        self.length = index + 1;
        self.live += 1;
        Ok(self.length)
    }

    // A contiguous insertion has no sparse values to move if the tail is
    // empty. Keep the ordinary doubling policy, including extent and limits.
    #[inline]
    fn adjacent(&mut self, index: u32, value: Scalar<'d>) -> Result<(), Error> {
        let target = ruvex_memory::next_capacity(
            index as usize,
            (index + 1) as usize,
            self.dense_limit as usize,
        );
        if self.cells.capacity() < target {
            // Only spare capacity varies. Changing the logical dense extent
            // would also change which sparse writes fit under the quota.
            // Keep Compact singletons small. Once a second value arrives,
            // share the regular byte floor to avoid consecutive tiny grows.
            let regular = (48 / size_of::<L::Cell>()).max(4);
            let compact = if index == 0 { 1 } else { regular };
            let floor = P::choose(compact, regular, 8);
            self.reserve_dense(target.max(floor).min(self.dense_limit as usize))?;
        }
        let owner = self.side.as_deref_mut().map(|[s]| &mut s.escapes);
        let word = Self::fresh(value, owner)?;
        self.cells.push_reserved(Some(word));
        self.cells.resize_reserved(target, None);
        Ok(())
    }

    fn next_dense(&self, index: u32) -> u32 {
        let dense = self.cells.len() as u32;
        let tail = self.tail();
        if index != dense && tail.len() < self.sparse_limit as usize {
            return dense;
        }
        let lowest = index.min(tail.first().copied().unwrap_or(index));
        if lowest >= self.dense_limit {
            return dense;
        }
        ruvex_memory::next_capacity(
            dense as usize,
            (lowest + 1) as usize,
            self.dense_limit as usize,
        ) as u32
    }

    // Capacity may change, but neither the visible elements nor their
    // positions change until allocation and encoding both succeed.
    #[inline(never)]
    fn prepare(&mut self, index: u32) -> Result<(usize, usize), Error> {
        let dense = self.next_dense(index);
        let promote = if dense as usize > self.cells.len() {
            self.tail().partition_point(|&k| k < dense)
        } else {
            0
        };
        let count = self.tail().len() - promote + usize::from(index >= dense);
        let limit = self.sparse_limit as usize;
        if count > limit {
            return Err(Error::Limit);
        }
        if count > 0 {
            let side = self.ensure_side()?;
            ruvex_memory::reserve_pair_for::<P, _, _>(
                &mut side.keys,
                &mut side.sparse,
                count,
                limit,
            )?;
        }
        let dense = dense as usize;
        self.reserve_dense(dense)?;
        Ok((dense, promote))
    }

    #[inline(never)]
    fn reserve_dense(&mut self, dense: usize) -> Result<(), Error> {
        ruvex_memory::reserve_to(&mut self.cells, dense, self.dense_limit as usize)
    }

    #[inline(always)]
    fn insert(&mut self, index: u32, pos: usize, value: Scalar<'d>) -> Result<(), Error> {
        if index as usize == self.cells.len() && index < self.dense_limit && self.tail().is_empty()
        {
            return self.adjacent(index, value);
        }
        let (dense, promote) = self.prepare(index)?;
        let owner = self.side.as_deref_mut().map(|[s]| &mut s.escapes);
        let word = Self::fresh(value, owner)?;
        self.publish(index, pos, dense, promote, word);
        Ok(())
    }

    // Move encoded slots, preserving their original ownership.
    #[inline(never)]
    fn publish(&mut self, index: u32, pos: usize, dense: usize, promote: usize, word: L::Cell) {
        self.cells.resize_reserved(dense, None);
        if promote != 0 {
            let [side] = self.side.as_deref_mut().expect("sparse region");
            for (key, cell) in side.keys.drain(..promote).zip(side.sparse.drain(..promote)) {
                self.cells[key as usize] = Some(cell);
            }
        }
        if (index as usize) < dense {
            self.cells[index as usize] = Some(word);
        } else {
            let [side] = self.side.as_deref_mut().expect("sparse region");
            side.keys.insert_reserved(pos - promote, index);
            side.sparse.insert_reserved(pos - promote, word);
        }
    }

    /// Delete an own element without changing length.
    pub fn delete(&mut self, index: u32) -> Result<bool, Error> {
        if let Some(cell) = self.cells.get_mut(index as usize) {
            let Some(word) = cell else { return Ok(false) };
            word.put_in(
                Scalar::Undefined,
                self.side.as_deref_mut().map(|[s]| &mut s.escapes),
            )?;
            *cell = None;
        } else if let Some(i) = self.distant(index)? {
            let s = &mut self.side.as_deref_mut().expect("sparse region")[0];
            s.sparse[i].put(Scalar::Undefined, &mut s.escapes)?;
            s.keys.remove(i);
            s.sparse.remove(i);
        } else {
            return Ok(false);
        }
        self.live -= 1;
        Ok(true)
    }

    /// Holes beyond the dense extent cost no storage.
    pub fn set_len(&mut self, length: u32) -> Result<(), Error> {
        if length < self.length && self.live != 0 {
            let end = (self.length as usize).min(self.cells.len());
            let mut owner = self.side.as_deref_mut().map(|[s]| &mut s.escapes);
            for cell in &mut self.cells[(length as usize).min(end)..end] {
                if let Some(word) = cell {
                    word.put_in(Scalar::Undefined, owner.as_deref_mut())?;
                    *cell = None;
                    self.live -= 1;
                }
            }
            if let Some([s]) = self.side.as_deref_mut() {
                let keep = s.keys.partition_point(|&k| k < length);
                for word in &mut s.sparse[keep..] {
                    word.put(Scalar::Undefined, &mut s.escapes)?;
                }
                self.live -= (s.sparse.len() - keep) as u32;
                s.keys.truncate(keep);
                s.sparse.truncate(keep);
            }
        }
        self.length = length;
        Ok(())
    }

    fn occupied(&self) -> impl Iterator<Item = &L::Cell> {
        let end = (self.length as usize).min(self.cells.len());
        self.cells[..end].iter().flatten().chain(
            self.side
                .as_deref()
                .map_or(&[][..], |[s]| s.sparse.as_slice()),
        )
    }

    fn scan(
        &self,
        mut visit: impl FnMut(Scalar<'d>, Local<'d>) -> Result<(), Error>,
    ) -> Result<usize, Error> {
        let mut count = 0;
        let empty = Escapes::empty();
        let owner = self.side.as_deref().map_or(&empty, |[s]| &s.escapes);
        for word in self.occupied() {
            if let Some((value, key)) = word.rooted_value(owner)? {
                visit(value, key)?;
                count += 1;
            }
        }
        Ok(count)
    }

    /// Enumerate duplicate roots in ascending element order. The owner
    /// must validate all generations before reclaiming storage.
    pub fn visit_roots(&self, mut visit: impl FnMut(Scalar<'d>)) -> Result<usize, Error> {
        self.scan(|value, _| {
            visit(value);
            Ok(())
        })
    }

    pub fn trace<'a, T>(
        &self,
        heap: &'a Heap<'d, T>,
        mut visit: impl FnMut(Local<'d>, &'a T),
    ) -> Result<usize, Error> {
        let mut count = 0;
        let empty = Escapes::empty();
        let owner = self.side.as_deref().map_or(&empty, |[s]| &s.escapes);
        for word in self.occupied() {
            if let Some(key) = word.root(owner)? {
                visit(key, heap.get(key).ok_or(Error::Invalid)?);
                count += 1;
            }
        }
        Ok(count)
    }

    pub fn trace_typed<O, S, Y, I>(
        &self,
        objects: &Heap<'d, O>,
        strings: &Heap<'d, S>,
        symbols: &Heap<'d, Y>,
        words: &Heap<'d, I>,
        mut visit: impl FnMut(Scalar<'d>),
    ) -> Result<usize, Error> {
        self.scan(|value, key| {
            value.validate_root(key, objects, strings, symbols, words)?;
            visit(value);
            Ok(())
        })
    }
}

/// A borrowed sparse-lane position. Dense lookups need no feedback.
/// The borrow prevents movements and pins neither a value nor a heap root.
pub struct Reader<'a, 'd, L: Layout<'d>, P: Profile> {
    array: &'a Array<'d, L, P>,
    last: Option<usize>,
}
impl<'d, L: Layout<'d>, P: Profile> Array<'d, L, P> {
    pub fn reader(&self) -> Reader<'_, 'd, L, P> {
        Reader {
            array: self,
            last: None,
        }
    }
}
impl<'d, L: Layout<'d>, P: Profile> Reader<'_, 'd, L, P> {
    pub fn clear(&mut self) {
        self.last = None;
    }
    /// Returns the live cell and whether a sparse search was avoided.
    #[inline]
    pub fn read(&mut self, index: u32) -> Result<(Option<Scalar<'d>>, bool), Error> {
        let array = self.array;
        if let Some(cell) = array.cells.get(index as usize) {
            return Ok((
                L::Cell::read_cell(*cell, array.side.as_deref().map(|[s]| &s.escapes))?,
                false,
            ));
        }
        let Some([side]) = array.side.as_deref() else {
            return array.get(index).map(|v| (v, false));
        };
        let cached = self.last.filter(|&i| side.keys[i] == index);
        let pos = match cached {
            Some(i) => i,
            None => {
                let Some(i) = array.distant(index)? else {
                    return Ok((None, false));
                };
                self.last = Some(i);
                i
            }
        };
        Ok((
            L::Cell::read_cell(Some(side.sparse[pos]), Some(&side.escapes))?,
            cached.is_some(),
        ))
    }
}

#[cfg(test)]
mod growth_tests {
    use super::*;
    #[test]
    fn compact_spare_capacity_does_not_create_dense_slots() {
        identity::with_domain(core::num::NonZeroU64::MIN, |d| {
            for dense in 1..=5 {
                let mut a = Array::<value::Packed, Compact>::new(
                    d,
                    Limits {
                        dense,
                        sparse: 0,
                        escapes: 0,
                    },
                )
                .unwrap();
                for n in 1..=dense {
                    assert_eq!(a.push(Scalar::Null), Ok(n));
                    assert_eq!(a.len(), n);
                    assert_eq!(a.get(n), Ok(None));
                    if n <= 2 {
                        assert_eq!(a.cells.len(), n as usize);
                    }
                }
                assert_eq!(a.push(Scalar::Null), Err(Error::Limit));
                assert_eq!(a.len(), dense);
            }
        });
    }
}
