//! Per-object private elements are outside the public property namespace.
//! Each class evaluation creates new keys. Only objects with private
//! elements pay for a table. A link carries no address or host pointer.
use crate::{Handle, Heap, PropertyValue, StorageError, Symbol, arena::Payload};
use alloc::vec::Vec;
use core::num::NonZeroU32;

#[derive(Clone, Copy)]
pub(super) struct Link {
    index: u32,
    generation: NonZeroU32,
}
impl Link {
    pub(super) fn handle(self, owner: u32) -> Handle {
        Handle {
            owner,
            index: self.index,
            generation: self.generation.get(),
        }
    }
}
const _: () = assert!(size_of::<Option<Link>>() == 8);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PrivateElement {
    Field(PropertyValue),
    Method(Handle),
    Accessor {
        get: Option<Handle>,
        set: Option<Handle>,
    },
}

pub(super) struct Slot {
    key: Symbol,
    value: PrivateElement,
}
impl Slot {
    pub(super) fn edge(&self, n: usize) -> Option<Handle> {
        match (n, self.value) {
            (0, _) => Some(self.key.into()),
            (1, PrivateElement::Field(v)) => crate::environment::root(Some(v)),
            (1, PrivateElement::Method(h)) => Some(h),
            (1, PrivateElement::Accessor { get, .. }) => get,
            (2, PrivateElement::Accessor { set, .. }) => set,
            _ => None,
        }
    }
}

impl Heap {
    fn private_table(&self, h: Handle, key: Symbol) -> Result<Option<usize>, StorageError> {
        self.symbol_description(key)?;
        let i = self.check(h)?;
        let Some(Payload::Object(object)) = &self.entries[i].payload else {
            return Err(StorageError::Kind);
        };
        object
            .1
            .map(|v| self.check(v.handle(self.owner)))
            .transpose()
    }

    pub fn private_element(
        &self,
        h: Handle,
        key: Symbol,
    ) -> Result<Option<PrivateElement>, StorageError> {
        let Some(i) = self.private_table(h, key)? else {
            return Ok(None);
        };
        let Some(Payload::Private(table)) = &self.entries[i].payload else {
            return Err(StorageError::Kind);
        };
        Ok(table
            .iter()
            .find(|slot| slot.key == key)
            .map(|slot| slot.value))
    }

    /// Return false for a missing key or a non-field. An accessor call
    /// belongs to the interpreter and never runs under a heap borrow.
    pub fn write_private(
        &mut self,
        h: Handle,
        key: Symbol,
        v: PropertyValue,
    ) -> Result<bool, StorageError> {
        self.validate_member(v)?;
        let Some(i) = self.private_table(h, key)? else {
            return Ok(false);
        };
        let Some(Payload::Private(table)) = &mut self.entries[i].payload else {
            return Err(StorageError::Kind);
        };
        let Some(Slot {
            value: PrivateElement::Field(cell),
            ..
        }) = table.iter_mut().find(|slot| slot.key == key)
        else {
            return Ok(false);
        };
        *cell = v;
        Ok(true)
    }

    /// A second definition fails even when the receiver was returned by
    /// another constructor. The two halves of an accessor may pair once.
    pub fn add_private(
        &mut self,
        h: Handle,
        key: Symbol,
        value: PrivateElement,
    ) -> Result<bool, StorageError> {
        use PrivateElement::*;
        match value {
            Field(v) => self.validate_member(v)?,
            Method(f) => {
                if !self.is_callable(f)? {
                    return Err(StorageError::Kind);
                }
            }
            Accessor { get, set } => {
                if get.is_none() && set.is_none() {
                    return Err(StorageError::Kind);
                }
                for f in [get, set].into_iter().flatten() {
                    if !self.is_callable(f)? {
                        return Err(StorageError::Kind);
                    }
                }
            }
        }
        let slot = Slot { key, value };
        if let Some(i) = self.private_table(h, key)? {
            let (entry, reserve) = self.entry_with_budget(i);
            let Some(Payload::Private(table)) = &mut entry.payload else {
                return Err(StorageError::Kind);
            };
            if let Some(existing) = table.iter_mut().find(|s| s.key == key) {
                if let (Accessor { get, set }, Accessor { get: a, set: b }) =
                    (&mut existing.value, value)
                {
                    if get.is_some() && a.is_some() || set.is_some() && b.is_some() {
                        return Ok(false);
                    }
                    *get = get.or(a);
                    *set = set.or(b);
                    return Ok(true);
                }
                return Ok(false);
            }
            reserve(size_of::<Slot>())?;
            table.try_reserve(1)?;
            table.push(slot);
            self.charge(size_of::<Slot>());
        } else {
            self.reservation()?;
            let mut table = Vec::new();
            table.try_reserve_exact(1)?;
            table.push(slot);
            let t = self.publish(Payload::Private(table), false)?;
            let Some(Payload::Object(object)) = &mut self.entries[h.index as usize].payload else {
                unreachable!()
            };
            object.1 = Some(Link {
                index: t.index,
                generation: NonZeroU32::new(t.generation).expect("live generation"),
            });
        }
        Ok(true)
    }
}
