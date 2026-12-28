//! Private UTF-16 sequences keep their source object alive across guest calls.
//! One indirect record avoids increasing the size of every heap entry.
use super::{Handle, Heap, StorageError, arena::Payload};
use alloc::vec::Vec;

pub(super) struct Sequence {
    pub(super) owner: Handle,
    separator: Vec<u16>,
    text: Vec<u16>,
    index: u64,
}

impl Sequence {
    pub(super) fn bytes(&self) -> Result<usize, StorageError> {
        size_of::<Self>()
            .checked_add(size_of_val(self.separator.as_slice()))
            .and_then(|s| s.checked_add(size_of_val(self.text.as_slice())))
            .ok_or(StorageError::Limit)
    }
}

impl Heap {
    pub fn start_sequence(
        &mut self,
        owner: Handle,
        separator: Vec<u16>,
    ) -> Result<Handle, StorageError> {
        if !matches!(
            self.lookup(owner),
            Some(Payload::Object(_) | Payload::Dense(_))
        ) {
            return Err(StorageError::Kind);
        }
        let mut state = Vec::new();
        state.try_reserve_exact(1)?;
        state.push(Sequence {
            owner,
            separator,
            text: Vec::new(),
            index: 0,
        });
        self.publish(Payload::Sequence(state), false)
    }

    pub fn sequence_position(&self, key: Handle) -> Option<(Handle, u64)> {
        let Payload::Sequence(state) = self.lookup(key)? else {
            return None;
        };
        Some((state[0].owner, state[0].index))
    }

    /// A failed reservation changes neither the prefix nor the cursor.
    pub fn push_segment(&mut self, key: Handle, units: Vec<u16>) -> Result<(), StorageError> {
        self.append_parts(key, &[], Some(units))
    }

    /// Append borrowed fragments as one logical segment, charging one separator.
    pub fn push_fragments(&mut self, key: Handle, parts: &[&[u16]]) -> Result<(), StorageError> {
        self.append_parts(key, parts, None)
    }

    fn append_parts(
        &mut self,
        key: Handle,
        parts: &[&[u16]],
        owned: Option<Vec<u16>>,
    ) -> Result<(), StorageError> {
        self.append_input(key, parts, owned, &[], None)
    }

    /// Widen each byte directly into the destination sequence.
    pub fn push_bytes(&mut self, key: Handle, bytes: &[u8]) -> Result<(), StorageError> {
        self.append_input(key, &[], None, bytes, None)
    }

    /// The source remains immutable until all units have been copied.
    pub fn push_stored_text(
        &mut self,
        key: Handle,
        source: Handle,
        unit: Option<u32>,
    ) -> Result<(), StorageError> {
        let (source, len) = match self.lookup(source) {
            Some(Payload::Prefix(owner, len)) => (*owner, *len),
            Some(Payload::Text(t)) => (source, t.len()),
            Some(Payload::InlineText(_, len)) => (source, usize::from(*len)),
            _ => return Err(StorageError::Kind),
        };
        let range = match unit {
            Some(i) if (i as usize) < len => i as usize..i as usize + 1,
            Some(_) => return Err(StorageError::Kind),
            None => 0..len,
        };
        let src = self.check(source)?;
        self.append_input(key, &[], None, &[], Some((src, range)))
    }

    fn append_input(
        &mut self,
        key: Handle,
        parts: &[&[u16]],
        owned: Option<Vec<u16>>,
        narrow: &[u8],
        stored: Option<(usize, core::ops::Range<usize>)>,
    ) -> Result<(), StorageError> {
        let i = self.check(key)?;
        let (entries, admit) = self.entries_with_budget();
        let (entry, source) = if let Some((j, range)) = stored {
            let [entry, src] = entries
                .get_disjoint_mut([i, j])
                .map_err(|_| StorageError::Kind)?;
            let data: &[u16] = match &src.payload {
                Some(Payload::Text(t) | Payload::TextBuffer(t, _)) => t,
                Some(Payload::InlineText(t, len)) => &t[..usize::from(*len)],
                _ => return Err(StorageError::Kind),
            };
            (entry, data.get(range).ok_or(StorageError::Kind)?)
        } else {
            (&mut entries[i], &[][..])
        };
        let Some(Payload::Sequence(state)) = &mut entry.payload else {
            return Err(StorageError::Kind);
        };
        let s = &mut state[0];
        let next = s.index.checked_add(1).ok_or(StorageError::Limit)?;
        let sep = if s.index == 0 {
            &[][..]
        } else {
            s.separator.as_slice()
        };
        let extra = parts
            .iter()
            .try_fold(sep.len(), |len, part| len.checked_add(part.len()))
            .and_then(|len| len.checked_add(narrow.len()))
            .and_then(|len| len.checked_add(source.len()))
            .and_then(|len| len.checked_add(owned.as_ref().map_or(0, Vec::len)))
            .ok_or(StorageError::Limit)?;
        let bytes = extra
            .checked_mul(size_of::<u16>())
            .ok_or(StorageError::Limit)?;
        if bytes == 0 {
            s.index = next;
            return Ok(());
        }
        admit(bytes)?;
        if !cfg!(feature = "disable-sequence-adoption")
            && s.text.is_empty()
            && sep.is_empty()
            && parts.is_empty()
            && let Some(units) = owned
        {
            s.text = units;
        } else {
            s.text.try_reserve(extra)?;
            s.text.extend_from_slice(sep);
            for part in parts {
                s.text.extend_from_slice(part);
            }
            s.text.extend_from_slice(source);
            s.text.extend(narrow.iter().copied().map(u16::from));
            if let Some(units) = owned {
                s.text.extend_from_slice(&units);
            }
        }
        s.index = next;
        self.charge(bytes);
        Ok(())
    }

    /// Publish the finished string without a second allocation. The handle
    /// now refers to immutable text and no longer retains the receiver.
    pub fn finish_sequence(&mut self, key: Handle) -> Result<Handle, StorageError> {
        let i = self.check(key)?;
        let slot = &mut self.entries[i].payload;
        let Some(Payload::Sequence(state)) = slot else {
            return Err(StorageError::Kind);
        };
        let release = size_of::<Sequence>() + size_of_val(state[0].separator.as_slice());
        let text = core::mem::take(&mut state[0].text);
        *slot = Some(Payload::Text(text));
        self.stats.live_bytes -= release;
        Ok(key)
    }
}

/// An exact sum contains no managed values. Its storage is charged only
/// to calls that actually need it and traced through the suspended service.
impl Heap {
    pub fn start_sum(&mut self) -> Result<Handle, StorageError> {
        let mut sums = Vec::new();
        self.reservation()?;
        sums.try_reserve_exact(1)?;
        sums.push(ruvex_value::ExactSum::default());
        self.publish(Payload::Sum(sums), false)
    }

    pub fn active_sum(&mut self, key: Handle) -> Result<&mut ruvex_value::ExactSum, StorageError> {
        let index = self.check(key)?;
        let Some(Payload::Sum(state)) = &mut self.entries[index].payload else {
            return Err(StorageError::Kind);
        };
        Ok(&mut state[0])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn empty_prefix_does_not_require_an_extra_text_entry() {
        let mut heap = Heap::new(4096);
        let obj = heap.object().unwrap();
        let key = heap.start_sequence(obj, vec![]).unwrap();
        heap.limit = heap.used() + 4;
        for unit in [91, 93] {
            assert_eq!(heap.buffer(0), Err(StorageError::Limit));
            heap.push_fragments(key, &[&[], &[unit]]).unwrap();
        }
        assert_eq!(heap.available(), 0);
        heap.finish_sequence(key).unwrap();
        assert_eq!(heap.get(key), Some(&[91, 93][..]));
    }

    #[test]
    fn stored_ranges_preserve_prefix_and_retry_after_budget_failure() {
        let mut heap = Heap::new(8192);
        let owner = heap.object().unwrap();
        let src = heap.start_prefix(vec![97, 0xd800]).unwrap();
        let longer = heap.extend_units(src, &[98]).unwrap().unwrap();
        let key = heap.start_sequence(owner, vec![44]).unwrap();
        let used = heap.used();
        heap.limit = used + 3;
        assert_eq!(
            heap.push_stored_text(key, src, None),
            Err(StorageError::Limit)
        );
        assert_eq!(
            heap.push_stored_text(key, src, Some(2)),
            Err(StorageError::Kind)
        );
        assert_eq!(heap.sequence_position(key), Some((owner, 0)));
        assert_eq!(heap.used(), used);
        heap.limit = used + 14;
        heap.push_stored_text(key, src, None).unwrap();
        heap.push_stored_text(key, longer, Some(2)).unwrap();
        heap.fail_at = Some(0);
        assert_eq!(heap.push_bytes(key, b"42"), Err(StorageError::Allocation));
        assert_eq!(heap.sequence_position(key), Some((owner, 2)));
        heap.fail_at = None;
        heap.push_bytes(key, b"42").unwrap();
        assert_eq!(heap.available(), 0);
        heap.finish_sequence(key).unwrap();
        assert_eq!(heap.get(key), Some(&[97, 0xd800, 44, 98, 44, 52, 50][..]));
    }

    #[test]
    fn owned_segment_storage_respects_adoption_switch() {
        let mut heap = Heap::new(4096);
        let owner = heap.object().unwrap();
        let key = heap.start_sequence(owner, vec![]).unwrap();
        let before = heap.used();
        heap.push_segment(key, vec![]).unwrap();
        assert_eq!(heap.used(), before);
        let units = vec![97, 0xd800, 98];
        let ptr = units.as_ptr();
        heap.push_segment(key, units).unwrap();
        assert_eq!(heap.used(), before + 6);
        assert_eq!(heap.sequence_position(key), Some((owner, 2)));
        heap.finish_sequence(key).unwrap();
        let text = heap.get(key).unwrap();
        assert_eq!(text, &[97, 0xd800, 98]);
        assert_eq!(
            text.as_ptr() == ptr,
            !cfg!(feature = "disable-sequence-adoption")
        );
    }

    #[test]
    fn fragments_commit_once_even_after_failed_admission() {
        let mut heap = Heap::new(4096);
        let obj = heap.object().unwrap();
        let key = heap.start_sequence(obj, vec![44]).unwrap();
        heap.push_fragments(key, &[&[97], &[98]]).unwrap();
        let used = heap.used();
        let parts: &[&[u16]] = &[&[99], &[], &[100, 101]];
        heap.limit = used + 7;
        assert_eq!(heap.push_fragments(key, parts), Err(StorageError::Limit));
        heap.limit += 1;
        heap.fail_at = Some(0);
        assert_eq!(
            heap.push_fragments(key, parts),
            Err(StorageError::Allocation)
        );
        assert_eq!(heap.used(), used);
        assert_eq!(heap.sequence_position(key), Some((obj, 1)));
        heap.fail_at = None;
        heap.push_fragments(key, parts).unwrap();
        assert_eq!(heap.used(), used + 8);
        assert_eq!(heap.sequence_position(key), Some((obj, 2)));
        heap.finish_sequence(key).unwrap();
        assert_eq!(heap.get(key), Some(&[97, 98, 44, 99, 100, 101][..]));
    }

    #[test]
    fn private_segments_are_atomic_traced_and_consumed() {
        let mut heap = Heap::new(4096);
        let obj = heap.object().unwrap();
        let key = heap.start_sequence(obj, vec![44]).unwrap();
        heap.push_segment(key, vec![0xd800]).unwrap();
        assert_eq!(heap.collect(&[key]).unwrap().live_entries, 2);
        assert!(heap.get(key).is_none());
        heap.limit = heap.used() + 3;
        assert_eq!(heap.push_segment(key, vec![49]), Err(StorageError::Limit));
        heap.limit += 1;
        heap.fail_at = Some(0);
        assert_eq!(
            heap.push_segment(key, vec![49]),
            Err(StorageError::Allocation)
        );
        assert_eq!(heap.sequence_position(key), Some((obj, 1)));
        heap.fail_at = None;
        heap.push_segment(key, vec![49]).unwrap();
        assert_eq!(heap.finish_sequence(key), Ok(key));
        assert_eq!(heap.finish_sequence(key), Err(StorageError::Kind));
        assert_eq!(heap.get(key), Some([0xd800, 44, 49].as_slice()));
        assert_eq!(
            heap.collect(&[key]).unwrap().live_bytes,
            crate::text_charge(3).unwrap()
        );
        assert_eq!(heap.collect(&[]).unwrap().live_bytes, 0);
    }
}
