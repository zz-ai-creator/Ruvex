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
        let i = self.check(key)?;
        let (entry, admit) = self.entry_with_budget(i);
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
        if s.text.is_empty()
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
