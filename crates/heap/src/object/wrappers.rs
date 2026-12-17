//! Numeric and Boolean data are private slots, independent of properties
//! and of later mutations to the object's prototype chain.
use super::*;
use crate::Attributes;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scalar {
    Number(f64),
    Symbol(crate::Symbol),
    Boolean(bool),
    BigInt { negative: bool, words: PayloadKey },
}
impl Scalar {
    pub const BIGINT_ZERO: Self = Self::BigInt {
        negative: false,
        words: PayloadKey::Empty,
    };
    pub fn from_value(value: PropertyValue) -> Option<Self> {
        match value {
            Value::Boolean(b) => Some(Self::Boolean(b)),
            Value::Symbol(id) => Some(Self::Symbol(id)),
            Value::Number(n) => Some(Self::Number(n)),
            Value::BigInt { negative, words } => Some(Self::BigInt { negative, words }),
            _ => None,
        }
    }
    pub fn value(self) -> PropertyValue {
        match self {
            Self::Boolean(b) => Value::Boolean(b),
            Self::Number(n) => Value::Number(n),
            Self::Symbol(id) => Value::Symbol(id),
            Self::BigInt { negative, words } => Value::BigInt { negative, words },
        }
    }
    fn index(self) -> usize {
        match self {
            Self::Number(_) => 0,
            Self::Boolean(_) => 1,
            Self::BigInt { .. } => 2,
            Self::Symbol(_) => 3,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Identity {
    Ordinary,
    Namespace(Namespace),
    Enumeration(Handle),
    Iterating(u32, u32, [u8; 7]),
    Exhausted(Iteration),
    Memory(Handle),
    Function(CallTarget),
    // Retain signed zero and NaN payloads without imposing f64 alignment
    // on every ordinary object.
    Numeric([u8; 8]),
    Logical(bool),
    Symbol(crate::Symbol),
    // No string-unit key is valid here. Store only the active integer
    // representation so the common header still fits the call target.
    Integer(bool, Handle),
    IntegerLiteral(bool, u16),
    IntegerZero,
    Text(Option<Handle>),
}
impl Identity {
    pub(super) fn call(self) -> CallTarget {
        if let Self::Function(target) = self {
            target
        } else {
            CallTarget::Absent
        }
    }
}

impl Heap {
    pub fn scalar_data(&self, h: Handle) -> Result<Option<Scalar>, StorageError> {
        Ok(match self.header(h)?.identity {
            Identity::Numeric(bits) => Some(Scalar::Number(f64::from_le_bytes(bits))),
            Identity::Logical(b) => Some(Scalar::Boolean(b)),
            Identity::Symbol(id) => Some(Scalar::Symbol(id)),
            Identity::Integer(negative, id) => Some(Scalar::BigInt {
                negative,
                words: PayloadKey::Dynamic(id),
            }),
            Identity::IntegerLiteral(negative, id) => Some(Scalar::BigInt {
                negative,
                words: PayloadKey::Literal(id),
            }),
            Identity::IntegerZero => Some(Scalar::BIGINT_ZERO),
            _ => None,
        })
    }
    pub fn symbol_prototype(&self) -> Option<Handle> {
        self.scalar_prototypes[3]
    }
    pub fn publish_symbols(
        &mut self,
        proto: Handle,
        ctor: Handle,
        key: Vec<u16>,
        attributes: crate::Attributes,
    ) -> Result<(), StorageError> {
        let r = self.realm().ok_or(StorageError::Kind)?;
        if key != b"Symbol".map(u16::from)
            || self.symbol_constructor.is_some()
            || !self.is_callable(ctor)?
            || self.prototype(proto)? != Prototype::Link(r.object)
        {
            return Err(StorageError::Kind);
        }
        self.define_initial(
            r.bindings,
            key,
            Data {
                value: Value::Object(ctor),
                attributes,
            },
        )?;
        self.scalar_prototypes[3] = Some(proto);
        self.symbol_constructor = Some(ctor);
        Ok(())
    }
    pub fn scalar_prototype(&self, value: Scalar) -> Option<Handle> {
        self.scalar_prototypes[value.index()]
    }
    pub fn scalar_object(&mut self, value: Scalar, parent: Handle) -> Result<Handle, StorageError> {
        self.header(parent)?;
        self.validate_member(value.value())?;
        let h = self.object()?;
        let head = self.header_mut(h)?;
        head.parent = Prototype::Link(parent);
        head.identity = match value {
            Scalar::Number(n) => Identity::Numeric(n.to_le_bytes()),
            Scalar::Boolean(b) => Identity::Logical(b),
            Scalar::Symbol(id) => Identity::Symbol(id),
            Scalar::BigInt { negative, words } => match words {
                PayloadKey::Dynamic(id) => Identity::Integer(negative, id),
                PayloadKey::Literal(id) => Identity::IntegerLiteral(negative, id),
                PayloadKey::Empty => Identity::IntegerZero,
                PayloadKey::Unit(..) => unreachable!("validated integer key"),
            },
        };
        Ok(h)
    }

    /// Publish the global and the permanent prototype root together.
    /// All fallible initialization precedes the final root assignment.
    pub fn publish_scalar(
        &mut self,
        proto: Handle,
        ctor: Handle,
        key: Vec<u16>,
        attributes: Attributes,
    ) -> Result<(), StorageError> {
        let realm = self.realm().ok_or(StorageError::Kind)?;
        // BigInt.prototype is an ordinary object without [[BigIntData]].
        let scalar = match self.scalar_data(proto)? {
            Some(scalar @ (Scalar::Number(_) | Scalar::Boolean(_))) => scalar,
            None if key == b"BigInt".map(u16::from)
                && matches!(self.header(proto)?.identity, Identity::Ordinary) =>
            {
                Scalar::BIGINT_ZERO
            }
            _ => return Err(StorageError::Kind),
        };
        if self.scalar_prototype(scalar).is_some()
            || !self.is_callable(ctor)?
            || self.prototype(proto)? != Prototype::Link(realm.object)
            || self.member(realm.bindings, &key)?.is_some()
        {
            return Err(StorageError::Kind);
        }
        self.define_initial(
            realm.bindings,
            key,
            Data {
                value: Value::Object(ctor),
                attributes,
            },
        )?;
        self.scalar_prototypes[scalar.index()] = Some(proto);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_box_can_be_the_only_owner_of_a_dynamic_magnitude() {
        let mut heap = Heap::new(1 << 16);
        let proto = heap.object().unwrap();
        let id = heap.insert_integer(alloc::vec![1, 2]).unwrap();
        let data = Scalar::BigInt {
            negative: true,
            words: PayloadKey::Dynamic(id),
        };
        let h = heap.scalar_object(data, proto).unwrap();
        assert_eq!(heap.collect(&[h]).unwrap().live_entries, 3);
        assert_eq!(heap.scalar_data(h).unwrap(), Some(data));
        assert_eq!(heap.integer(id), Some(&[1, 2][..]));
        let invalid = Scalar::BigInt {
            negative: false,
            words: PayloadKey::Unit(id, 0),
        };
        assert_eq!(heap.scalar_object(invalid, proto), Err(StorageError::Kind));
        assert_eq!(heap.collect(&[proto]).unwrap().live_entries, 1);
        assert!(heap.integer(id).is_none());
        assert_eq!(
            heap.scalar_object(data, proto),
            Err(StorageError::InvalidHandle)
        );
    }

    #[test]
    fn branding_does_not_enlarge_the_call_payload() {
        assert_eq!(size_of::<Identity>(), size_of::<CallTarget>());
    }
    #[test]
    fn scalar_brand_survives_collection_and_prototype_changes() {
        let mut h = Heap::new(8192);
        let parent = h.object().unwrap();
        let a = h.scalar_object(Scalar::Number(-0.), parent).unwrap();
        let b = h.scalar_object(Scalar::Boolean(false), a).unwrap();
        assert_eq!(h.scalar_data(parent).unwrap(), None);
        assert!(!h.is_callable(a).unwrap());
        assert!(!h.is_callable(b).unwrap());
        assert!(h.set_prototype(a, Prototype::Null).unwrap());
        assert_eq!(h.collect(&[b]).unwrap().live_entries, 2);
        let Some(Scalar::Number(n)) = h.scalar_data(a).unwrap() else {
            panic!()
        };
        assert_eq!(n.to_bits(), (-0f64).to_bits());
        assert_eq!(h.scalar_data(b).unwrap(), Some(Scalar::Boolean(false)));
        h.collect(&[]).unwrap();
        assert_eq!(h.scalar_data(a), Err(StorageError::InvalidHandle));
    }
}
