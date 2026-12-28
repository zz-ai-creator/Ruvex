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
    WeakReference(Handle),
    FinalizationRegistry(Handle),
    RegExpLiteral(u16),
    RegExpDynamic(Handle),
    RegExpDerived(Handle),
    Namespace(Namespace),
    // Store nanoseconds without imposing i64 alignment on every object.
    PlainTime([u8; 8]),
    PlainYearMonth(ruvex_calendar::Civil, u8),
    PlainMonthDay(ruvex_calendar::Civil, u8),
    PlainDate(ruvex_calendar::PlainDate),
    PlainDateTime(ruvex_calendar::PlainDateTime),
    ZonedDateTime(ruvex_calendar::ZonedDateTime),
    Duration(Handle),
    Enumeration(Handle),
    Generator(Handle),
    CompletedGenerator,
    AsyncGenerator(Handle),
    Iterating(u32, core::num::NonZeroU32, [u8; 7]),
    RegExpIterator(Handle),
    RegExpIteratorDone,
    Exhausted(Iteration),
    Collection(Handle),
    Promise(Handle),
    Memory(Handle),
    Function(CallTarget),
    // Keep [[InitialName]] independently of the mutable own name descriptor.
    NamedBuiltin(Handle, core::num::NonZeroU16),
    // Distinct vacant variants avoid a second tag in every object.
    Proxy(Handle, Option<core::num::NonZeroU16>),
    RevokedProxy(Option<core::num::NonZeroU16>),
    Captured(Handle, core::num::NonZeroU16),
    Revoker(Handle, core::num::NonZeroU16),
    SpentRevoker(core::num::NonZeroU16),
    // Retain signed zero and NaN payloads without imposing f64 alignment
    // on every ordinary object.
    Instant(ruvex_calendar::Instant),
    Date([u8; 8]),
    Numeric([u8; 8]),
    Logical(bool),
    Symbol(crate::Symbol),
    // No string-unit key is valid here. Store only the active integer
    // representation so the common header still fits the call target.
    Integer(bool, Handle),
    IntegerLiteral(bool, u16),
    IntegerSmall(bool, [u32; 2]),
    IntegerZero,
    Text(Option<Handle>),
}
impl Identity {
    pub(super) fn call(self) -> CallTarget {
        match self {
            Self::Function(target) => target,
            Self::NamedBuiltin(_, code)
            | Self::Proxy(_, Some(code))
            | Self::RevokedProxy(Some(code))
            | Self::Captured(_, code)
            | Self::Revoker(_, code)
            | Self::SpentRevoker(code) => CallTarget::Native(code),
            _ => CallTarget::Absent,
        }
    }
}

impl Heap {
    pub fn partial_calendar(&self, h: Handle) -> Result<Option<u8>, StorageError> {
        Ok(match self.header(h)?.identity {
            Identity::PlainYearMonth(_, k) | Identity::PlainMonthDay(_, k) => Some(k),
            _ => None,
        })
    }
    pub fn year_month_object(
        &mut self,
        parent: Handle,
        date: ruvex_calendar::Civil,
        calendar: u8,
    ) -> Result<Handle, StorageError> {
        let h = self.object()?;
        if !self.set_prototype(h, crate::Prototype::Link(parent))? {
            return Err(StorageError::Kind);
        }
        self.header_mut(h)?.identity = Identity::PlainYearMonth(date, calendar);
        Ok(h)
    }
    pub fn year_month(&self, h: Handle) -> Result<Option<ruvex_calendar::Civil>, StorageError> {
        Ok(match self.header(h)?.identity {
            Identity::PlainYearMonth(d, _) => Some(d),
            _ => None,
        })
    }
    pub fn month_day_object(
        &mut self,
        parent: Handle,
        date: ruvex_calendar::Civil,
        calendar: u8,
    ) -> Result<Handle, StorageError> {
        let h = self.object()?;
        if !self.set_prototype(h, crate::Prototype::Link(parent))? {
            return Err(StorageError::Kind);
        }
        self.header_mut(h)?.identity = Identity::PlainMonthDay(date, calendar);
        Ok(h)
    }
    pub fn month_day(&self, h: Handle) -> Result<Option<ruvex_calendar::Civil>, StorageError> {
        Ok(match self.header(h)?.identity {
            Identity::PlainMonthDay(d, _) => Some(d),
            _ => None,
        })
    }
    pub fn plain_date_object(
        &mut self,
        parent: Handle,
        date: ruvex_calendar::PlainDate,
    ) -> Result<Handle, StorageError> {
        let h = self.object()?;
        if !self.set_prototype(h, crate::Prototype::Link(parent))? {
            return Err(StorageError::Kind);
        }
        self.header_mut(h)?.identity = Identity::PlainDate(date);
        Ok(h)
    }
    pub fn plain_date(&self, h: Handle) -> Result<Option<ruvex_calendar::PlainDate>, StorageError> {
        Ok(match self.header(h)?.identity {
            Identity::PlainDate(d) => Some(d),
            _ => None,
        })
    }
    pub fn plain_date_time_object(
        &mut self,
        parent: Handle,
        date: ruvex_calendar::PlainDateTime,
    ) -> Result<Handle, StorageError> {
        let h = self.object()?;
        if !self.set_prototype(h, crate::Prototype::Link(parent))? {
            return Err(StorageError::Kind);
        }
        self.header_mut(h)?.identity = Identity::PlainDateTime(date);
        Ok(h)
    }
    pub fn plain_date_time(
        &self,
        h: Handle,
    ) -> Result<Option<ruvex_calendar::PlainDateTime>, StorageError> {
        Ok(match self.header(h)?.identity {
            Identity::PlainDateTime(d) => Some(d),
            _ => None,
        })
    }
    pub fn zoned_date_time_object(
        &mut self,
        parent: Handle,
        date: ruvex_calendar::ZonedDateTime,
    ) -> Result<Handle, StorageError> {
        let h = self.object()?;
        if !self.set_prototype(h, crate::Prototype::Link(parent))? {
            return Err(StorageError::Kind);
        }
        self.header_mut(h)?.identity = Identity::ZonedDateTime(date);
        Ok(h)
    }
    pub fn zoned_date_time(
        &self,
        h: Handle,
    ) -> Result<Option<ruvex_calendar::ZonedDateTime>, StorageError> {
        Ok(match self.header(h)?.identity {
            Identity::ZonedDateTime(d) => Some(d),
            _ => None,
        })
    }
    pub fn plain_time_object(
        &mut self,
        parent: Handle,
        time: ruvex_calendar::PlainTime,
    ) -> Result<Handle, StorageError> {
        let h = self.object()?;
        if !self.set_prototype(h, crate::Prototype::Link(parent))? {
            return Err(StorageError::Kind);
        }
        self.header_mut(h)?.identity = Identity::PlainTime(time.nanos().to_le_bytes());
        Ok(h)
    }
    pub fn plain_time(&self, h: Handle) -> Result<Option<ruvex_calendar::PlainTime>, StorageError> {
        Ok(match self.header(h)?.identity {
            Identity::PlainTime(d) => Some(ruvex_calendar::PlainTime::wrapping(i128::from(
                i64::from_le_bytes(d),
            ))),
            _ => None,
        })
    }
    pub fn duration_object(
        &mut self,
        parent: Handle,
        record: Handle,
    ) -> Result<Handle, StorageError> {
        let h = self.object()?;
        if !self.set_prototype(h, crate::Prototype::Link(parent))? {
            return Err(StorageError::Kind);
        }
        self.header_mut(h)?.identity = Identity::Duration(record);
        Ok(h)
    }
    pub fn duration_record(&self, h: Handle) -> Result<Option<Handle>, StorageError> {
        Ok(match self.header(h)?.identity {
            Identity::Duration(r) => Some(r),
            _ => None,
        })
    }
    pub fn instant_object(
        &mut self,
        parent: Handle,
        value: ruvex_calendar::Instant,
    ) -> Result<Handle, StorageError> {
        let h = self.object()?;
        if !self.set_prototype(h, crate::Prototype::Link(parent))? {
            return Err(StorageError::Kind);
        }
        self.header_mut(h)?.identity = Identity::Instant(value);
        Ok(h)
    }
    pub fn instant_value(
        &self,
        h: Handle,
    ) -> Result<Option<ruvex_calendar::Instant>, StorageError> {
        Ok(match self.header(h)?.identity {
            Identity::Instant(t) => Some(t),
            _ => None,
        })
    }
    pub fn date_object(&mut self, parent: Handle, value: f64) -> Result<Handle, StorageError> {
        let h = self.object()?;
        if !self.set_prototype(h, crate::Prototype::Link(parent))? {
            return Err(StorageError::Kind);
        }
        self.header_mut(h)?.identity = Identity::Date(value.to_le_bytes());
        Ok(h)
    }
    pub fn date_value(&self, h: Handle) -> Result<Option<f64>, StorageError> {
        Ok(match self.header(h)?.identity {
            Identity::Date(b) => Some(f64::from_le_bytes(b)),
            _ => None,
        })
    }
    pub fn set_date_value(&mut self, h: Handle, value: f64) -> Result<(), StorageError> {
        let Identity::Date(b) = &mut self.header_mut(h)?.identity else {
            return Err(StorageError::Kind);
        };
        *b = value.to_le_bytes();
        Ok(())
    }
    pub fn scalar_data(&self, h: Handle) -> Result<Option<Scalar>, StorageError> {
        Ok(match self.header(h)?.identity {
            Identity::Numeric(bits) => Some(Scalar::Number(f64::from_le_bytes(bits))),
            Identity::Logical(b) => Some(Scalar::Boolean(b)),
            Identity::Symbol(id) => Some(Scalar::Symbol(id)),
            Identity::Integer(negative, id) => Some(Scalar::BigInt {
                negative,
                words: PayloadKey::Dynamic(id),
            }),
            Identity::IntegerSmall(negative, words) => Some(Scalar::BigInt {
                negative,
                words: PayloadKey::Small(words),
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
        head.set_parent(h, Prototype::Link(parent))?;
        head.identity = match value {
            Scalar::Number(n) => Identity::Numeric(n.to_le_bytes()),
            Scalar::Boolean(b) => Identity::Logical(b),
            Scalar::Symbol(id) => Identity::Symbol(id),
            Scalar::BigInt { negative, words } => match words.kind() {
                crate::PayloadKind::Dynamic(id) => Identity::Integer(negative, id),
                crate::PayloadKind::Literal(id) => Identity::IntegerLiteral(negative, id),
                crate::PayloadKind::Small(words) => Identity::IntegerSmall(negative, words),
                crate::PayloadKind::Empty => Identity::IntegerZero,
                crate::PayloadKind::Unit(..) => unreachable!("validated integer key"),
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
            words: PayloadKey::Unit(0),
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
