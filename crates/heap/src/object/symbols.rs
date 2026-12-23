//! Symbol fields use the same descriptor store and quotas as string fields.
//! A symbol cannot alias a UTF-16 property name or a numeric index.
use super::*;
use crate::{Attributes, Symbol};

#[derive(Debug, PartialEq, Eq)]
pub enum PropertyKey {
    Text(Vec<u16>),
    Symbol(Symbol),
}
impl From<Symbol> for Handle {
    fn from(Symbol([owner, index, generation]): Symbol) -> Self {
        // External symbol words can be malformed. Route a zero generation
        // to the reserved index, never to a live first-generation handle.
        match core::num::NonZeroU32::new(generation) {
            Some(generation) => Self {
                owner,
                index,
                generation,
            },
            None => Self {
                owner,
                index: crate::arena::NONE,
                generation: core::num::NonZeroU32::MIN,
            },
        }
    }
}
impl Heap {
    pub fn new_symbol(&mut self, description: Option<Handle>) -> Result<Symbol, StorageError> {
        if let Some(h) = description {
            self.get(h).ok_or(StorageError::InvalidHandle)?;
        }
        let h = self.publish(Payload::Symbol(description), false)?;
        Ok(Symbol([h.owner, h.index, h.generation.get()]))
    }
    pub fn symbol_description(&self, id: Symbol) -> Result<Option<Handle>, StorageError> {
        match self.lookup(id.into()) {
            // Pinned atom symbols belong to the host API. A guest description
            // must always address flat text, even for a fabricated identity.
            Some(Payload::Symbol(Some(h))) if self.get(*h).is_none() => Err(StorageError::Kind),
            Some(Payload::Symbol(d)) => Ok(*d),
            Some(_) => Err(StorageError::Kind),
            None => Err(StorageError::InvalidHandle),
        }
    }
    pub fn well_known(&self, name: &[u16]) -> Result<Option<Symbol>, StorageError> {
        let Some(ctor) = self.symbol_constructor else {
            return Ok(None);
        };
        match self.own(ctor, name)? {
            Some(Data {
                value: Value::Symbol(id),
                ..
            }) => Ok(Some(id)),
            _ => Ok(None),
        }
    }
    fn argument_iterator(&self, h: Handle) -> Result<Option<(Symbol, Data<Member>)>, StorageError> {
        if !self.header(h)?.has(super::Header::IMPLICIT_ITERATOR)
            || self.symbol_constructor.is_none()
        {
            return Ok(None);
        }
        let Some(r) = self.realm() else {
            return Ok(None);
        };
        let Some(Data {
            value: Value::Symbol(id),
            ..
        }) = self.own(r.registry, &b"Symbol.iterator".map(u16::from))?
        else {
            return Ok(None);
        };
        let f = self
            .own(r.registry, &b"values".map(u16::from))?
            .ok_or(StorageError::Kind)?
            .value;
        Ok(Some((
            id,
            Data {
                value: Member::Value(f),
                attributes: Attributes {
                    enumerable: false,
                    ..Attributes::ORDINARY
                },
            },
        )))
    }
    pub(super) fn prepare_arguments(&mut self, h: Handle) -> Result<(), StorageError> {
        if let Some((id, d)) = self.argument_iterator(h)? {
            self.header_mut(h)?.flags &= !super::Header::IMPLICIT_ITERATOR;
            match self.install_symbol(h, id, d, false) {
                Ok(true) => {}
                err => {
                    self.header_mut(h)?.flags |= super::Header::IMPLICIT_ITERATOR;
                    return Err(err.err().unwrap_or(StorageError::Kind));
                }
            }
        }
        Ok(())
    }
    pub fn symbol_member(
        &self,
        h: Handle,
        id: Symbol,
    ) -> Result<Option<Data<Member>>, StorageError> {
        self.symbol_description(id)?;
        if let Some((k, d)) = self.argument_iterator(h)? {
            if k == id {
                return Ok(Some(d));
            }
        }
        Ok(self.header(h)?.fields.symbol(id.0).copied())
    }
    pub fn symbol_field(
        &self,
        h: Handle,
        i: usize,
    ) -> Result<Option<(Symbol, Data<Member>)>, StorageError> {
        if i == 0
            && let Some(d) = self.argument_iterator(h)?
        {
            return Ok(Some(d));
        }
        Ok(self
            .header(h)?
            .fields
            .symbol_at(i)
            .map(|(id, data)| (Symbol(id), *data)))
    }
    /// A full own-key traversal visits virtual names and string names first.
    pub fn symbol_after_names(
        &self,
        h: Handle,
        i: usize,
    ) -> Result<Option<(Symbol, Data<Member>)>, StorageError> {
        let head = self.header(h)?;
        let fields = &head.fields;
        let names = fields.string_count();
        if names == fields.physical_count() && !head.has(super::Header::IMPLICIT_ITERATOR) {
            return Ok(None);
        }
        let virtuals = match head.identity {
            Identity::Text(Some(id)) => self.get(id).ok_or(StorageError::InvalidHandle)?.len(),
            Identity::Memory(_) => self.indexed_length(h)?.unwrap_or(0) as usize,
            _ => usize::from(fields.length().is_some()),
        };
        let Some(offset) = i.checked_sub(names).and_then(|n| n.checked_sub(virtuals)) else {
            return Ok(None);
        };
        self.symbol_field(h, offset)
    }
    pub fn own_key_at(
        &self,
        h: Handle,
        i: usize,
    ) -> Result<Option<(PropertyKey, Data<Member>)>, StorageError> {
        if let Some((name, d)) = self.field(h, i)? {
            let mut key = Vec::new();
            key.try_reserve_exact(name.len())?;
            key.extend_from_slice(&name);
            return Ok(Some((PropertyKey::Text(key), d)));
        }
        Ok(self
            .symbol_after_names(h, i)?
            .map(|(id, d)| (PropertyKey::Symbol(id), d)))
    }
    pub fn observed_key(
        &mut self,
        h: Handle,
        key: &PropertyKey,
    ) -> Result<Option<Data<Member>>, StorageError> {
        match key {
            PropertyKey::Text(k) => self.observed_member(h, k),
            PropertyKey::Symbol(id) => self.symbol_member(h, *id),
        }
    }
    pub fn define_key(
        &mut self,
        h: Handle,
        key: PropertyKey,
        d: Data<PropertyValue>,
        same: bool,
    ) -> Result<bool, StorageError> {
        match key {
            PropertyKey::Text(k) => self.define(h, k, d, |_, _| same),
            PropertyKey::Symbol(id) => self.define_symbol(
                h,
                id,
                Data {
                    value: Member::Value(d.value),
                    attributes: d.attributes,
                },
                same,
            ),
        }
    }
    pub fn define_symbol(
        &mut self,
        h: Handle,
        id: Symbol,
        d: Data<Member>,
        same: bool,
    ) -> Result<bool, StorageError> {
        self.symbol_description(id)?;
        self.prepare_arguments(h)?;
        self.install_symbol(h, id, d, same)
    }
    fn install_symbol(
        &mut self,
        h: Handle,
        id: Symbol,
        d: Data<Member>,
        same: bool,
    ) -> Result<bool, StorageError> {
        self.symbol_description(id)?;
        let getter = match d.value {
            Member::Value(v) => {
                self.validate_member(v)?;
                false
            }
            Member::Accessor(pair) if !d.attributes.writable => {
                let (get, set) = pair.methods();
                for f in [get, set].into_iter().flatten() {
                    if !self.is_callable(f)? {
                        return Err(StorageError::Kind);
                    }
                }
                get.is_some()
            }
            _ => return Err(StorageError::Kind),
        };
        let prev = self.header(h)?.fields.symbol(id.0);
        if let Some(old) = prev.filter(|p| !p.attributes.configurable) {
            match (old.value, d.value) {
                (Member::Accessor(_), _) => return Ok(*old == d),
                (_, Member::Accessor(_)) => return Ok(false),
                _ => {}
            }
        }
        let (entry, reserve) = self.entry_with_budget(h.index as usize);
        let Some(Payload::Object(object)) = entry.payload.as_mut() else {
            return Err(StorageError::Kind);
        };
        let mut cost = 0;
        let head = &mut object.0[0];
        let done = head.fields.define_symbol(
            id.0,
            d,
            |_, _| same,
            |n| {
                cost = n;
                reserve(n)
            },
        )?;
        if done {
            head.has_getters |= getter;
            self.charge(cost);
        }
        Ok(done)
    }
    pub fn delete_symbol(&mut self, h: Handle, id: Symbol) -> Result<bool, StorageError> {
        self.symbol_description(id)?;
        self.prepare_arguments(h)?;
        let f = &mut self.header_mut(h)?.fields;
        let before = f.bytes();
        if !f.delete_symbol(id.0) {
            return Ok(false);
        }
        let delta = before - f.bytes();
        self.reclaim_fields(delta);
        Ok(true)
    }
    pub(super) fn restrict_symbol(
        &mut self,
        h: Handle,
        i: usize,
        frozen: bool,
    ) -> Result<bool, StorageError> {
        let Some((id, d)) = self.symbol_after_names(h, i)? else {
            return Ok(false);
        };
        let attributes = Attributes {
            writable: !frozen && d.attributes.writable,
            configurable: false,
            ..d.attributes
        };
        self.define_symbol(h, id, Data { attributes, ..d }, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_keep_descriptions_and_values_alive_until_deletion() {
        let mut h = Heap::new(8192);
        let o = h.object().unwrap();
        let text = h.insert(alloc::vec![0xd800]).unwrap();
        let k = h.new_symbol(Some(text)).unwrap();
        let value = h.new_symbol(None).unwrap();
        let field = Data::ordinary(Member::Value(Value::Symbol(value)));
        let old_limit = h.limit;
        h.limit = h.used();
        assert_eq!(
            h.define_symbol(o, k, field, false),
            Err(StorageError::Limit)
        );
        assert!(h.symbol_member(o, k).unwrap().is_none());
        h.limit = old_limit;
        assert!(h.define_symbol(o, k, field, false).unwrap());
        assert_eq!(h.collect(&[o]).unwrap().live_entries, 4);
        assert_eq!(h.symbol_description(k).unwrap(), Some(text));
        assert_eq!(h.get(text), Some(&[0xd800][..]));
        assert!(h.delete_symbol(o, k).unwrap());
        assert_eq!(h.collect(&[o]).unwrap().live_entries, 1);
        let fresh = h.new_symbol(None).unwrap();
        assert_ne!(k, fresh);
        assert_eq!(h.symbol_member(o, k), Err(StorageError::InvalidHandle));
        assert_eq!(
            h.symbol_description(value),
            Err(StorageError::InvalidHandle)
        );
    }

    #[test]
    fn keys_reject_wrong_arenas_and_non_symbol_entries() {
        let mut h = Heap::new(8192);
        let o = h.object().unwrap();
        let Symbol([owner, index, _]) = h.new_symbol(None).unwrap();
        assert_eq!(
            h.symbol_description(Symbol([owner, index, 0])),
            Err(StorageError::InvalidHandle)
        );
        let foreign = Heap::new(8192).new_symbol(None).unwrap();
        assert_eq!(
            h.symbol_member(o, foreign),
            Err(StorageError::InvalidHandle)
        );
        let invalid = Symbol([o.owner, o.index, o.generation.get()]);
        assert_eq!(h.symbol_member(o, invalid), Err(StorageError::Kind));
        let atom = h.publish(Payload::Atom(alloc::vec![1]), true).unwrap();
        let handle = h.publish(Payload::Symbol(Some(atom)), true).unwrap();
        let invalid = Symbol([handle.owner, handle.index, handle.generation.get()]);
        assert_eq!(h.symbol_description(invalid), Err(StorageError::Kind));
    }
}
