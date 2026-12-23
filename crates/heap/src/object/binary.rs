//! One charge per backing reservation. Views trace the original object
//! rather than a borrowed slice or the bytes of an earlier allocation.
use super::*;
use ruvex_buffer::{Block, Error, View, Width};

mod element;
mod indexed;
mod transfer;
pub use element::Element;
pub use indexed::NumericKey;

#[derive(Clone, Copy)]
pub(crate) struct Layout {
    indexed: Option<Element>,
    pub(crate) buffer: Handle,
    bounds: ruvex_buffer::Bounds,
}

impl Layout {
    fn view(&self) -> View {
        self.bounds
            .view(self.indexed.map_or(Width::Byte, Element::width))
            .expect("validated view width")
    }
}

fn storage(error: Error) -> StorageError {
    match error {
        Error::Limit => StorageError::Limit,
        Error::Allocation => StorageError::Allocation,
        _ => StorageError::Kind,
    }
}

impl Heap {
    fn memory(&self, object: Handle) -> Result<Option<&Payload>, StorageError> {
        let Identity::Memory(h) = self.header(object)?.identity else {
            return Ok(None);
        };
        self.lookup(h).map(Some).ok_or(StorageError::InvalidHandle)
    }

    fn attach(&mut self, parent: Handle, data: Payload) -> Result<Handle, StorageError> {
        self.header(parent)?;
        let h = self.object()?;
        let key = self.publish(data, false)?;
        let head = self.header_mut(h)?;
        head.set_parent(h, Prototype::Link(parent))?;
        head.identity = Identity::Memory(key);
        Ok(h)
    }

    pub fn buffer_from_bytes(
        &mut self,
        parent: Handle,
        bytes: Vec<u8>,
    ) -> Result<Handle, StorageError> {
        self.reservation()?;
        let mut state = Vec::new();
        state.try_reserve_exact(1)?;
        state.push(Block::from_bytes(bytes, self.available()).map_err(storage)?);
        self.attach(parent, Payload::Bytes(state))
    }

    pub fn byte_buffer(
        &mut self,
        parent: Handle,
        len: usize,
        max: Option<usize>,
    ) -> Result<Handle, StorageError> {
        self.reservation()?;
        let mut state = Vec::new();
        state.try_reserve_exact(1)?;
        state.push(Block::new(len, max, self.available()).map_err(storage)?);
        self.attach(parent, Payload::Bytes(state))
    }

    pub fn shared_buffer(
        &mut self,
        parent: Handle,
        len: usize,
        max: Option<usize>,
    ) -> Result<Handle, StorageError> {
        self.reservation()?;
        let mut state = Vec::new();
        state.try_reserve_exact(1)?;
        state.push(Block::new_shared(len, max, self.available()).map_err(storage)?);
        self.attach(parent, Payload::Bytes(state))
    }

    #[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
    pub fn export_shared(&mut self, h: Handle) -> Result<crate::SharedBlock, StorageError> {
        let b = self.block(h)?.ok_or(StorageError::Kind)?;
        if !b.shared() {
            return Err(StorageError::Kind);
        }
        if let Some(handle) = b.exported() {
            return Ok(handle.clone());
        }
        let before = b.reserved();
        let available = self.available();
        self.reservation()?;
        let handle = self.block_mut(h)?.export(available).map_err(storage)?;
        self.resize_charge(before, handle.reserved());
        Ok(handle)
    }
    #[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
    pub fn import_shared(
        &mut self,
        parent: Handle,
        handle: crate::SharedBlock,
    ) -> Result<Handle, StorageError> {
        self.preflight(handle.reserved())?;
        self.reservation()?;
        let mut data = Vec::new();
        data.try_reserve_exact(1)?;
        data.push(Block::import(handle));
        self.attach(parent, Payload::Bytes(data))
    }
    pub fn same_buffer_storage(&self, a: Handle, b: Handle) -> Result<bool, StorageError> {
        if a == b {
            return Ok(true);
        }
        #[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
        if let (Some(x), Some(y)) = (
            self.block(a)?.and_then(Block::exported),
            self.block(b)?.and_then(Block::exported),
        ) {
            return Ok(x.same_storage(y));
        }
        Ok(false)
    }
    pub fn write_buffer(&mut self, h: Handle, pos: usize, src: &[u8]) -> Result<(), StorageError> {
        self.block_mut(h)?.write_at(pos, src).map_err(storage)
    }

    pub fn block(&self, h: Handle) -> Result<Option<&Block>, StorageError> {
        Ok(match self.memory(h)? {
            Some(Payload::Bytes(b)) => Some(&b[0]),
            _ => None,
        })
    }

    fn block_mut(&mut self, h: Handle) -> Result<&mut Block, StorageError> {
        let Identity::Memory(id) = self.header(h)?.identity else {
            return Err(StorageError::Kind);
        };
        let index = self.check(id)?;
        let Some(Payload::Bytes(state)) = &mut self.entries[index].payload else {
            return Err(StorageError::Kind);
        };
        Ok(&mut state[0])
    }

    /// Copy a validated prefix of a slice into an independent destination.
    /// Borrow both reservations together. Never allocate a temporary copy.
    pub fn copy_buffer(
        &mut self,
        src: Handle,
        offset: usize,
        dst: Handle,
        len: usize,
    ) -> Result<(), StorageError> {
        if src == dst {
            return Err(StorageError::Kind);
        }
        self.copy_buffer_range(src, offset, dst, 0, len)
    }

    /// Overlapping ranges have snapshot semantics, including when the
    /// source and destination are distinct views of a single block.
    pub fn copy_buffer_range(
        &mut self,
        src: Handle,
        offset: usize,
        dst: Handle,
        target: usize,
        len: usize,
    ) -> Result<(), StorageError> {
        let a = self.block(src)?.ok_or(StorageError::Kind)?;
        let b = self.block(dst)?.ok_or(StorageError::Kind)?;
        if a.external() || b.external() {
            if offset.checked_add(len).is_none_or(|n| n > a.byte_length())
                || target.checked_add(len).is_none_or(|n| n > b.byte_length())
                || a.detached()
                || b.detached()
            {
                return Err(StorageError::Kind);
            }
            let reverse = target > offset && self.same_buffer_storage(src, dst)?;
            let mut buf = [0u8; 256];
            let mut left = len;
            while left > 0 {
                let n = left.min(buf.len());
                let start = if reverse { left - n } else { len - left };
                self.block(src)?
                    .ok_or(StorageError::Kind)?
                    .read_into(offset + start, &mut buf[..n])
                    .map_err(storage)?;
                self.write_buffer(dst, target + start, &buf[..n])?;
                left -= n;
            }
            return Ok(());
        }
        if src == dst {
            let bytes = self.buffer_bytes_mut(src)?;
            let end = offset.checked_add(len).ok_or(StorageError::Kind)?;
            if end > bytes.len() || target > bytes.len() - len {
                return Err(StorageError::Kind);
            }
            bytes.copy_within(offset..end, target);
            return Ok(());
        }
        let (input, output) = self.buffer_pair(src, dst)?;
        let input = input
            .get(offset..)
            .and_then(|s| s.get(..len))
            .ok_or(StorageError::Kind)?;
        let output = output
            .get_mut(target..)
            .and_then(|s| s.get_mut(..len))
            .ok_or(StorageError::Kind)?;
        output.copy_from_slice(input);
        Ok(())
    }

    // Both slices expire before dispatch. Distinct public handles alone
    // are insufficient to authorize two mutable arena borrows.
    fn buffer_pair(
        &mut self,
        src: Handle,
        dst: Handle,
    ) -> Result<(&[u8], &mut [u8]), StorageError> {
        let (Identity::Memory(a), Identity::Memory(b)) =
            (self.header(src)?.identity, self.header(dst)?.identity)
        else {
            return Err(StorageError::Kind);
        };
        let indices = [self.check(a)?, self.check(b)?];
        let [from, to] = self
            .entries
            .get_disjoint_mut(indices)
            .map_err(|_| StorageError::Kind)?;
        let (Some(Payload::Bytes(x)), Some(Payload::Bytes(y))) = (&from.payload, &mut to.payload)
        else {
            return Err(StorageError::Kind);
        };
        Ok((
            x[0].bytes().map_err(storage)?,
            y[0].bytes_mut().map_err(storage)?,
        ))
    }

    pub fn buffer_bytes_mut(&mut self, h: Handle) -> Result<&mut [u8], StorageError> {
        self.block_mut(h)?.bytes_mut().map_err(storage)
    }

    fn change_budget(&mut self, h: Handle, len: usize) -> Result<(usize, usize), StorageError> {
        let before = self.block(h)?.ok_or(StorageError::Kind)?.reserved();
        if len > before {
            self.preflight(len)?;
            self.reservation()?;
        }
        Ok((before, before + self.available()))
    }

    fn resize_charge(&mut self, before: usize, after: usize) {
        if after > before {
            // Both reservations were live until the copy completed.
            self.stats.peak_bytes = self.stats.peak_bytes.max(self.used() + after);
        }
        self.stats.live_bytes -= before;
        self.charge(after);
    }

    /// Drop only the unshared backing store. Existing views keep their
    /// buffer identity. Repeated calls have no further effect on the charge.
    pub fn seal_buffer(&mut self, h: Handle) -> Result<(), StorageError> {
        self.block_mut(h)?.seal().map_err(storage)
    }

    pub fn detach_buffer(&mut self, h: Handle) -> Result<(), StorageError> {
        let state = self.block_mut(h)?;
        if state.shared() || state.immutable() {
            return Err(StorageError::Kind);
        }
        let bytes = state.reserved();
        state.detach();
        self.resize_charge(bytes, 0);
        Ok(())
    }

    pub fn grow_buffer(&mut self, h: Handle, len: usize) -> Result<(), StorageError> {
        let (before, limit) = self.change_budget(h, len)?;
        let state = self.block_mut(h)?;
        state.grow(len, limit).map_err(storage)?;
        let after = state.reserved();
        self.resize_charge(before, after);
        Ok(())
    }

    pub fn resize_buffer(&mut self, h: Handle, len: usize) -> Result<(), StorageError> {
        let (before, limit) = self.change_budget(h, len)?;
        let state = self.block_mut(h)?;
        state.resize(len, limit).map_err(storage)?;
        let after = state.reserved();
        self.resize_charge(before, after);
        Ok(())
    }

    pub fn transfer_buffer(
        &mut self,
        h: Handle,
        parent: Handle,
        len: usize,
        fixed: bool,
    ) -> Result<Handle, StorageError> {
        // Allocate the object and payload first. On failure the original
        // is intact and an unpublished successor can be collected.
        let result = self.byte_buffer(parent, 0, None)?;
        let (before, limit) = self.change_budget(h, len)?;
        let successor = self
            .block_mut(h)?
            .transfer(len, fixed, limit)
            .map_err(storage)?;
        let after = successor.reserved();
        *self.block_mut(result).expect("fresh byte block") = successor;
        self.resize_charge(before, after);
        Ok(result)
    }

    pub fn data_view(
        &mut self,
        parent: Handle,
        buffer: Handle,
        offset: usize,
        len: Option<usize>,
    ) -> Result<Handle, StorageError> {
        self.byte_layout(parent, buffer, offset, len, None)
    }

    fn byte_layout(
        &mut self,
        parent: Handle,
        buffer: Handle,
        offset: usize,
        len: Option<usize>,
        indexed: Option<Element>,
    ) -> Result<Handle, StorageError> {
        let block = self.block(buffer)?.ok_or(StorageError::Kind)?;
        let width = indexed.map_or(Width::Byte, Element::width);
        if indexed.is_some()
            && len
                .unwrap_or_else(|| block.max_byte_length().saturating_sub(offset) / width as usize)
                > u32::MAX as usize
        {
            return Err(StorageError::Limit);
        }
        let view = View::new(block, offset, len, width).map_err(storage)?;
        self.attach(
            parent,
            Payload::View(Layout {
                buffer,
                bounds: view.bounds(),
                indexed,
            }),
        )
    }

    /// An invalidated view retains the buffer identity. Always recompute the
    /// range after an operation that can re-enter guest code.
    pub fn view_buffer(&self, h: Handle) -> Result<Option<Handle>, StorageError> {
        Ok(match self.memory(h)? {
            Some(Payload::View(v)) => Some(v.buffer),
            _ => None,
        })
    }

    pub fn view_range(&self, h: Handle) -> Result<Option<core::ops::Range<usize>>, StorageError> {
        let Some(Payload::View(v)) = self.memory(h)? else {
            return Err(StorageError::Kind);
        };
        let block = self.block(v.buffer)?.ok_or(StorageError::Kind)?;
        Ok(v.view().range(block).ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_views_keep_the_owner_and_shared_reservation_live() {
        let mut heap = Heap::new(1 << 18);
        let p = heap.object().unwrap();
        let b = heap.byte_buffer(p, 1024, Some(4096)).unwrap();
        let base = heap.used();
        let a = heap.data_view(p, b, 2, Some(8)).unwrap();
        let cost = heap.used() - base;
        let other = heap.data_view(p, b, 3, None).unwrap();
        assert_eq!(heap.used() - base, cost * 2);
        heap.buffer_bytes_mut(b).unwrap()[5] = 9;
        heap.collect(&[a, other]).unwrap();
        assert_eq!(heap.view_buffer(a), Ok(Some(b)));
        assert_eq!(heap.block(b).unwrap().unwrap().bytes().unwrap()[5], 9);
        heap.resize_buffer(b, 4).unwrap();
        assert_eq!(heap.view_range(a), Ok(None));
        assert_eq!(heap.view_range(other), Ok(Some(3..4)));
        heap.resize_buffer(b, 2048).unwrap();
        assert_eq!(heap.view_range(a), Ok(Some(2..10)));
        assert_eq!(heap.block(b).unwrap().unwrap().bytes().unwrap()[5], 0);
        heap.collect(&[other]).unwrap();
        assert_eq!(heap.used(), base + 1024 + cost);
        assert_eq!(heap.view_range(a), Err(StorageError::InvalidHandle));
        let moved = heap.transfer_buffer(b, p, 2048, false).unwrap();
        heap.collect(&[other, moved]).unwrap();
        assert!(heap.block(b).unwrap().unwrap().detached());
        assert_eq!(heap.view_range(other), Ok(None));
        assert_eq!(heap.view_buffer(other), Ok(Some(b)));
        heap.collect(&[moved]).unwrap();
        assert_eq!(heap.used(), base + 1024);
        heap.collect(&[]).unwrap();
        assert_eq!(heap.used(), 0);
    }

    #[test]
    fn byte_ranges_validate_before_any_write() {
        let mut heap = Heap::new(1 << 16);
        let p = heap.object().unwrap();
        let a = heap.byte_buffer(p, 5, None).unwrap();
        let b = heap.byte_buffer(p, 4, None).unwrap();
        heap.buffer_bytes_mut(a)
            .unwrap()
            .copy_from_slice(&[0, 1, 2, 3, 4]);
        let before = heap.used();
        for (src, dst, n) in [
            (0, 1, 5),
            (1, 0, 5),
            (5, 0, 1),
            (usize::MAX, 0, 1),
            (0, usize::MAX, 1),
            (2, 1, usize::MAX),
        ] {
            for to in [a, b] {
                assert_eq!(
                    heap.copy_buffer_range(a, src, to, dst, n),
                    Err(StorageError::Kind)
                );
            }
        }
        assert_eq!(heap.buffer_bytes_mut(a).unwrap(), [0, 1, 2, 3, 4]);
        assert_eq!(heap.buffer_bytes_mut(b).unwrap(), [0, 0, 0, 0]);
        heap.copy_buffer_range(a, 5, a, 5, 0).unwrap();
        heap.copy_buffer_range(a, 0, a, 1, 4).unwrap();
        assert_eq!(heap.buffer_bytes_mut(a).unwrap(), [0, 0, 1, 2, 3]);
        heap.copy_buffer_range(a, 2, b, 1, 3).unwrap();
        assert_eq!(heap.buffer_bytes_mut(b).unwrap(), [0, 1, 2, 3]);
        assert_eq!(heap.used(), before);
        let moved = heap.transfer_buffer(b, p, 4, false).unwrap();
        assert_eq!(
            heap.copy_buffer_range(b, 0, b, 0, 0),
            Err(StorageError::Kind)
        );
        assert_eq!(
            heap.copy_buffer_range(a, 0, b, 0, 1),
            Err(StorageError::Kind)
        );
        assert_eq!(heap.buffer_bytes_mut(moved).unwrap(), [0, 1, 2, 3]);
    }

    #[test]
    fn transfer_failure_does_not_invalidate_an_existing_view() {
        for failure in 0..10 {
            let mut heap = Heap::new(65536);
            let p = heap.object().unwrap();
            let b = heap.byte_buffer(p, 6, Some(256)).unwrap();
            let v = heap.data_view(p, b, 0, None).unwrap();
            heap.buffer_bytes_mut(b).unwrap()[0] = 42;
            let old = heap.used();
            heap.fail_at = Some(failure);
            match heap.transfer_buffer(b, p, 128, true) {
                Err(StorageError::Allocation) => {
                    heap.collect(&[v]).unwrap();
                    assert_eq!(heap.used(), old);
                    assert_eq!(heap.view_range(v), Ok(Some(0..6)));
                    assert_eq!(heap.block(b).unwrap().unwrap().bytes().unwrap()[0], 42);
                }
                Ok(h) => {
                    assert_eq!(heap.block(h).unwrap().unwrap().bytes().unwrap()[0], 42);
                    assert_eq!(heap.view_range(v), Ok(None));
                    assert!(failure > 1);
                    return;
                }
                _ => panic!(),
            }
        }
        panic!("expected a successful transfer")
    }

    #[test]
    fn sealed_storage_is_readable_through_existing_aliases_and_stays_charged() {
        let mut heap = Heap::new(65536);
        let p = heap.object().unwrap();
        let b = heap.byte_buffer(p, 4, None).unwrap();
        let dst = heap.byte_buffer(p, 4, None).unwrap();
        let alias = heap.data_view(p, b, 1, Some(2)).unwrap();
        heap.write_buffer(b, 0, &[1, 2, 3, 4]).unwrap();
        let used = heap.used();
        heap.seal_buffer(b).unwrap();
        assert_eq!(heap.view_range(alias).unwrap(), Some(1..3));
        assert!(heap.write_buffer(b, 0, &[9]).is_err());
        assert!(heap.buffer_bytes_mut(b).is_err());
        assert!(heap.copy_buffer(dst, 0, b, 4).is_err());
        assert!(heap.copy_buffer_range(b, 0, b, 1, 2).is_err());
        assert_eq!(heap.detach_buffer(b), Err(StorageError::Kind));
        assert_eq!(heap.used(), used);
        heap.copy_buffer(b, 0, dst, 4).unwrap();
        assert_eq!(heap.buffer_bytes_mut(dst).unwrap(), &[1, 2, 3, 4]);
    }

    #[test]
    fn detachment_charges_once_and_preserves_aliases() {
        let mut heap = Heap::new(65536);
        let mut other = Heap::new(65536);
        let p = heap.object().unwrap();
        let b = heap.byte_buffer(p, 4096, Some(8192)).unwrap();
        let a = heap.data_view(p, b, 0, None).unwrap();
        let v = heap.data_view(p, b, 1, Some(4)).unwrap();
        let old = heap.used();
        let bytes = heap.block(b).unwrap().unwrap().reserved();
        assert_eq!(other.detach_buffer(b), Err(StorageError::InvalidHandle));
        assert_eq!(heap.detach_buffer(a), Err(StorageError::Kind));
        assert_eq!(heap.detach_buffer(p), Err(StorageError::Kind));
        assert_eq!(heap.used(), old);
        for _ in 0..2 {
            heap.detach_buffer(b).unwrap();
            heap.collect(&[a, v]).unwrap();
            assert_eq!(heap.used(), old - bytes);
            assert_eq!(heap.view_buffer(a), Ok(Some(b)));
            assert_eq!(heap.view_range(a), Ok(None));
            assert_eq!(heap.view_range(v), Ok(None));
        }
        heap.collect(&[]).unwrap();
        assert_eq!(heap.detach_buffer(b), Err(StorageError::InvalidHandle));
        assert_eq!(heap.used(), 0);
    }

    #[test]
    fn enforced_peak_and_distinct_owners() {
        let mut a = Heap::new(65536);
        let mut b = Heap::new(65536);
        let p = a.object().unwrap();
        let q = b.object().unwrap();
        let h = a.byte_buffer(p, 1024, Some(65536)).unwrap();
        assert_eq!(b.data_view(q, h, 0, None), Err(StorageError::InvalidHandle));
        let available = a.available();
        assert_eq!(a.resize_buffer(h, available + 1), Err(StorageError::Limit));
        assert_eq!(a.block(h).unwrap().unwrap().byte_length(), 1024);
        a.resize_buffer(h, available).unwrap();
        assert_eq!(a.stats().peak_bytes, 65536);
        a.collect(&[]).unwrap();
        assert_eq!(a.used(), 0);
    }
}

#[cfg(all(test, target_has_atomic = "64", target_has_atomic = "ptr"))]
#[test]
fn exported_storage_is_budgeted_and_survives_collection_of_the_exporter() {
    let mut h = Heap::new(1 << 20);
    let parent = h.object().unwrap();
    let b = h.shared_buffer(parent, 4, Some(2048)).unwrap();
    h.write_buffer(b, 0, &[42]).unwrap();
    let shared = h.export_shared(b).unwrap();
    let used = h.used();
    assert!(h.export_shared(b).unwrap().same_storage(&shared));
    assert_eq!(h.used(), used);
    h.collect(&[]).unwrap();
    assert_eq!(h.used(), 0);
    let mut peer = Heap::new(1 << 20);
    let parent = peer.object().unwrap();
    let before = peer.used();
    let b = peer.import_shared(parent, shared.clone()).unwrap();
    assert!(peer.used() >= before + shared.reserved());
    let mut data = [0; 4];
    peer.block(b)
        .unwrap()
        .unwrap()
        .read_into(0, &mut data)
        .unwrap();
    assert_eq!(data, [42, 0, 0, 0]);
    peer.collect(&[]).unwrap();
    assert_eq!(peer.used(), 0);
}
