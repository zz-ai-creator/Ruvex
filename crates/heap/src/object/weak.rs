//! Weak edges deliberately do not participate in Object::edge.
//! The generation check distinguishes a reclaimed target from a reused slot.
use super::*;
use crate::arena::NONE;

impl Heap {
    fn keep(&mut self, target: Handle) -> Result<(), StorageError> {
        let i = self.check(target)?;
        let e = &mut self.entries[i];
        if e.kept_next == NONE {
            // The final link points to itself so NONE always means unlisted.
            e.kept_next = if self.kept == NONE {
                target.index
            } else {
                self.kept
            };
            self.kept = target.index;
        }
        Ok(())
    }

    /// Host checkpoint after the running script and its microtasks finish.
    pub fn clear_kept_objects(&mut self) {
        let mut i = core::mem::replace(&mut self.kept, NONE);
        while i != NONE {
            let next = core::mem::replace(&mut self.entries[i as usize].kept_next, NONE);
            if i == next {
                break;
            }
            i = next;
        }
    }

    pub fn weak_reference(
        &mut self,
        proto: Handle,
        target: Handle,
    ) -> Result<Handle, StorageError> {
        if !matches!(
            self.lookup(target),
            Some(Payload::Object(_) | Payload::Symbol(_))
        ) {
            return Err(StorageError::Kind);
        }
        let h = self.object()?;
        if !self.set_prototype(h, Prototype::Link(proto))? {
            return Err(StorageError::Kind);
        }
        self.header_mut(h)?.identity = Identity::WeakReference(target);
        self.keep(target)?;
        Ok(h)
    }

    /// None denotes an incompatible receiver. A cleared edge yields undefined.
    pub fn dereference(&mut self, h: Handle) -> Result<Option<PropertyValue>, StorageError> {
        let Identity::WeakReference(target) = self.header(h)?.identity else {
            return Ok(None);
        };
        let v = match self.lookup(target) {
            None => return Ok(Some(Value::Undefined)),
            Some(Payload::Object(_)) => Value::Object(target),
            Some(Payload::Symbol(_)) => Value::Symbol(crate::Symbol([
                target.owner,
                target.index,
                target.generation.get(),
            ])),
            _ => return Err(StorageError::Kind),
        };
        self.keep(target)?;
        Ok(Some(v))
    }
}

// Only callback, holdings and reserved jobs participate in tracing.
// Target and token are generation-checked, non-owning identities.
pub(crate) struct Registry {
    callback: Handle,
    cells: Vec<Cell>,
    free: Option<usize>,
}
enum Cell {
    Vacant(Option<usize>),
    Live {
        target: Option<Handle>,
        token: Option<Handle>,
        held: PropertyValue,
        job: Handle,
    },
}
impl Registry {
    pub(crate) fn bytes(&self) -> usize {
        size_of::<Self>() + self.cells.capacity() * size_of::<Cell>()
    }
    pub(crate) fn edge(&self, i: usize) -> Option<Option<Handle>> {
        if i == 0 {
            return Some(Some(self.callback));
        }
        Some(match self.cells.get((i - 1) / 2)? {
            Cell::Vacant(_) => None,
            Cell::Live { job, .. } if i % 2 == 1 => Some(*job),
            Cell::Live { held, .. } => crate::environment::root(Some(*held)),
        })
    }
    fn release(&mut self, i: usize) {
        self.cells[i] = Cell::Vacant(self.free);
        self.free = Some(i);
    }
}
impl Heap {
    pub fn finalization_registry(
        &mut self,
        proto: Handle,
        callback: Handle,
    ) -> Result<Handle, StorageError> {
        if !self.is_callable(callback)? {
            return Err(StorageError::Kind);
        }
        let h = self.object()?;
        if !self.set_prototype(h, Prototype::Link(proto))? {
            return Err(StorageError::Kind);
        }
        let mut data = Vec::new();
        self.preflight(size_of::<Registry>())?;
        self.reservation()?;
        data.try_reserve_exact(1)?;
        data.push(Registry {
            callback,
            cells: Vec::new(),
            free: None,
        });
        let id = self.publish(Payload::Registry(data), false)?;
        self.header_mut(h)?.identity = Identity::FinalizationRegistry(id);
        Ok(h)
    }
    fn registry_id(&self, h: Handle) -> Result<Handle, StorageError> {
        match self.header(h)?.identity {
            Identity::FinalizationRegistry(id) => Ok(id),
            _ => Err(StorageError::Kind),
        }
    }
    pub fn is_finalization_registry(&self, h: Handle) -> Result<bool, StorageError> {
        Ok(matches!(
            self.header(h)?.identity,
            Identity::FinalizationRegistry(_)
        ))
    }
    fn registry_mut(&mut self, id: Handle) -> &mut Registry {
        let Some(Payload::Registry(data)) = &mut self.entries[id.index as usize].payload else {
            unreachable!()
        };
        &mut data[0]
    }
    pub fn register_target(
        &mut self,
        h: Handle,
        target: Handle,
        held: PropertyValue,
        token: Option<Handle>,
    ) -> Result<(), StorageError> {
        let id = self.registry_id(h)?;
        self.validate_member(held)?;
        for key in [Some(target), token].into_iter().flatten() {
            if !matches!(
                self.lookup(key),
                Some(Payload::Object(_) | Payload::Symbol(_))
            ) {
                return Err(StorageError::Kind);
            }
        }
        let r = self.registry_mut(id);
        let index = r.free.unwrap_or(r.cells.len());
        let job = self.reserve_cleanup(id, index)?;
        let cell = Cell::Live {
            target: Some(target),
            token,
            held,
            job,
        };
        if let Some(i) = self.registry_mut(id).free {
            let r = self.registry_mut(id);
            let Cell::Vacant(next) = r.cells[i] else {
                unreachable!()
            };
            r.free = next;
            r.cells[i] = cell;
        } else {
            let capacity = self.registry_mut(id).cells.capacity();
            if index == capacity {
                // Bound spare slots and fall back to one cell under memory pressure.
                let count = capacity
                    .clamp(1, 256)
                    .min((self.available() / size_of::<Cell>()).max(1));
                let bytes = count * size_of::<Cell>();
                self.preflight(bytes)?;
                self.reservation()?;
                self.registry_mut(id).cells.try_reserve_exact(count)?;
                self.charge(bytes);
            }
            self.registry_mut(id).cells.push(cell);
        }
        Ok(())
    }
    pub fn unregister_target(&mut self, h: Handle, key: Handle) -> Result<bool, StorageError> {
        self.check(key)?;
        let id = self.registry_id(h)?;
        let r = self.registry_mut(id);
        let mut found = false;
        let mut pending = false;
        for i in 0..r.cells.len() {
            if let Cell::Live {
                token: Some(t),
                target,
                ..
            } = r.cells[i]
                && t == key
            {
                pending |= target.is_none();
                r.release(i);
                found = true;
            }
        }
        if pending {
            self.remove_cancelled(id);
        }
        Ok(found)
    }
    // No allocation or invocation is permitted after the GC mark commit.
    pub(crate) fn queue_dead_targets(&mut self, index: usize) {
        let Some(Payload::Registry(mut data)) = self.entries[index].payload.take() else {
            unreachable!()
        };
        for cell in &mut data[0].cells {
            if let Cell::Live { target, job, .. } = cell
                && let Some(h) = *target
                && !self.entries[h.index as usize].marked
            {
                *target = None;
                self.enqueue_cleanup(*job);
            }
        }
        self.entries[index].payload = Some(Payload::Registry(data));
    }
    pub(super) fn is_cancelled(&self, id: Handle, slot: usize, job: Handle) -> bool {
        let Some(Payload::Registry(data)) = self.lookup(id) else {
            unreachable!()
        };
        !matches!(data[0].cells[slot],Cell::Live{job:j,..} if j==job)
    }
    pub(super) fn start_cleanup(
        &mut self,
        id: Handle,
        index: usize,
        job: Handle,
    ) -> Option<(Handle, PropertyValue)> {
        let r = self.registry_mut(id);
        if let Cell::Live {
            token,
            job: current,
            held,
            ..
        } = &mut r.cells[index]
            && *current == job
        {
            *token = None;
            Some((r.callback, *held))
        } else {
            None
        }
    }
    pub(super) fn finish_cleanup(&mut self, id: Handle, index: usize, job: Handle) {
        let r = self.registry_mut(id);
        if matches!(r.cells[index],Cell::Live{job:current,..} if current==job) {
            r.release(index);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn registry_reuses_cancelled_slots_and_releases_spare_capacity() {
        let mut h = Heap::new(1 << 22);
        let proto = h.object().unwrap();
        let cb = h
            .guest_function(
                Callable {
                    index: 1,
                    environment: None,
                },
                PayloadKey::Empty,
                1,
                false,
            )
            .unwrap();
        let r = h.finalization_registry(proto, cb).unwrap();
        let token = h.object().unwrap();
        let held = h.object().unwrap();
        let mut peak = None;
        for _ in 0..3 {
            for _ in 0..513 {
                let target = h.object().unwrap();
                h.register_target(r, target, Value::Object(held), Some(token))
                    .unwrap();
            }
            assert_eq!(*peak.get_or_insert(h.used()), h.used());
            assert!(h.collect_with_work(&[r, token], 2).is_err());
            h.collect(&[r, token]).unwrap();
            assert!(h.lookup(held).is_some());
            assert!(h.unregister_target(r, token).unwrap());
            h.collect(&[r, token, held]).unwrap();
        }
        h.collect(&[]).unwrap();
        assert_eq!(h.used(), 0);
    }

    #[test]
    fn targets_survive_checkpoint_until_cleared() {
        let mut h = Heap::new(1 << 16);
        let proto = h.object().unwrap();
        let obj = h.object().unwrap();
        let sym = h.new_symbol(None).unwrap();
        let a = h.weak_reference(proto, obj).unwrap();
        let b = h.weak_reference(proto, sym.into()).unwrap();
        h.collect(&[a, b]).unwrap();
        h.clear_kept_objects();
        for _ in 0..2 {
            assert_eq!(h.dereference(a).unwrap(), Some(Value::Object(obj)));
        }
        h.collect(&[a, b]).unwrap();
        assert_eq!(h.dereference(b).unwrap(), Some(Value::Undefined));
        h.clear_kept_objects();
        h.collect(&[a, b]).unwrap();
        let _replacement = h.object().unwrap();
        assert_eq!(h.dereference(a).unwrap(), Some(Value::Undefined));
        assert_eq!(h.dereference(proto).unwrap(), None);
    }
}
