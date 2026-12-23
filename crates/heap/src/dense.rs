//! Private contiguous storage. A buffer is a GC root target, never a JS object.
use super::{Handle, Heap, PropertyValue, StorageError, arena::Payload};
use alloc::vec::Vec;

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

    pub fn dense_get(&self, key: Handle, index: usize) -> Result<PropertyValue, StorageError> {
        let Some(Payload::Dense(values)) = &self.entries[self.check(key)?].payload else {
            return Err(StorageError::Kind);
        };
        values.get(index).copied().ok_or(StorageError::Kind)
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
