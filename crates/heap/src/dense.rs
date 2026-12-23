//! Private contiguous storage. A buffer is a GC root target, never a JS object.
use super::{Handle, Heap, PropertyValue, StorageError, arena::Payload};
use alloc::vec::Vec;

/// Existing slots may be copied within the same buffer, but callers
/// cannot install an unchecked handle or change the initialized slot count.
pub struct DenseSlots<'a>(Storage<'a>);

enum Storage<'a> {
    Packed(&'a mut [f64]),
    Tagged(&'a mut [PropertyValue]),
}

impl DenseSlots<'_> {
    #[inline]
    pub fn number(&self, index: usize) -> Option<f64> {
        match &self.0 {
            Storage::Packed(values) => values.get(index).copied(),
            Storage::Tagged(values) => match values.get(index)? {
                ruvex_value::Value::Number(n) => Some(*n),
                _ => None,
            },
        }
    }

    #[inline]
    pub fn copy_within(&mut self, from: core::ops::Range<usize>, to: usize) {
        match &mut self.0 {
            Storage::Packed(values) => values.copy_within(from, to),
            Storage::Tagged(values) => values.copy_within(from, to),
        }
    }
}

impl Heap {
    pub fn dense_buffer(&mut self) -> Result<Handle, StorageError> {
        self.dense_with_slots(0)
    }

    /// Initialize a bounded prefix of private continuation slots in one allocation.
    pub fn dense_with_slots(&mut self, slots: u8) -> Result<Handle, StorageError> {
        let count = usize::from(slots);
        if count * size_of::<PropertyValue>() > self.available() {
            return Err(StorageError::Limit);
        }
        let mut values = Vec::new();
        values.try_reserve_exact(count)?;
        values.resize(count, ruvex_value::Value::Undefined);
        self.publish(Payload::Dense(values), false)
    }

    /// Reuse a fixed-size frame or append one after a single quota check.
    /// Clearing a frame removes its edges but retains the charged capacity.
    pub fn dense_reset_frame(
        &mut self,
        key: Handle,
        start: usize,
        width: u8,
    ) -> Result<(), StorageError> {
        let count = usize::from(width);
        let i = self.check(key)?;
        let (entry, admit) = self.entry_with_budget(i);
        let Some(Payload::Dense(values)) = entry.payload.as_mut() else {
            return Err(StorageError::Kind);
        };
        let end = start.checked_add(count).ok_or(StorageError::Limit)?;
        if start == values.len() {
            let bytes = count * size_of::<PropertyValue>();
            admit(bytes)?;
            values.try_reserve(count)?;
            values.resize(end, ruvex_value::Value::Undefined);
            self.charge(bytes);
        } else {
            values
                .get_mut(start..end)
                .ok_or(StorageError::Kind)?
                .fill(ruvex_value::Value::Undefined);
        }
        Ok(())
    }

    /// Specialize an eight-slot continuation before appending snapshot values.
    /// The header keeps its traced values. Only the tail can omit value tags.
    pub fn numeric_tail(&mut self, key: Handle) -> Result<(), StorageError> {
        let i = self.check(key)?;
        let payload = self.entries[i].payload.as_mut().ok_or(StorageError::Kind)?;
        let Payload::Dense(values) = payload else {
            return Err(StorageError::Kind);
        };
        if values.len() != 8 {
            return Err(StorageError::Kind);
        }
        if values.capacity() != 8 {
            return Ok(());
        }
        let prefix = core::mem::take(values)
            .into_boxed_slice()
            .try_into()
            .expect("checked prefix");
        *payload = Payload::NumericTail(prefix, Vec::new());
        Ok(())
    }

    /// Borrow only the initialized tail. Keep the traced header outside
    /// the writable range even after promotion to tagged storage.
    #[inline]
    pub fn dense_slots(&mut self, key: Handle, start: usize) -> Option<DenseSlots<'_>> {
        let i = self.check(key).ok()?;
        Some(DenseSlots(match self.entries[i].payload.as_mut()? {
            Payload::NumericTail(prefix, values) if start == prefix.len() => {
                Storage::Packed(values)
            }
            Payload::Dense(values) => Storage::Tagged(values.get_mut(start..)?),
            _ => return None,
        }))
    }

    /// Borrow the traced header once for several related continuation reads.
    #[inline]
    pub fn dense_prefix(&self, key: Handle) -> Result<&[PropertyValue], StorageError> {
        match &self.entries[self.check(key)?].payload {
            Some(Payload::Dense(values)) => Ok(values),
            Some(Payload::NumericTail(prefix, _)) => Ok(prefix.as_slice()),
            _ => Err(StorageError::Kind),
        }
    }

    #[inline]
    pub fn dense_get(&self, key: Handle, index: usize) -> Result<PropertyValue, StorageError> {
        match &self.entries[self.check(key)?].payload {
            Some(Payload::Dense(values)) => values.get(index).copied(),
            Some(Payload::NumericTail(prefix, numbers)) if index >= prefix.len() => numbers
                .get(index - prefix.len())
                .copied()
                .map(ruvex_value::Value::Number),
            Some(Payload::NumericTail(prefix, _)) => prefix.get(index).copied(),
            _ => None,
        }
        .ok_or(StorageError::Kind)
    }

    /// Replace an occupied slot or append exactly one value. As with
    /// private records, admission and sweep charge the initialized prefix.
    pub fn dense_store(
        &mut self,
        key: Handle,
        index: usize,
        value: PropertyValue,
    ) -> Result<(), StorageError> {
        self.validate_member(value)?;
        let i = self.check(key)?;
        let available = self.available();
        let (entry, admit) = self.entry_with_budget(i);
        if let Some(Payload::NumericTail(prefix, numbers)) = entry.payload.as_mut() {
            if let Some(slot) = prefix.get_mut(index) {
                *slot = value;
                return Ok(());
            }
            let offset = index - prefix.len();
            if offset > numbers.len() {
                return Err(StorageError::Kind);
            }
            let append = offset == numbers.len();
            let bytes = size_of::<PropertyValue>();
            if append {
                admit(bytes)?;
            } else {
                let _unused = admit;
            }
            if let ruvex_value::Value::Number(n) = value {
                if append {
                    if numbers.len() == numbers.capacity() {
                        numbers.try_reserve_exact(numbers.len().max(1).min(available / bytes))?;
                    }
                    numbers.push(n);
                } else {
                    numbers[offset] = n;
                }
            } else {
                // Allocate before committing: failed promotion leaves both runs intact.
                let mut values = Vec::new();
                values.try_reserve_exact(prefix.len() + numbers.len() + usize::from(append))?;
                values.extend_from_slice(prefix.as_slice());
                values.extend(numbers.iter().copied().map(ruvex_value::Value::Number));
                if append {
                    values.push(value);
                } else {
                    values[index] = value;
                }
                entry.payload = Some(Payload::Dense(values));
            }
            if append {
                self.charge(bytes);
            }
            return Ok(());
        }
        let Some(Payload::Dense(values)) = entry.payload.as_mut() else {
            return Err(StorageError::Kind);
        };
        if let Some(slot) = values.get_mut(index) {
            *slot = value;
            return Ok(());
        }
        if index != values.len() {
            return Err(StorageError::Kind);
        }
        let bytes = size_of::<PropertyValue>();
        admit(bytes)?;
        if index == values.capacity() {
            let extra = index.max(1).min(available / bytes);
            values.try_reserve_exact(extra)?;
        }
        values.push(value);
        self.charge(bytes);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PayloadKey;
    use ruvex_value::Value;

    #[test]
    fn copying_tagged_runs_keeps_traced_edges_and_distinct_header() {
        let mut heap = Heap::new(65536);
        let key = heap.dense_with_slots(8).unwrap();
        let child = heap.object().unwrap();
        heap.dense_store(key, 7, Value::Number(42.)).unwrap();
        heap.numeric_tail(key).unwrap();
        heap.dense_store(key, 8, Value::Number(-0.)).unwrap();
        assert!(heap.dense_slots(key, 7).is_none());
        heap.dense_store(key, 9, Value::Object(child)).unwrap();
        heap.dense_store(key, 10, Value::Undefined).unwrap();
        {
            let mut slots = heap.dense_slots(key, 8).unwrap();
            assert!(slots.number(0).unwrap().is_sign_negative());
            assert_eq!(slots.number(1), None);
            slots.copy_within(0..2, 1);
        }
        assert_eq!(heap.collect(&[key]).unwrap().live_entries, 2);
        assert_eq!(heap.dense_get(key, 7), Ok(Value::Number(42.)));
        assert_eq!(heap.dense_get(key, 10), Ok(Value::Object(child)));
        heap.dense_slots(key, 8).unwrap().copy_within(0..1, 2);
        assert_eq!(heap.collect(&[key]).unwrap().live_entries, 1);
    }

    #[test]
    fn numeric_tail_preserves_bits_edges_and_failed_promotion() {
        let mut heap = Heap::new(65536);
        let key = heap.dense_with_slots(8).unwrap();
        let child = heap.object().unwrap();
        heap.dense_store(key, 7, Value::Object(child)).unwrap();
        heap.numeric_tail(key).unwrap();
        let start = heap.used();
        let xs = [
            -0.,
            f64::from_bits(0x7ff8_0000_0000_0001),
            f64::INFINITY,
            1.,
        ];
        for (i, n) in xs.into_iter().enumerate() {
            heap.dense_store(key, 8 + i, Value::Number(n)).unwrap();
        }
        let charged = start + xs.len() * size_of::<PropertyValue>();
        assert_eq!(heap.collect(&[key]).unwrap().live_bytes, charged);
        assert_eq!(heap.dense_get(key, 7), Ok(Value::Object(child)));
        assert_eq!(
            heap.dense_store(key, 13, Value::Null),
            Err(StorageError::Kind)
        );
        heap.limit = charged;
        assert_eq!(
            heap.dense_store(key, 12, Value::Null),
            Err(StorageError::Limit)
        );
        heap.limit = 65536;
        heap.fail_at = Some(0);
        assert_eq!(
            heap.dense_store(key, 12, Value::Null),
            Err(StorageError::Allocation)
        );
        heap.fail_at = None;
        assert_eq!(heap.used(), charged);
        let Some(Payload::NumericTail(_, numbers)) =
            &heap.entries[heap.check(key).unwrap()].payload
        else {
            panic!()
        };
        assert_eq!(size_of_val(numbers.as_slice()), 32);
        for i in 0..2 {
            for (j, n) in xs.into_iter().enumerate() {
                let Value::Number(v) = heap.dense_get(key, 8 + j).unwrap() else {
                    panic!()
                };
                assert_eq!(v.to_bits(), n.to_bits());
            }
            if i == 0 {
                heap.dense_store(key, 12, Value::Object(child)).unwrap();
                heap.dense_store(key, 7, Value::Undefined).unwrap();
                assert_eq!(heap.collect(&[key]).unwrap().live_entries, 2);
            }
        }
        heap.dense_store(key, 12, Value::Null).unwrap();
        assert_eq!(heap.collect(&[key]).unwrap().live_entries, 1);
    }

    #[test]
    fn numeric_snapshot_promotes_on_replacement_without_charging_twice() {
        let mut heap = Heap::new(65536);
        let key = heap.dense_with_slots(8).unwrap();
        heap.numeric_tail(key).unwrap();
        for index in 8..264 {
            heap.dense_store(key, index, Value::Number(index as f64))
                .unwrap();
        }
        let child = heap.object().unwrap();
        let charged = heap.used();
        heap.limit = charged;
        heap.dense_store(key, 127, Value::Object(child)).unwrap();
        assert_eq!(heap.collect(&[key]).unwrap().live_bytes, charged);
        assert_eq!(heap.dense_get(key, 127), Ok(Value::Object(child)));
        assert_eq!(heap.dense_get(key, 263), Ok(Value::Number(263.)));
        heap.dense_store(key, 127, Value::Number(-0.)).unwrap();
        assert_eq!(heap.collect(&[key]).unwrap().live_entries, 1);
    }

    #[test]
    fn dense_edges_survive_scalar_gaps_and_replacement() {
        let mut heap = Heap::new(65536);
        let buffer = heap.dense_buffer().unwrap();
        let child = heap.object().unwrap();
        let text = heap.insert(alloc::vec![65, 66]).unwrap();
        let unit = Value::String(PayloadKey::Unit(text, 1));
        for (i, v) in [Value::Null, Value::Object(child), Value::Undefined, unit]
            .into_iter()
            .enumerate()
        {
            heap.dense_store(buffer, i, v).unwrap();
        }
        assert_eq!(heap.collect(&[buffer]).unwrap().live_entries, 3);
        assert_eq!(heap.dense_get(buffer, 3).unwrap(), unit);
        assert_eq!(heap.get(text).unwrap(), &[65, 66]);
        heap.dense_store(buffer, 1, Value::Null).unwrap();
        assert_eq!(heap.collect(&[buffer]).unwrap().live_entries, 2);
        assert_eq!(
            heap.dense_store(buffer, 2, Value::Object(child)),
            Err(StorageError::InvalidHandle)
        );
        assert_eq!(heap.collect(&[]).unwrap().live_bytes, 0);
        assert_eq!(heap.dense_get(buffer, 0), Err(StorageError::InvalidHandle));
    }

    #[test]
    fn reserved_prefix_is_initialized_and_budgeted() {
        let mut heap = Heap::new(65536);
        let h = heap.dense_with_slots(8).unwrap();
        let bytes = heap.used();
        for i in 0..8 {
            assert_eq!(heap.dense_get(h, i).unwrap(), Value::Undefined);
        }
        heap.limit = bytes;
        heap.dense_store(h, 7, Value::Boolean(true)).unwrap();
        assert_eq!(
            heap.dense_store(h, 8, Value::Null),
            Err(StorageError::Limit)
        );
        assert_eq!(heap.dense_with_slots(8), Err(StorageError::Limit));
        assert_eq!(heap.collect(&[h]).unwrap().live_bytes, bytes);
        assert_eq!(heap.dense_get(h, 7).unwrap(), Value::Boolean(true));
        assert_eq!(heap.collect(&[]).unwrap().live_bytes, 0);
    }

    #[test]
    fn sequence_frames_release_edges_and_reuse_charged_slots() {
        let mut heap = Heap::new(65536);
        let buffer = heap.dense_with_slots(4).unwrap();
        let seq = heap.start_sequence(buffer, Vec::new()).unwrap();
        heap.dense_store(buffer, 0, Value::Number(42.)).unwrap();
        let before = heap.used();
        heap.limit = before + 4 * size_of::<PropertyValue>();
        heap.fail_at = Some(0);
        assert_eq!(
            heap.dense_reset_frame(buffer, 4, 4),
            Err(StorageError::Allocation)
        );
        assert_eq!(heap.used(), before);
        assert_eq!(heap.dense_get(buffer, 4), Err(StorageError::Kind));
        heap.fail_at = None;
        heap.dense_reset_frame(buffer, 4, 4).unwrap();
        let charged = heap.used();
        assert_eq!(heap.limit, charged);
        assert_eq!(
            heap.dense_reset_frame(buffer, 8, 4),
            Err(StorageError::Limit)
        );
        heap.limit = 65536;
        let child = heap.object().unwrap();
        heap.dense_store(buffer, 7, Value::Object(child)).unwrap();
        assert_eq!(heap.collect(&[seq]).unwrap().live_entries, 3);
        heap.dense_reset_frame(buffer, 4, 4).unwrap();
        assert_eq!(heap.collect(&[seq]).unwrap().live_bytes, charged);
        assert_eq!(heap.dense_get(buffer, 0), Ok(Value::Number(42.)));
        assert_eq!(heap.dense_get(buffer, 7), Ok(Value::Undefined));
        heap.limit = charged;
        heap.dense_reset_frame(buffer, 4, 4).unwrap();
        assert_eq!(heap.used(), charged);
        heap.finish_sequence(seq).unwrap();
        assert_eq!(heap.collect(&[seq]).unwrap().live_entries, 1);
    }

    #[test]
    fn failed_growth_preserves_prefix_and_accounting() {
        let mut heap = Heap::new(65536);
        let buffer = heap.dense_buffer().unwrap();
        let owner = Heap::new(65536).object().unwrap();
        let prior = heap.used();
        heap.dense_store(buffer, 0, Value::Number(1.)).unwrap();
        let charged = heap.used();
        assert_eq!(charged - prior, size_of::<PropertyValue>());
        heap.limit = charged;
        assert_eq!(
            heap.dense_store(buffer, 1, Value::Null),
            Err(StorageError::Limit)
        );
        assert_eq!(
            heap.dense_store(buffer, 0, Value::Object(owner)),
            Err(StorageError::InvalidHandle)
        );
        assert_eq!(
            heap.dense_store(buffer, 2, Value::Null),
            Err(StorageError::Kind)
        );
        assert_eq!(heap.dense_get(buffer, 0).unwrap(), Value::Number(1.));
        heap.dense_store(buffer, 0, Value::Number(42.)).unwrap();
        assert_eq!(heap.used(), charged);
        assert_eq!(heap.collect(&[]).unwrap().live_bytes, 0);
    }
}
