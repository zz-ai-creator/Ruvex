//! Private traced cells. Index zero contains the parent identity, never
//! returned as a guest value. An empty binding is distinct from undefined.
use crate::{
    Handle, Heap, PayloadKey, PropertyValue as Slot, StorageError,
    arena::{Entry, Payload},
};
use alloc::vec::Vec;
use ruvex_value::Value;

pub(super) fn root(value: Option<Slot>) -> Option<Handle> {
    match value? {
        Value::Symbol(id) => Some(Handle::from(id)),
        Value::Object(h)
        | Value::String(PayloadKey::Unit(h, _))
        | Value::String(PayloadKey::Dynamic(h))
        | Value::BigInt {
            words: PayloadKey::Dynamic(h),
            ..
        } => Some(h),
        _ => None,
    }
}

#[derive(Clone, Copy)]
pub(super) enum Binding {
    Local(Option<Slot>),
    Shared(Handle),
}
impl Binding {
    pub(super) fn edge(self) -> Option<Handle> {
        match self {
            Self::Local(value) => root(value),
            Self::Shared(h) => Some(h),
        }
    }
}
impl Heap {
    /// A frame with no local cells is just an immutable edge. Reuse it
    /// only for the exact same parent. Retaining this edge preserves
    /// lexical depth for closures that outlive either invocation.
    pub fn call_environment(
        &mut self,
        active: Option<Handle>,
        parent: Option<Handle>,
        count: u16,
    ) -> Result<Handle, StorageError> {
        if let (0, Some(h), Some(outer)) = (count, active, parent) {
            if matches!(self.scope(h)?, [Binding::Local(Some(Value::Object(p)))] if *p==outer) {
                return Ok(h);
            }
        }
        self.environment(parent, count)
    }

    pub fn environment(
        &mut self,
        parent: Option<Handle>,
        count: u16,
    ) -> Result<Handle, StorageError> {
        if let Some(h) = parent {
            self.scope(h)?;
        }
        let len = usize::from(count) + 1;
        if self.available() < size_of::<Entry>() + len * size_of::<Binding>() {
            return Err(StorageError::Limit);
        }
        self.reservation()?;
        let mut values = Vec::new();
        values
            .try_reserve_exact(len)
            .map_err(|_| StorageError::Allocation)?;
        values.resize(len, Binding::Local(None));
        values[0] = Binding::Local(parent.map(Value::Object));
        self.publish(Payload::Environment(values), false)
    }
    pub(super) fn scope(&self, h: Handle) -> Result<&[Binding], StorageError> {
        match self.lookup(h) {
            Some(Payload::Environment(v)) => Ok(v),
            Some(_) => Err(StorageError::Kind),
            None => Err(StorageError::InvalidHandle),
        }
    }
    fn owner(&self, mut h: Handle, depth: u8) -> Result<Handle, StorageError> {
        for _ in 0..depth {
            h = self.scope(h)?[0]
                .edge()
                .ok_or(StorageError::InvalidHandle)?;
        }
        Ok(h)
    }

    fn binding_value(&self, b: Binding) -> Result<Option<Slot>, StorageError> {
        match b {
            Binding::Local(v) => Ok(v),
            Binding::Shared(h) => match self.lookup(h) {
                Some(Payload::Shared(value)) => Ok(*value),
                _ => Err(StorageError::Kind),
            },
        }
    }
    fn binding(&self, h: Handle, at: usize) -> Result<Binding, StorageError> {
        self.scope(h)?
            .get(at)
            .copied()
            .ok_or(StorageError::InvalidHandle)
    }
    fn binding_mut(&mut self, h: Handle, at: usize) -> Result<&mut Binding, StorageError> {
        let i = self.check(h)?;
        let Some(Payload::Environment(values)) = &mut self.entries[i].payload else {
            return Err(StorageError::Kind);
        };
        values.get_mut(at).ok_or(StorageError::InvalidHandle)
    }

    /// Fork the current function environment at the same lexical depth.
    /// Outside [first,last] both directories refer to the same mutable cells.
    /// A block entry clears the range. A for-let transition copies its values.
    pub fn renew_cells(
        &mut self,
        h: Handle,
        first: u8,
        last: u8,
        copy: bool,
    ) -> Result<Handle, StorageError> {
        let start = usize::from(first) + 1;
        let end = usize::from(last) + 1;
        let old = self.scope(h)?;
        let len = old.len();
        if start > end || end >= len || len > 257 {
            return Err(StorageError::InvalidHandle);
        }
        let extra = old
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(i, b)| !(start..=end).contains(i) && matches!(b, Binding::Local(_)))
            .count();
        if self.available() < (1 + extra) * size_of::<Entry>() + size_of_val(old) {
            return Err(StorageError::Limit);
        }
        self.reservation()?;
        let mut next = Vec::new();
        next.try_reserve_exact(len)
            .map_err(|_| StorageError::Allocation)?;
        next.push(self.scope(h)?[0]);
        for i in 1..len {
            let binding = self.binding(h, i)?;
            next.push(if (start..=end).contains(&i) {
                Binding::Local(if copy {
                    self.binding_value(binding)?
                } else {
                    None
                })
            } else if let Binding::Local(v) = binding {
                // Promotion does not change observable identity or value. A
                // failed later allocation leaves a valid, retryable directory.
                let shared = Binding::Shared(self.publish(Payload::Shared(v), false)?);
                *self.binding_mut(h, i)? = shared;
                shared
            } else {
                binding
            });
        }
        self.publish(Payload::Environment(next), false)
    }

    pub fn cell(&self, h: Handle, depth: u8, key: u8) -> Result<Option<Slot>, StorageError> {
        let b = self.binding(self.owner(h, depth)?, usize::from(key) + 1)?;
        self.binding_value(b)
    }
    /// The first write must initialize. Later writes require an initialized cell.
    pub fn set_cell(
        &mut self,
        h: Handle,
        depth: u8,
        key: u8,
        value: Slot,
        init: bool,
    ) -> Result<bool, StorageError> {
        self.validate_member(value)?;
        let owner = self.owner(h, depth)?;
        let at = usize::from(key) + 1;
        let slot = match self.binding_mut(owner, at)? {
            Binding::Local(slot) => slot,
            Binding::Shared(shared) => {
                let h = *shared;
                let id = self.check(h)?;
                let Some(Payload::Shared(slot)) = &mut self.entries[id].payload else {
                    return Err(StorageError::Kind);
                };
                slot
            }
        };
        if slot.is_none() != init {
            return Ok(false);
        }
        *slot = Some(value);
        Ok(true)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::Callable;
    #[test]
    fn empty_scope_reuse_requires_the_identical_live_parent() {
        let mut heap = Heap::new(8192);
        let parent = heap.environment(None, 1).unwrap();
        let other = heap.environment(None, 1).unwrap();
        let h = heap.environment(Some(parent), 0).unwrap();
        let bytes = heap.used();
        let same = heap.call_environment(Some(h), Some(parent), 0).unwrap();
        assert_eq!(same, h);
        assert_eq!(heap.used(), bytes);
        let distinct = heap.call_environment(Some(h), Some(other), 0).unwrap();
        assert_ne!(h, distinct);
        let locals = heap.call_environment(Some(h), Some(parent), 1).unwrap();
        assert_ne!(locals, h);
        assert_ne!(
            locals,
            heap.call_environment(Some(locals), Some(parent), 0)
                .unwrap()
        );
        assert!(heap.set_cell(same, 1, 0, Value::Number(42.), true).unwrap());
        assert_eq!(heap.cell(distinct, 1, 0).unwrap(), None);
        heap.collect(&[same]).unwrap();
        assert_eq!(heap.cell(h, 1, 0).unwrap(), Some(Value::Number(42.)));
        assert_eq!(
            heap.call_environment(Some(h), Some(other), 0),
            Err(StorageError::InvalidHandle)
        );
        assert_eq!(
            heap.call_environment(Some(distinct), Some(parent), 0),
            Err(StorageError::InvalidHandle)
        );
    }

    #[test]
    fn renewal_preserves_external_aliases_and_releases_old_values() {
        let mut heap = Heap::new(8192);
        let outer = heap.environment(None, 1).unwrap();
        let first = heap.environment(Some(outer), 3).unwrap();
        let text = heap.insert(alloc::vec![65]).unwrap();
        let dynamic = Value::String(PayloadKey::Dynamic(text));
        assert!(heap.set_cell(first, 0, 0, Value::Number(1.), true).unwrap());
        assert!(heap.set_cell(first, 0, 1, dynamic, true).unwrap());
        let second = heap.renew_cells(first, 1, 1, true).unwrap();
        assert_eq!(heap.cell(second, 0, 1).unwrap(), Some(dynamic));
        assert!(
            heap.set_cell(second, 0, 1, Value::Number(42.), false)
                .unwrap()
        );
        assert!(
            heap.set_cell(second, 0, 0, Value::Number(2.), false)
                .unwrap()
        );
        assert!(heap.set_cell(second, 0, 2, Value::Null, true).unwrap());
        assert!(heap.set_cell(first, 1, 0, Value::Undefined, true).unwrap());
        assert_eq!(heap.cell(first, 0, 1).unwrap(), Some(dynamic));
        assert_eq!(heap.cell(first, 0, 0).unwrap(), Some(Value::Number(2.)));
        assert_eq!(heap.cell(first, 0, 2).unwrap(), Some(Value::Null));
        assert_eq!(heap.cell(second, 1, 0).unwrap(), Some(Value::Undefined));
        heap.collect(&[second]).unwrap();
        assert!(heap.check(text).is_err());
        let third = heap.renew_cells(second, 0, 0, false).unwrap();
        assert_eq!(heap.cell(third, 0, 0).unwrap(), None);
        assert_eq!(heap.cell(second, 0, 0).unwrap(), Some(Value::Number(2.)));
        assert!(heap.set_cell(third, 0, 1, Value::Undefined, false).unwrap());
        assert_eq!(heap.cell(second, 0, 1).unwrap(), Some(Value::Undefined));
        assert_eq!(heap.collect(&[]).unwrap().live_entries, 0);
    }
    #[test]
    fn failed_renewal_preserves_every_binding() {
        for reservations in 0..=4 {
            let mut h = Heap::new(4096);
            let a = h.environment(None, 3).unwrap();
            let obj = h.object().unwrap();
            assert!(h.set_cell(a, 0, 0, Value::Object(obj), true).unwrap());
            assert!(h.renew_cells(a, 2, 1, false).is_err());
            assert!(h.renew_cells(a, 2, 3, false).is_err());
            h.fail_at = Some(reservations);
            let result = h.renew_cells(a, 1, 1, false);
            h.fail_at = None;
            if result.is_err() {
                assert_eq!(result, Err(StorageError::Allocation))
            }
            h.collect(&[a]).unwrap();
            assert_eq!(h.cell(a, 0, 0).unwrap(), Some(Value::Object(obj)));
            let b = h.renew_cells(a, 1, 1, true).unwrap();
            h.collect(&[b]).unwrap();
            assert_eq!(h.cell(b, 0, 0).unwrap(), Some(Value::Object(obj)));
            h.check(obj).unwrap();
            assert_eq!(h.cell(b, 0, 2).unwrap(), None);
        }
    }
    #[test]
    fn escaped_cells_are_shared_and_cycles_collect() {
        let mut heap = Heap::new(4096);
        let parent = heap.environment(None, 2).unwrap();
        let child = heap.environment(Some(parent), 0).unwrap();
        let function = heap
            .closure(Callable {
                index: 1,
                environment: Some(child),
            })
            .unwrap();
        assert!(!heap.set_cell(child, 1, 0, Value::Undefined, false).unwrap());
        assert!(
            heap.set_cell(parent, 0, 0, Value::Object(function), true)
                .unwrap()
        );
        let text = heap.insert(alloc::vec![65, 66]).unwrap();
        assert!(
            heap.set_cell(parent, 0, 1, Value::String(PayloadKey::Dynamic(text)), true)
                .unwrap()
        );
        assert_eq!(heap.collect(&[function]).unwrap().live_entries, 4);
        assert_eq!(
            heap.cell(child, 1, 0).unwrap(),
            Some(Value::Object(function))
        );
        assert!(heap.set_cell(child, 1, 1, Value::Undefined, false).unwrap());
        assert_eq!(heap.collect(&[child]).unwrap().live_entries, 3);
        assert_eq!(heap.cell(parent, 0, 1).unwrap(), Some(Value::Undefined));
        assert_eq!(heap.collect(&[]).unwrap().live_entries, 0);
        assert_eq!(heap.cell(child, 1, 0), Err(StorageError::InvalidHandle));
    }
}
