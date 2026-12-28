//! UTF-16 text values use opaque execution-local keys.
use super::{
    Handle, Heap, StorageError,
    arena::{Entry, Payload},
};
use alloc::vec::Vec;

pub fn text_charge(units: usize) -> Result<usize, StorageError> {
    units
        .checked_mul(size_of::<u16>())
        .and_then(|n| n.checked_add(size_of::<Entry>()))
        .ok_or(StorageError::Limit)
}

/// Owned text detached from a borrowed heap view. Publishing rechecks the
/// destination budget, including after an intervening allocation.
pub struct PreparedText(Payload);
impl PreparedText {
    /// Fill the inline payload in place. A recycled payload is private and
    /// no longer reachable by its old handle.
    pub fn inline(
        len: usize,
        spare: &mut Option<Self>,
        fill: impl FnOnce(&mut [u16]),
    ) -> Option<(Self, bool)> {
        if cfg!(feature = "disable-inline-text") || len > 10 {
            return None;
        }
        let (mut units, reused) = match spare.take() {
            Some(Self(Payload::InlineText(data, _))) => (data, true),
            _ => ([0; 10], false),
        };
        fill(&mut units[..len]);
        Some((Self(Payload::InlineText(units, len as u8)), reused))
    }
    pub fn into_buffer(self) -> Option<Vec<u16>> {
        if let Payload::Text(mut units) = self.0 {
            units.clear();
            Some(units)
        } else {
            None
        }
    }
    pub fn publish(self, heap: &mut Heap) -> Result<Handle, StorageError> {
        heap.publish(self.0, false)
    }
}

enum Suffix<'a> {
    Stored(Handle),
    Borrowed(&'a [u16]),
}

impl Heap {
    pub fn get(&self, key: Handle) -> Option<&[u16]> {
        match self.lookup(key)? {
            Payload::Text(t) => Some(t),
            Payload::InlineText(t, len) => Some(&t[..usize::from(*len)]),
            Payload::Prefix(owner, len) => match self.lookup(*owner)? {
                Payload::TextBuffer(t, _) => t.get(..*len),
                _ => None,
            },
            _ => None,
        }
    }
    /// The caller must exclude register aliases. A live object can retain
    /// a flat string through any number of edges, so disable reclamation
    /// until a full trace confirms there are no such objects.
    pub fn take_overwritten(&mut self, h: Handle) -> Option<PreparedText> {
        let i = self.check(h).ok()?;
        if self.objects != 0
            || self.entries[i].roots != 0
            || !matches!(
                self.entries[i].payload,
                Some(Payload::Text(_) | Payload::InlineText(..))
            )
        {
            return None;
        }
        self.reclaim(i).map(PreparedText)
    }
    pub fn buffer(&self, units: usize) -> Result<Vec<u16>, StorageError> {
        if text_charge(units)? > self.available() {
            return Err(StorageError::Limit);
        }
        let mut text = Vec::new();
        text.try_reserve_exact(units)
            .map_err(|_| StorageError::Allocation)?;
        Ok(text)
    }
    /// Expose immutable lengths only. An append to a previously forked
    /// prefix falls back to copying, so existing strings never change.
    pub fn start_prefix(&mut self, text: Vec<u16>) -> Result<Handle, StorageError> {
        let len = text.len();
        if text_charge(text.capacity())?.saturating_add(size_of::<Entry>()) > self.available() {
            return self.insert(text);
        }
        let owner = self.publish(Payload::TextBuffer(text, 0), false)?;
        self.publish(Payload::Prefix(owner, len), false)
            .inspect_err(|_| {
                drop(self.reclaim(owner.index as usize));
            })
    }

    pub fn extend_prefix(
        &mut self,
        left: Handle,
        right: Handle,
    ) -> Result<Option<Handle>, StorageError> {
        self.append_suffix(left, Suffix::Stored(right))
    }

    /// Append external UTF-16 units without allocating a temporary heap string.
    pub fn extend_units(
        &mut self,
        left: Handle,
        units: &[u16],
    ) -> Result<Option<Handle>, StorageError> {
        self.append_suffix(left, Suffix::Borrowed(units))
    }

    fn append_suffix(
        &mut self,
        left: Handle,
        right: Suffix<'_>,
    ) -> Result<Option<Handle>, StorageError> {
        let Some(Payload::Prefix(owner, len)) = self.lookup(left) else {
            return Ok(None);
        };
        let (owner, len) = (*owner, *len);
        let index = self.check(owner)?;
        let suffix = match right {
            Suffix::Stored(h) => self.get(h).ok_or(StorageError::Kind)?,
            Suffix::Borrowed(units) => units,
        };
        if suffix.is_empty() {
            return Ok(Some(left));
        }
        let extra = suffix.len();
        let total = len.checked_add(extra).ok_or(StorageError::Limit)?;
        let Some(Payload::TextBuffer(buf, _)) = &self.entries[index].payload else {
            return Err(StorageError::Kind);
        };
        if buf.len() != len {
            return Ok(None);
        }
        let source = match right {
            Suffix::Stored(h) => Some(match self.lookup(h) {
                Some(Payload::Prefix(h, _)) => self.check(*h)?,
                Some(Payload::Text(_) | Payload::InlineText(..)) => self.check(h)?,
                _ => return Err(StorageError::Kind),
            }),
            Suffix::Borrowed(_) => None,
        };
        let capacity = buf.capacity();
        let required = total.saturating_sub(capacity);
        let spare = self.available().saturating_sub(size_of::<Entry>()) / size_of::<u16>();
        self.preflight(text_charge(required)?)?;
        if required != 0 {
            let goal = required.max((capacity / 2).min(65536).min(spare));
            let Some(Payload::TextBuffer(buf, _)) = &mut self.entries[index].payload else {
                unreachable!()
            };
            buf.try_reserve_exact(capacity + goal - len)?;
            let growth = buf.capacity() - capacity;
            self.charge(growth * size_of::<u16>());
        }
        let next = self.publish(Payload::Prefix(owner, total), false)?;
        let Some(source) = source else {
            let Suffix::Borrowed(units) = right else {
                unreachable!()
            };
            let Some(Payload::TextBuffer(buf, _)) = &mut self.entries[index].payload else {
                unreachable!()
            };
            buf.extend_from_slice(units);
            return Ok(Some(next));
        };
        if source == index {
            let Some(Payload::TextBuffer(buf, _)) = &mut self.entries[index].payload else {
                unreachable!()
            };
            buf.extend_from_within(..extra);
        } else {
            let [dst, src] = self
                .entries
                .get_disjoint_mut([index, source])
                .expect("distinct live texts");
            let Some(Payload::TextBuffer(buf, _)) = &mut dst.payload else {
                unreachable!()
            };
            let data: &[u16] = match &src.payload {
                Some(Payload::TextBuffer(data, _) | Payload::Text(data)) => data,
                Some(Payload::InlineText(data, len)) => &data[..usize::from(*len)],
                _ => unreachable!(),
            };
            buf.extend_from_slice(&data[..extra]);
        }
        Ok(Some(next))
    }

    /// Detach a borrowed spelling before publishing a handle. Even the
    /// longest decimal array index fits in an existing arena slot.
    pub fn copied_text(&self, units: &[u16]) -> Result<PreparedText, StorageError> {
        if text_charge(units.len())? > self.available() {
            return Err(StorageError::Limit);
        }
        if let Some((text, _)) =
            PreparedText::inline(units.len(), &mut None, |dst| dst.copy_from_slice(units))
        {
            return Ok(text);
        }
        let mut owned = Vec::new();
        owned.try_reserve_exact(units.len())?;
        owned.extend_from_slice(units);
        Ok(PreparedText(Payload::Text(owned)))
    }

    pub fn insert(&mut self, text: Vec<u16>) -> Result<Handle, StorageError> {
        self.publish(Payload::Text(text), false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    #[test]
    fn detached_names_survive_relocation_collection_and_prefix_append() {
        for n in [0, 1, 9, 10, 11, 31] {
            let mut heap = Heap::new(65536);
            let mut units = vec![0xd800; n];
            let text = heap.copied_text(&units).unwrap();
            assert_eq!(
                matches!(text.0, Payload::InlineText(..)),
                n <= 10 && !cfg!(feature = "disable-inline-text")
            );
            let h = text.publish(&mut heap).unwrap();
            assert_eq!(heap.used(), text_charge(n).unwrap());
            for _ in 0..128 {
                heap.insert(vec![1]).unwrap();
            }
            heap.collect(&[h]).unwrap();
            assert_eq!(heap.get(h), Some(units.as_slice()));
            let prefix = heap.start_prefix(vec![65]).unwrap();
            let result = heap.extend_prefix(prefix, h).unwrap().unwrap();
            units.insert(0, 65);
            heap.collect(&[result]).unwrap();
            assert_eq!(heap.get(result), Some(units.as_slice()));
            assert_eq!(heap.get(h), None);
        }
    }

    #[test]
    fn prepared_text_rechecks_budget_before_publication() {
        let mut heap = Heap::new(text_charge(10).unwrap());
        let ready = heap.copied_text(&[0; 10]).unwrap();
        let h = heap.insert(vec![1]).unwrap();
        assert_eq!(ready.publish(&mut heap), Err(StorageError::Limit));
        assert_eq!(heap.get(h), Some(&[1][..]));
    }

    #[test]
    fn borrowed_suffix_retains_utf16_and_fork_boundaries() {
        let mut heap = Heap::new(8192);
        let a = heap.start_prefix(vec![0xd800]).unwrap();
        assert_eq!(heap.extend_units(a, &[]), Ok(Some(a)));
        let b = heap.extend_units(a, &[0xdc00, 0xdfff]).unwrap().unwrap();
        assert_eq!(heap.get(b).unwrap(), [0xd800, 0xdc00, 0xdfff]);
        assert_eq!(heap.extend_units(a, &[42]), Ok(None));
        heap.collect(&[a]).unwrap();
        let c = heap.extend_units(a, &[42]).unwrap().unwrap();
        assert_eq!(heap.get(c).unwrap(), [0xd800, 42]);
        assert_eq!(heap.get(a).unwrap(), [0xd800]);
    }

    #[test]
    fn shared_prefixes_survive_forks_collection_and_self_append() {
        let mut heap = Heap::new(8192);
        let a = heap.start_prefix(vec![65, 66]).unwrap();
        let b = heap.extend_prefix(a, a).unwrap().unwrap();
        assert_eq!(heap.extend_prefix(a, b).unwrap(), None);
        let c = heap.extend_prefix(b, a).unwrap().unwrap();
        assert_eq!(heap.get(a), Some(&[65, 66][..]));
        assert_eq!(heap.get(c), Some(&[65, 66, 65, 66, 65, 66][..]));
        assert_eq!(
            heap.collect_with_work(&[a, b], 0).unwrap_err(),
            StorageError::Work
        );
        assert_eq!(heap.get(c).unwrap().len(), 6);
        heap.collect(&[a, b]).unwrap();
        assert!(heap.get(c).is_none());
        assert_eq!(heap.get(b).unwrap(), [65, 66, 65, 66]);
        let d = heap.extend_prefix(b, b).unwrap().unwrap();
        heap.collect(&[d]).unwrap();
        assert_eq!(heap.get(d).unwrap(), [65, 66, 65, 66, 65, 66, 65, 66]);
        heap.collect(&[]).unwrap();
        assert_eq!(heap.used(), 0);
    }

    #[test]
    fn failed_prefix_growth_keeps_published_lengths() {
        let mut heap = Heap::new(text_charge(4).unwrap() + size_of::<Entry>());
        let a = heap.start_prefix(vec![0; 4]).unwrap();
        let used = heap.used();
        assert_eq!(heap.extend_prefix(a, a), Err(StorageError::Limit));
        assert_eq!(heap.used(), used);
        assert_eq!(heap.get(a).unwrap(), [0; 4]);
    }

    #[test]
    fn charges_are_checked_before_insertion() {
        let n = text_charge(1).unwrap();
        let mut t = Heap::new(n);
        assert_eq!(t.buffer(usize::MAX), Err(StorageError::Limit));
        assert_eq!(t.insert(vec![1, 2]), Err(StorageError::Limit));
        assert_eq!(t.used(), 0);
        let h = t.insert(vec![0xd800]).unwrap();
        assert_eq!(t.used(), n);
        assert!(t.insert(vec![]).is_err());
        assert_eq!(t.get(h), Some(&[0xd800][..]));
    }
}
