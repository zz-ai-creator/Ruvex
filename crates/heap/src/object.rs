//! Task-scoped data records. Only pool offsets and checked identities enter
//! stored values. Dynamic keys own their UTF-16 units. Fixed keys may borrow static data.
mod binary;
mod generator;
pub(crate) use generator::Suspension;
pub use generator::{GeneratorFrame, GeneratorState};
mod symbols;
pub(super) use binary::Layout;
pub use binary::{Element, NumericKey};
pub use symbols::PropertyKey;
mod enumeration;
pub(super) use enumeration::Enumeration;
pub use enumeration::EnumerationStep;
mod functions;
mod proxy;
pub use functions::MethodTable;
mod ordered;
mod promise;
pub use ordered::CollectionKind;
pub(crate) use ordered::Ordered;
pub use promise::{Job, Settlement};
pub(crate) use promise::{Link, Promise, Queue};
mod iterator;
pub use iterator::Iteration;
mod string;
mod wrappers;
use crate::{
    Handle, Heap, StorageError,
    arena::{Entry, Payload},
};
use alloc::vec::Vec;
use ruvex_object::{Data, LENGTH, Properties, Resize};
use ruvex_value::Value;
pub use string::FieldName;
use wrappers::Identity;
pub use wrappers::Scalar;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PayloadKey {
    /// A zero-length immutable payload needs no pool entry or managed handle.
    Empty,
    Literal(u16),
    Dynamic(Handle),
    /// One code unit in a traced, immutable text payload.
    Unit(Handle, u32),
    /// A nonzero immutable integer magnitude, least significant limb first.
    Small([u32; 2]),
}
pub type PropertyValue = Value<PayloadKey, PayloadKey, Handle>;
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Member {
    Value(PropertyValue),
    Mapped {
        environment: Handle,
        index: u8,
    },
    Restricted,
    /// A configurable, non-enumerable method that has not been observed yet.
    Deferred {
        code: core::num::NonZeroU16,
        arity: u8,
    },
    Accessor {
        get: Option<Handle>,
        set: Option<Handle>,
    },
}
pub type FieldView<'a> = (FieldName<'a>, Data<Member>);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Namespace {
    Math,
    Reflect,
    Json,
    ArrayBuffer,
    TypedArray,
    DataView,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prototype {
    Intrinsic,
    Null,
    Link(Handle),
}
/// Per-heap identities published only after all initial descriptors exist.
#[derive(Debug, Clone, Copy)]
pub struct Realm {
    pub thrower: Handle,
    pub bindings: Handle,
    pub registry: Handle,
    pub object: Handle,
    pub array: Handle,
    pub string: Handle,
    pub function: Handle,
    pub function_constructor: Handle,
}

struct Header {
    identity: Identity,
    error: Option<core::num::NonZeroU16>,
    parent: Prototype,
    fields: Properties<Member>,
    has_getters: bool,
    // Conservative after a mapped field is removed or reconfigured.
    has_mappings: bool,
    module_namespace: bool,
    arguments: bool,
    implicit_iterator: bool,
    raw_json: bool,
}

// A fallibly allocated, single header keeps the common arena entry as
// small as its flat-text representation on every supported target.
pub(super) struct Object(Vec<Header>, pub(super) Option<crate::private::Link>);
impl Object {
    pub fn bytes(&self) -> usize {
        size_of::<Header>() + self.0[0].fields.bytes()
    }
    pub fn edge(&self, owner: u32, index: usize) -> Option<Option<Handle>> {
        if index == 0 {
            match self.0[0].identity {
                Identity::Text(id) => {
                    return Some(id);
                }
                Identity::Iterating(index, generation, _) => {
                    return Some(Some(Handle {
                        owner,
                        index,
                        generation,
                    }));
                }
                Identity::Symbol(id) => return Some(Some(id.into())),
                Identity::RegExpIterator(h)
                | Identity::Promise(h)
                | Identity::Collection(h)
                | Identity::Memory(h)
                | Identity::RegExpDynamic(h)
                | Identity::Proxy(h, _)
                | Identity::NamedBuiltin(h, _)
                | Identity::Captured(h, _)
                | Identity::Revoker(h, _)
                | Identity::Integer(_, h)
                | Identity::Enumeration(h)
                | Identity::AsyncGenerator(h)
                | Identity::Generator(h) => {
                    return Some(Some(h));
                }
                _ => {}
            }
            return Some(match self.0[0].identity.call() {
                CallTarget::Guest(function) => function.environment,
                CallTarget::Bound(data) => Some(data),
                _ => None,
            });
        }
        if index == 1 {
            return Some(match self.0[0].parent {
                Prototype::Link(h) => Some(h),
                _ => None,
            });
        }
        let fields = &self.0[0].fields;
        let i = (index - 2) / 2;
        let Some(data) = fields.data_at(i) else {
            // Accessor pairs may use both value edges. Trace key identities
            // separately, after the physical fields, with one edge per key.
            let mut key_index = (index - 2) - 2 * fields.physical_count();
            if let Some(link) = self.1 {
                if key_index == 0 {
                    return Some(Some(link.handle(owner)));
                }
                key_index -= 1;
            }
            return fields
                .symbol_at(key_index)
                .map(|(id, _)| Some(Handle::from(crate::Symbol(id))));
        };
        Some(match data.value {
            Member::Accessor { get, set } => {
                if index & 1 == 0 {
                    get
                } else {
                    set
                }
            }
            Member::Mapped { environment, .. } if index & 1 == 0 => Some(environment),
            Member::Value(v) if index & 1 == 0 => super::environment::root(Some(v)),
            _ => None,
        })
    }
}

impl Heap {
    pub fn object(&mut self) -> Result<Handle, StorageError> {
        self.allocate_object(Properties::default())
    }
    /// An intrinsic namespace remains an ordinary object. Its default tag
    /// follows the original identity even after the global is reassigned.
    pub fn namespace(&mut self, kind: Namespace) -> Result<Handle, StorageError> {
        let h = self.object()?;
        self.header_mut(h)?.identity = Identity::Namespace(kind);
        Ok(h)
    }

    pub fn regexp_literal(&mut self, index: u16, key: Vec<u16>) -> Result<Handle, StorageError> {
        let h = self.object()?;
        if let Some(r) = self.realm() {
            let Some(Data {
                value: Value::Object(proto),
                ..
            }) = self.own(r.registry, &[82, 101, 103, 69, 120, 112])?
            else {
                return Err(StorageError::Kind);
            };
            self.set_prototype(h, Prototype::Link(proto))?;
        }
        self.header_mut(h)?.identity = Identity::RegExpLiteral(index);
        self.define_initial(
            h,
            key,
            Data {
                value: Value::Number(0.0),
                attributes: crate::Attributes {
                    writable: true,
                    configurable: false,
                    enumerable: false,
                },
            },
        )?;
        Ok(h)
    }
    pub fn regexp_dynamic(&mut self, raw: Handle, key: Vec<u16>) -> Result<Handle, StorageError> {
        self.get(raw).ok_or(StorageError::InvalidHandle)?;
        let h = self.regexp_literal(0, key)?;
        self.header_mut(h)?.identity = Identity::RegExpDynamic(raw);
        Ok(h)
    }
    pub fn regexp_source(&self, h: Handle) -> Result<Option<PayloadKey>, StorageError> {
        Ok(match self.header(h)?.identity {
            Identity::RegExpLiteral(index) => Some(PayloadKey::Literal(index)),
            Identity::RegExpDynamic(raw) => Some(PayloadKey::Dynamic(raw)),
            _ => None,
        })
    }
    pub fn namespace_kind(&self, h: Handle) -> Result<Option<Namespace>, StorageError> {
        Ok(match self.header(h)?.identity {
            Identity::Namespace(kind) => Some(kind),
            _ => None,
        })
    }

    /// The source remains a traced, immutable data field. Only this
    /// constructor can attach the brand. Validation belongs to the library.
    pub fn raw_json_object(&mut self, source: PayloadKey) -> Result<Handle, StorageError> {
        let h = self.object()?;
        self.set_prototype(h, Prototype::Null)?;
        let mut key = self.buffer(7)?;
        key.extend(b"rawJSON".map(u16::from));
        let data = Data {
            value: Value::String(source),
            attributes: crate::Attributes {
                enumerable: true,
                writable: false,
                configurable: false,
            },
        };
        if !self.define(h, key, data, |_, _| false)? {
            return Err(StorageError::Kind);
        }
        self.prevent_extensions(h)?;
        self.header_mut(h)?.raw_json = true;
        Ok(h)
    }
    pub fn raw_json(&self, h: Handle) -> Result<Option<PropertyValue>, StorageError> {
        if !self.header(h)?.raw_json {
            return Ok(None);
        }
        Ok(Some(
            self.own(h, &b"rawJSON".map(u16::from))?
                .ok_or(StorageError::Kind)?
                .value,
        ))
    }
    pub fn arguments_object(&mut self) -> Result<Handle, StorageError> {
        let h = self.object()?;
        self.header_mut(h)?.arguments = true;
        self.header_mut(h)?.implicit_iterator = true;
        Ok(h)
    }
    pub fn is_arguments(&self, h: Handle) -> Result<bool, StorageError> {
        Ok(self.header(h)?.arguments)
    }
    pub fn index_count(&self, h: Handle) -> Result<usize, StorageError> {
        self.header(h)?
            .fields
            .length_position()
            .ok_or(StorageError::Kind)
    }
    pub fn array(&mut self) -> Result<Handle, StorageError> {
        self.allocate_object(Properties::array())
    }
    pub fn length(&self, h: Handle) -> Result<Option<Data<u32>>, StorageError> {
        Ok(self.header(h)?.fields.length())
    }
    pub fn resize_step(
        &mut self,
        h: Handle,
        target: u32,
        writable: bool,
    ) -> Result<Resize, StorageError> {
        let fields = &mut self.header_mut(h)?.fields;
        let before = fields.bytes();
        let result = fields.resize_step(target, writable);
        let delta = before - fields.bytes();
        self.reclaim_fields(delta);
        Ok(result)
    }
    fn allocate_object(&mut self, fields: Properties<Member>) -> Result<Handle, StorageError> {
        if self.available() < size_of::<Header>() + size_of::<Entry>() {
            return Err(StorageError::Limit);
        }
        self.reservation()?;
        let mut cells = Vec::new();
        cells
            .try_reserve_exact(1)
            .map_err(|_| StorageError::Allocation)?;
        cells.push(Header {
            identity: Identity::Ordinary,
            error: None,
            parent: Prototype::Intrinsic,
            fields,
            has_getters: false,
            has_mappings: false,
            module_namespace: false,
            arguments: false,
            implicit_iterator: false,
            raw_json: false,
        });
        self.publish(Payload::Object(Object(cells, None)), false)
    }
    #[inline]
    fn header(&self, h: Handle) -> Result<&Header, StorageError> {
        match self.lookup(h) {
            Some(Payload::Object(o)) => Ok(&o.0[0]),
            Some(_) => Err(StorageError::Kind),
            None => Err(StorageError::InvalidHandle),
        }
    }
    #[inline]
    fn header_mut(&mut self, h: Handle) -> Result<&mut Header, StorageError> {
        let i = self.check(h)?;
        match self.entries[i].payload.as_mut() {
            Some(Payload::Object(o)) => Ok(&mut o.0[0]),
            _ => Err(StorageError::Kind),
        }
    }
    pub fn realm(&self) -> Option<Realm> {
        self.realm
    }
    pub fn install_realm(&mut self, realm: Realm) -> Result<(), StorageError> {
        if self.realm.is_some()
            || self.length(realm.object)?.is_some()
            || self.length(realm.array)?.is_none()
            || self.prototype(realm.object)? != Prototype::Null
            || self.prototype(realm.registry)? != Prototype::Null
            || realm.bindings == realm.registry
            || realm.object == realm.registry
            || self.prototype(realm.bindings)? != Prototype::Null
            || self.prototype(realm.array)? != Prototype::Link(realm.object)
            || self.prototype(realm.string)? != Prototype::Link(realm.object)
            || self.prototype(realm.function)? != Prototype::Link(realm.object)
            || !self.is_callable(realm.function)?
            || !self.is_callable(realm.function_constructor)?
            || !self.is_callable(realm.thrower)?
            || self.length(realm.string)?.is_some()
            || realm.object == realm.bindings
        {
            return Err(StorageError::Kind);
        }
        self.realm = Some(realm);
        Ok(())
    }
    pub fn prototype(&self, h: Handle) -> Result<Prototype, StorageError> {
        let header = self.header(h)?;
        Ok(match (header.parent, self.realm) {
            (Prototype::Intrinsic, Some(r)) => {
                Prototype::Link(if header.fields.length().is_some() {
                    r.array
                } else if header.identity.call() != CallTarget::Absent {
                    r.function
                } else {
                    r.object
                })
            }
            (parent, _) => parent,
        })
    }
    pub fn set_prototype(&mut self, h: Handle, next: Prototype) -> Result<bool, StorageError> {
        let current = self.header(h)?;
        if self.prototype(h)? == next {
            return Ok(true);
        }
        if next == Prototype::Intrinsic
            || self.realm.is_some_and(|r| r.object == h)
            || !current.fields.extensible()
        {
            return Ok(false);
        }
        let mut cursor = next;
        let mut left = self.objects;
        while let Prototype::Link(p) = cursor {
            if p == h {
                return Ok(false);
            }
            left = left.checked_sub(1).ok_or(StorageError::Work)?;
            cursor = self.prototype(p)?;
        }
        self.header_mut(h)?.parent = next;
        Ok(true)
    }
    pub fn extensible(&self, h: Handle) -> Result<bool, StorageError> {
        Ok(self.header(h)?.fields.extensible())
    }
    pub fn prevent_extensions(&mut self, h: Handle) -> Result<(), StorageError> {
        self.prepare_arguments(h)?;
        self.header_mut(h)?.fields.prevent_extensions();
        Ok(())
    }
    pub fn own(&self, h: Handle, key: &[u16]) -> Result<Option<Data<PropertyValue>>, StorageError> {
        match self.member(h, key)? {
            None => Ok(None),
            Some(Data {
                value: Member::Value(value),
                attributes,
            }) => Ok(Some(Data { value, attributes })),
            _ => Err(StorageError::Kind),
        }
    }
    /// Install a method slot without allocating a function object or label.
    /// It contributes to own-property order and storage immediately.
    pub fn defer_builtin(
        &mut self,
        h: Handle,
        key: Vec<u16>,
        code: core::num::NonZeroU16,
        arity: u8,
    ) -> Result<(), StorageError> {
        let attrs = crate::Attributes {
            writable: true,
            enumerable: false,
            configurable: true,
        };
        let d = Data {
            value: Member::Deferred { code, arity },
            attributes: attrs,
        };
        if !self.install(h, key, d, |_, _| false)? {
            return Err(StorageError::Kind);
        }
        Ok(())
    }

    /// Share the original function across independently mutable owners.
    /// Do not allocate or root it during construction of either owner.
    pub fn shared_builtin(
        &mut self,
        key: &[u16],
        code: core::num::NonZeroU16,
        arity: u8,
    ) -> Result<Handle, StorageError> {
        let registry = self.realm().ok_or(StorageError::Kind)?.registry;
        if let Some(d) = self.own(registry, key)? {
            let Value::Object(h) = d.value else {
                return Err(StorageError::Kind);
            };
            return Ok(h);
        }
        let mut label = self.buffer(key.len())?;
        label.extend_from_slice(key);
        let h = self.named_builtin(code, label, arity)?;
        let mut k = self.buffer(key.len())?;
        k.extend_from_slice(key);
        self.define_initial(registry, k, Data::ordinary(Value::Object(h)))?;
        Ok(h)
    }

    /// Resolve a method only when an actual value is required. All allocation
    /// precedes publication so a retry sees either the slot or the whole value.
    pub fn observed_member(
        &mut self,
        h: Handle,
        key: &[u16],
    ) -> Result<Option<Data<Member>>, StorageError> {
        let data = self.member(h, key)?;
        let Some(Data {
            value: Member::Deferred { code, arity },
            attributes,
        }) = data
        else {
            return Ok(data);
        };
        // Retain shared originals in the private registry. Replacing a
        // public slot must not affect a later lookup on another prototype.
        let fun = if self.realm().is_some()
            && (key == b"parseInt".map(u16::from) || key == b"parseFloat".map(u16::from))
        {
            self.shared_builtin(key, code, arity)?
        } else if let Some(r) = self.realm()
            && h != r.registry
            && ((h == r.array && key == b"values".map(u16::from))
                || (key == b"toString".map(u16::from)
                    && (h == r.array || self.namespace_kind(h)? == Some(Namespace::TypedArray))))
        {
            let Some(Data {
                value: Member::Value(Value::Object(fun)),
                ..
            }) = self.observed_member(r.registry, key)?
            else {
                return Err(StorageError::Kind);
            };
            fun
        } else {
            let mut label = self.buffer(key.len())?;
            label.extend_from_slice(key);
            self.named_builtin(code, label, arity)?
        };
        let mut k = self.buffer(key.len())?;
        k.extend_from_slice(key);
        let value = Member::Value(Value::Object(fun));
        let next = Data { value, attributes };
        if !self.install(h, k, next, |_, _| false)? {
            return Err(StorageError::Kind);
        }
        Ok(Some(next))
    }

    /// Try to replace an existing writable own data value. A miss leaves the
    /// receiver intact for the full descriptor and prototype algorithm.
    pub fn replace_data(
        &mut self,
        h: Handle,
        key: &[u16],
        value: PropertyValue,
    ) -> Result<bool, StorageError> {
        self.validate_member(value)?;
        let head = self.header_mut(h)?;
        Ok(Self::replace_value(head.fields.writable(key), value))
    }
    /// Revalidate the receiver, literal spelling, descriptor and value.
    #[inline]
    pub fn replace_hint(
        &mut self,
        h: Handle,
        key: &[u16],
        value: PropertyValue,
        hint: &mut u8,
    ) -> Result<bool, StorageError> {
        if !matches!(
            value,
            Value::Number(_) | Value::Boolean(_) | Value::Undefined | Value::Null
        ) {
            self.validate_member(value)?;
        }
        let head = self.header_mut(h)?;
        Ok(Self::replace_value(
            head.fields.writable_hinted(key, hint),
            value,
        ))
    }
    pub fn replace_index(
        &mut self,
        h: Handle,
        index: u32,
        value: PropertyValue,
    ) -> Result<bool, StorageError> {
        self.validate_member(value)?;
        let head = self.header_mut(h)?;
        Ok(Self::replace_value(
            head.fields.writable_index(index),
            value,
        ))
    }
    #[inline]
    fn replace_value(field: Option<&mut Member>, value: PropertyValue) -> bool {
        if let Some(Member::Value(old)) = field {
            *old = value;
            true
        } else {
            false
        }
    }

    /// Get by canonical integer key. A typed array answers even when the
    /// element is absent, since the index must not reach the prototype.
    /// Other misses need the ordinary descriptor and proxy protocol.
    #[inline]
    pub fn load_index(&self, h: Handle, index: u32) -> Result<Option<PropertyValue>, StorageError> {
        let head = self.header(h)?;
        if let Identity::Memory(id) = head.identity
            && let Some(value) = self.read_memory_index(id, index)?
        {
            return Ok(Some(value));
        }
        Ok(Self::own_value(head.fields.indexed(index)))
    }

    /// A stored own element may be read without allocating its decimal
    /// spelling. Exotic, inherited and mapped elements use ordinary lookup.
    #[inline]
    pub fn direct_index(
        &self,
        h: Handle,
        index: u32,
    ) -> Result<Option<PropertyValue>, StorageError> {
        Ok(Self::own_value(self.header(h)?.fields.indexed(index)))
    }
    #[inline]
    /// A side-effect-free candidate for an object-environment read.
    /// Reject exotic objects and chains where @@unscopables may be observable.
    pub fn scope_candidate(
        &self,
        h: Handle,
        key: &[u16],
    ) -> Result<Option<PropertyValue>, StorageError> {
        let object = self.header(h)?;
        if !matches!(object.identity, Identity::Ordinary)
            || object.module_namespace
            || object.arguments
            || object.fields.length().is_some()
            || object.fields.symbol_at(0).is_some()
        {
            return Ok(None);
        }
        match self.prototype(h)? {
            Prototype::Null | Prototype::Intrinsic => {}
            Prototype::Link(parent) if self.realm().is_some_and(|r| r.object == parent) => {
                if self.header(parent)?.fields.symbol_at(0).is_some()
                    || !matches!(self.prototype(parent)?, Prototype::Null)
                {
                    return Ok(None);
                }
            }
            _ => return Ok(None),
        }
        Ok(Self::own_value(object.fields.get(key)))
    }
    fn own_value(data: Option<&Data<Member>>) -> Option<PropertyValue> {
        match data {
            Some(Data {
                value: Member::Value(v),
                ..
            }) => Some(*v),
            _ => None,
        }
    }
    /// Probe direct data for a verified literal read. A miss must go through
    /// ordinary lookup, including virtual indices and mapped arguments.
    #[inline]
    pub fn direct_value(
        &self,
        h: Handle,
        key: &[u16],
    ) -> Result<Option<PropertyValue>, StorageError> {
        let fields = &self.header(h)?.fields;
        if key == LENGTH {
            if let Some(length) = fields.length() {
                return Ok(Some(Value::Number(length.value.into())));
            }
        }
        Ok(Self::own_value(fields.get(key)))
    }

    /// The hint carries no object, prototype, or descriptor identity.
    #[inline]
    pub fn load_hint(
        &self,
        h: Handle,
        key: &[u16],
        hint: &mut u8,
    ) -> Result<Option<PropertyValue>, StorageError> {
        let fields = &self.header(h)?.fields;
        if key == LENGTH {
            if let Some(length) = fields.length() {
                return Ok(Some(Value::Number(length.value.into())));
            }
        }
        Ok(Self::own_value(fields.hinted(key, hint)))
    }

    /// Find the next present array index without reading any property value.
    /// String indices are implicit. Callers must check prototypes separately.
    pub fn next_own_index(&self, h: Handle, first: u32) -> Result<Option<u32>, StorageError> {
        let header = self.header(h)?;
        if let Identity::Text(Some(id)) = header.identity {
            if (first as usize) < self.get(id).ok_or(StorageError::InvalidHandle)?.len() {
                return Ok(Some(first));
            }
        }
        if matches!(header.identity, Identity::Memory(_))
            && self.indexed_length(h)?.is_some_and(|len| first < len)
        {
            return Ok(Some(first));
        }
        Ok(header.fields.next_index(first))
    }

    /// Search the virtual prefix and the ordinary numeric fields. Do not
    /// materialize a value or invoke a getter during the index search.
    pub fn previous_own_index(&self, h: Handle, before: u32) -> Result<Option<u32>, StorageError> {
        let header = self.header(h)?;
        let prefix = match header.identity {
            Identity::Text(Some(id)) => {
                u32::try_from(self.get(id).ok_or(StorageError::InvalidHandle)?.len())
                    .unwrap_or(u32::MAX)
            }
            Identity::Memory(_) => self.indexed_length(h)?.unwrap_or(0),
            _ => 0,
        };
        let last = before.min(prefix).checked_sub(1);
        Ok(header.fields.previous_index(before).max(last))
    }

    /// Inspect metadata without forcing a deferred method. Value readers
    /// use observed_member instead.
    pub fn member(&self, h: Handle, key: &[u16]) -> Result<Option<Data<Member>>, StorageError> {
        let head = self.header(h)?;
        if matches!(head.identity, Identity::Memory(_)) {
            match self.numeric_key(h, key)? {
                NumericKey::Ordinary => {}
                NumericKey::Invalid => return Ok(None),
                NumericKey::Element(i) => {
                    return Ok(self
                        .indexed_value(h, i)?
                        .map(|v| Data::ordinary(Member::Value(v))));
                }
            }
        }
        if let Some(ch) = self.character_at(head, key) {
            return Ok(Some(ch));
        }
        let fields = &head.fields;
        if key == LENGTH {
            if let Some(d) = fields.length() {
                return Ok(Some(length_descriptor(d)));
            }
        }
        fields.get(key).map(|v| self.resolve(*v)).transpose()
    }
    fn resolve(&self, mut data: Data<Member>) -> Result<Data<Member>, StorageError> {
        if let Member::Mapped { environment, index } = data.value {
            data.value = Member::Value(
                self.cell(environment, 0, index)?
                    .ok_or(StorageError::UninitializedBinding)?,
            );
        }
        Ok(data)
    }
    pub fn restrict_callee(&mut self, h: Handle, key: Vec<u16>) -> Result<bool, StorageError> {
        self.restrict(h, key, false)
    }
    /// An intrinsic getter and setter that both throw TypeError.
    pub fn restrict(
        &mut self,
        h: Handle,
        key: Vec<u16>,
        configurable: bool,
    ) -> Result<bool, StorageError> {
        self.install(
            h,
            key,
            Data {
                value: Member::Restricted,
                attributes: crate::Attributes {
                    writable: false,
                    enumerable: false,
                    configurable,
                },
            },
            |_, _| false,
        )
    }
    /// Separate linked source names from metadata, symbols and host data.
    pub fn source_module_key(&self, specifier: &[u16]) -> Result<Vec<u16>, StorageError> {
        let mut key = self.buffer(specifier.len().checked_add(2).ok_or(StorageError::Limit)?)?;
        key.extend([0, 2]);
        key.extend_from_slice(specifier);
        Ok(key)
    }
    pub fn is_module_namespace(&self, h: Handle) -> Result<bool, StorageError> {
        Ok(self.header(h)?.module_namespace)
    }
    pub fn namespace_has(&self, h: Handle, key: &[u16]) -> Result<Option<bool>, StorageError> {
        let head = self.header(h)?;
        Ok(head
            .module_namespace
            .then(|| head.fields.get(key).is_some()))
    }
    pub fn namespace_key(&self, h: Handle, i: usize) -> Result<Option<&[u16]>, StorageError> {
        let head = self.header(h)?;
        Ok(if head.module_namespace {
            head.fields.field(i).map(|(k, _)| k)
        } else {
            None
        })
    }
    pub fn module_namespace(&mut self) -> Result<Handle, StorageError> {
        let h = self.object()?;
        let head = self.header_mut(h)?;
        head.fields = Properties::lexical();
        head.module_namespace = true;
        head.parent = Prototype::Null;
        Ok(h)
    }
    pub fn bind_import(
        &mut self,
        dest: Handle,
        slot: u8,
        namespace: Handle,
        name: &[u16],
    ) -> Result<bool, StorageError> {
        let head = self.header(namespace)?;
        if !head.module_namespace || head.fields.extensible() {
            return Ok(false);
        }
        let Some(Member::Mapped { environment, index }) = head.fields.get(name).map(|d| d.value)
        else {
            return Ok(false);
        };
        self.alias_import(dest, slot, environment, index)?;
        Ok(true)
    }

    pub fn bind_export(
        &mut self,
        h: Handle,
        key: Vec<u16>,
        environment: Handle,
        index: u8,
    ) -> Result<(), StorageError> {
        let head = self.header(h)?;
        if !head.module_namespace || !head.fields.extensible() || head.fields.get(&key).is_some() {
            return Err(StorageError::Kind);
        }
        self.cell(environment, 0, index)?;
        if !self.install(
            h,
            key,
            Data {
                value: Member::Mapped { environment, index },
                attributes: crate::Attributes {
                    writable: true,
                    enumerable: true,
                    configurable: false,
                },
            },
            |_, _| false,
        )? {
            return Err(StorageError::Kind);
        }
        self.header_mut(h)?.has_mappings = true;
        Ok(())
    }
    pub fn map_argument(
        &mut self,
        h: Handle,
        key: Vec<u16>,
        environment: Handle,
        index: u8,
    ) -> Result<(), StorageError> {
        let Some(field) = self.header(h)?.fields.get(&key) else {
            return Ok(());
        };
        if !matches!(field.value, Member::Value(_))
            || field.attributes != Data::ordinary(()).attributes
            || self.cell(environment, 0, index)?.is_none()
        {
            return Err(StorageError::Kind);
        }
        if !self.install(
            h,
            key,
            Data::ordinary(Member::Mapped { environment, index }),
            |_, _| false,
        )? {
            return Err(StorageError::Kind);
        }
        self.header_mut(h)?.has_mappings = true;
        Ok(())
    }
    pub fn has_getters(&self, h: Handle) -> Result<bool, StorageError> {
        Ok(self.header(h)?.has_getters)
    }
    /// Complete an own accessor definition. A non-configurable getter/setter
    /// pair can only be retained with the same identities and enumerability.
    pub fn define_accessor(
        &mut self,
        h: Handle,
        key: Vec<u16>,
        get: Option<Handle>,
        set: Option<Handle>,
        attributes: crate::Attributes,
    ) -> Result<bool, StorageError> {
        for method in [get, set].into_iter().flatten() {
            if !self.is_callable(method)? {
                return Err(StorageError::Kind);
            }
        }
        if attributes.writable {
            return Err(StorageError::Kind);
        }
        if let Some(old) = self.member(h, &key)? {
            if !old.attributes.configurable {
                return Ok(old.attributes == attributes
                    && (old.value == Member::Accessor { get, set }
                        || old.value == Member::Restricted
                            && self
                                .realm
                                .is_some_and(|r| get == Some(r.thrower) && set == get)));
            }
        }
        let ok = self.install(
            h,
            key,
            Data {
                value: Member::Accessor { get, set },
                attributes,
            },
            |_, _| false,
        )?;
        if ok && get.is_some() {
            self.header_mut(h)?.has_getters = true
        }
        Ok(ok)
    }
    /// Visit one key after preventing extensions. Sealing keeps writable
    /// mapped arguments linked. Freezing snapshots their current values.
    pub fn restrict_field(
        &mut self,
        h: Handle,
        cursor: usize,
        frozen: bool,
    ) -> Result<bool, StorageError> {
        if self.header(h)?.fields.extensible() {
            return Err(StorageError::Kind);
        }
        let Some((name, d)) = self.field(h, cursor)? else {
            return self.restrict_symbol(h, cursor, frozen);
        };
        if name == LENGTH {
            if let Some(n) = self.length(h)? {
                if frozen && self.resize_step(h, n.value, false)? != Resize::Complete(true) {
                    return Err(StorageError::Kind);
                }
                return Ok(true);
            }
        }
        if !d.attributes.configurable && (!frozen || !d.attributes.writable) {
            return Ok(true);
        }
        let mut key = Vec::new();
        key.try_reserve_exact(name.len())
            .map_err(|_| StorageError::Allocation)?;
        key.extend_from_slice(&name);
        let attrs = crate::Attributes {
            enumerable: d.attributes.enumerable,
            writable: !frozen && d.attributes.writable,
            configurable: false,
        };
        let current = if matches!(d.value, Member::Deferred { .. }) {
            self.observed_member(h, &key)?.ok_or(StorageError::Kind)?
        } else {
            d
        };
        let ok = match current.value {
            Member::Value(value) => self.define(
                h,
                key,
                Data {
                    value,
                    attributes: attrs,
                },
                |_, _| true,
            )?,
            Member::Accessor { get, set } => self.define_accessor(h, key, get, set, attrs)?,
            Member::Restricted => self.install(
                h,
                key,
                Data {
                    value: Member::Restricted,
                    attributes: attrs,
                },
                |_, _| false,
            )?,

            _ => return Err(StorageError::Kind),
        };
        if !ok {
            return Err(StorageError::Kind);
        }
        Ok(true)
    }
    pub fn accessor(
        &mut self,
        h: Handle,
        key: Vec<u16>,
        method: Handle,
        getter: bool,
    ) -> Result<bool, StorageError> {
        self.install_accessor(h, key, method, getter, true)
    }
    pub fn install_accessor(
        &mut self,
        h: Handle,
        key: Vec<u16>,
        method: Handle,
        getter: bool,
        enumerable: bool,
    ) -> Result<bool, StorageError> {
        if !self.is_callable(method)? {
            return Err(StorageError::Kind);
        }
        let (mut get, mut set) = match self.member(h, &key)? {
            Some(Data {
                value: Member::Accessor { get, set },
                ..
            }) => (get, set),
            _ => (None, None),
        };
        if getter {
            get = Some(method);
        } else {
            set = Some(method);
        }
        let defined = self.install(
            h,
            key,
            Data {
                value: Member::Accessor { get, set },
                attributes: crate::Attributes {
                    writable: false,
                    enumerable,
                    configurable: true,
                },
            },
            |_, _| false,
        )?;
        if getter && defined {
            self.header_mut(h)?.has_getters = true;
        }
        Ok(defined)
    }
    pub fn field(&self, h: Handle, index: usize) -> Result<Option<FieldView<'_>>, StorageError> {
        let head = self.header(h)?;
        let fields = &head.fields;
        let mut physical = index;
        if matches!(head.identity, Identity::Memory(_)) {
            if let Some(count) = self.indexed_length(h)? {
                if index < count as usize {
                    let value = self
                        .indexed_value(h, index as u32)?
                        .ok_or(StorageError::Kind)?;
                    return Ok(Some((
                        FieldName::index(index as u32),
                        Data::ordinary(Member::Value(value)),
                    )));
                }
                physical -= count as usize;
            }
        }
        if let Identity::Text(Some(id)) = head.identity {
            let len = self.get(id).ok_or(StorageError::InvalidHandle)?.len();
            if index < len {
                return Ok(Some((
                    FieldName::index(index as u32),
                    string::character(id, index as u32),
                )));
            }
            physical -= len;
        }
        if let Some(at) = fields.length_position() {
            if at == index {
                return Ok(Some((
                    FieldName::borrowed(LENGTH),
                    length_descriptor(fields.length().expect("array")),
                )));
            }
            physical -= usize::from(index > at);
        }
        fields
            .field(physical)
            .map(|(k, v)| Ok((FieldName::borrowed(k), self.resolve(*v)?)))
            .transpose()
    }
    pub fn keys(&self, h: Handle) -> Result<impl Iterator<Item = FieldName<'_>>, StorageError> {
        let head = self.header(h)?;
        let len = match head.identity {
            Identity::Text(Some(id)) => {
                self.get(id).ok_or(StorageError::InvalidHandle)?.len() as u32
            }
            Identity::Memory(_) => self.indexed_length(h)?.unwrap_or(0),
            _ => 0,
        };
        Ok((0..len)
            .map(FieldName::index)
            .chain(head.fields.keys().map(FieldName::borrowed)))
    }
    pub(super) fn validate_member(&self, v: PropertyValue) -> Result<(), StorageError> {
        match v {
            Value::Symbol(id) => {
                self.symbol_description(id)?;
            }
            Value::String(PayloadKey::Small(_))
            | Value::BigInt {
                words: PayloadKey::Small([0, 0]),
                ..
            } => return Err(StorageError::Kind),
            Value::String(PayloadKey::Unit(id, i)) => {
                self.get(id)
                    .and_then(|s| s.get(i as usize))
                    .ok_or(StorageError::InvalidHandle)?;
            }
            Value::BigInt {
                words: PayloadKey::Unit(..),
                ..
            } => return Err(StorageError::Kind),
            Value::String(PayloadKey::Dynamic(id)) => {
                self.get(id).ok_or(StorageError::InvalidHandle)?;
            }
            Value::BigInt {
                words: PayloadKey::Dynamic(id),
                ..
            } => {
                self.integer(id).ok_or(StorageError::InvalidHandle)?;
            }
            Value::Object(id) => {
                self.header(id)?;
            }
            _ => {}
        }
        Ok(())
    }
    /// Install a new data property on a fresh object. Never reinterpret a
    /// duplicate as a redefinition or write through a mapped parameter.
    pub fn define_initial(
        &mut self,
        h: Handle,
        key: Vec<u16>,
        data: Data<PropertyValue>,
    ) -> Result<(), StorageError> {
        self.validate_member(data.value)?;
        if self.header(h)?.fields.get(&key).is_some() {
            return Err(StorageError::Kind);
        }
        let field = Data {
            value: Member::Value(data.value),
            attributes: data.attributes,
        };
        if !self.install(h, key, field, |_, _| false)? {
            return Err(StorageError::Kind);
        }
        Ok(())
    }

    /// CreateDataProperty defines an own configurable field, bypassing
    /// prototype lookup. No non-configurable descriptor can accept it.
    pub fn create_data_property(
        &mut self,
        h: Handle,
        key: Vec<u16>,
        value: PropertyValue,
    ) -> Result<bool, StorageError> {
        self.define(h, key, Data::ordinary(value), |_, _| false)
    }

    /// The equality predicate is supplied by the owner of the literal pools.
    /// It is only queried on the immutable data descriptor path.
    pub fn define(
        &mut self,
        h: Handle,
        key: Vec<u16>,
        next: Data<PropertyValue>,
        same: impl FnOnce(&PropertyValue, &PropertyValue) -> bool,
    ) -> Result<bool, StorageError> {
        self.validate_member(next.value)?;
        let head = self.header(h)?;
        if head.module_namespace {
            return Ok(self.own(h, &key)?.is_some_and(|old| {
                old.attributes == next.attributes && same(&old.value, &next.value)
            }));
        }
        let mapped = if head.has_mappings {
            head.fields.get(&key).copied()
        } else {
            None
        };
        // A mapped own data property aliases the parameter until deleted,
        // converted to an accessor, or made non-writable.
        if let Some(Data {
            value: Member::Mapped { environment, index },
            attributes,
        }) = mapped
        {
            if next.attributes == attributes {
                return self.set_cell(environment, 0, index, next.value, false);
            }
            let value = if next.attributes.writable {
                Member::Mapped { environment, index }
            } else {
                Member::Value(next.value)
            };
            if !self.install(
                h,
                key,
                Data {
                    value,
                    attributes: next.attributes,
                },
                |_, _| false,
            )? {
                return Ok(false);
            }
            return self.set_cell(environment, 0, index, next.value, false);
        }
        self.install(
            h,
            key,
            Data {
                value: Member::Value(next.value),
                attributes: next.attributes,
            },
            |a, b| match (a, b) {
                (Member::Value(a), Member::Value(b)) => same(a, b),
                _ => false,
            },
        )
    }
    fn install(
        &mut self,
        h: Handle,
        key: Vec<u16>,
        next: Data<Member>,
        same: impl FnOnce(&Member, &Member) -> bool,
    ) -> Result<bool, StorageError> {
        let mut head = self.header(h)?;
        if matches!(head.identity, Identity::Memory(_)) {
            if let Some(done) = self.install_element(h, &key, &next)? {
                return Ok(done);
            }
            head = self.header(h)?;
        }
        if let Some(old) = self.character_at(head, &key) {
            return Ok(matches!(next.value, Member::Value(_))
                && old
                    .attributes
                    .allows(next.attributes, || same(&old.value, &next.value)));
        }
        let fields = &head.fields;
        // The virtual length cannot be overwritten by a data/accessor definition.
        // The owner must validate and convert a requested length before resize_step.
        if key == LENGTH && fields.length().is_some() {
            return Ok(false);
        }
        // header() validated this handle above. Nothing between that
        // check and the mutable borrow can retire or repurpose the slot.
        let (entry, reserve) = self.entry_with_budget(h.index as usize);
        let Some(Payload::Object(object)) = entry.payload.as_mut() else {
            return Err(StorageError::Kind);
        };
        let mut cost = 0;
        let done = object.0[0].fields.define_checked(key, next, same, |key| {
            cost = Properties::<Member>::field_cost(key).ok_or(StorageError::Limit)?;
            reserve(cost)
        })?;
        if done {
            self.charge(cost)
        }
        Ok(done)
    }
    pub fn delete(&mut self, h: Handle, key: &[u16]) -> Result<bool, StorageError> {
        let head = self.header(h)?;
        if matches!(head.identity, Identity::Memory(_)) {
            match self.numeric_key(h, key)? {
                NumericKey::Ordinary => {}
                NumericKey::Invalid => return Ok(true),
                NumericKey::Element(i) => return Ok(self.indexed_value(h, i)?.is_none()),
            }
        }
        if self.character_at(head, key).is_some() {
            return Ok(false);
        }
        let fields = &mut self.header_mut(h)?.fields;
        let before = fields.bytes();
        if !fields.delete(key) {
            return Ok(false);
        }
        let delta = before - fields.bytes();
        self.reclaim_fields(delta);
        Ok(true)
    }
    fn reclaim_fields(&mut self, delta: usize) {
        self.stats.live_bytes -= delta;
        self.stats.reclaimed_bytes = self.stats.reclaimed_bytes.saturating_add(delta as u64);
    }
}
fn length_descriptor(d: Data<u32>) -> Data<Member> {
    Data {
        value: Member::Value(Value::Number(d.value.into())),
        attributes: d.attributes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    #[test]
    fn mapping_follows_the_field_until_deletion() {
        let mut heap = Heap::new(8192);
        let env = heap.environment(None, 1).unwrap();
        assert!(heap.set_cell(env, 0, 0, Value::Number(1.), true).unwrap());
        let h = heap.object().unwrap();
        let key = b"0".map(u16::from);
        assert!(
            heap.create_data_property(h, key.to_vec(), Value::Null)
                .unwrap()
        );
        heap.map_argument(h, key.to_vec(), env, 0).unwrap();
        assert_eq!(heap.direct_index(h, 0).unwrap(), None);
        assert!(!heap.replace_data(h, &key, Value::Undefined).unwrap());
        assert!(!heap.replace_index(h, 0, Value::Undefined).unwrap());
        assert_eq!(heap.cell(env, 0, 0).unwrap(), Some(Value::Number(1.)));
        assert_eq!(heap.direct_value(h, &key).unwrap(), None);
        assert!(
            heap.create_data_property(h, key.to_vec(), Value::Number(42.))
                .unwrap()
        );
        assert_eq!(heap.cell(env, 0, 0).unwrap(), Some(Value::Number(42.)));
        assert!(heap.delete(h, &key).unwrap());
        assert!(
            heap.create_data_property(h, key.to_vec(), Value::Null)
                .unwrap()
        );
        assert_eq!(heap.direct_value(h, &key).unwrap(), Some(Value::Null));
        assert_eq!(heap.cell(env, 0, 0).unwrap(), Some(Value::Number(42.)));
    }

    #[test]
    fn in_place_writes_retain_flags_validate_edges_and_leave_misses_alone() {
        let mut heap = Heap::new(8192);
        let mut other = Heap::new(8192);
        let owner = heap.array().unwrap();
        let key = b"2".map(u16::from);
        let mut attributes = crate::Attributes::FROZEN;
        attributes.writable = true;
        let input = Data {
            value: Value::Null,
            attributes,
        };
        heap.define_initial(owner, key.to_vec(), input).unwrap();
        let child = heap.object().unwrap();
        let live = heap.used();
        heap.limit = live;
        assert!(
            heap.replace_data(owner, &key, Value::Object(other.object().unwrap()))
                .is_err()
        );
        assert_eq!(heap.own(owner, &key).unwrap(), Some(input));
        assert!(!heap.replace_index(owner, 0, Value::Null).unwrap());
        assert!(heap.replace_index(owner, 2, Value::Object(child)).unwrap());
        assert_eq!(heap.used(), live);
        assert_eq!(heap.collect(&[owner]).unwrap().live_entries, 2);
        assert_eq!(
            heap.own(owner, &key).unwrap().unwrap().attributes,
            attributes
        );
        assert!(heap.replace_data(owner, &key, Value::Null).unwrap());
        assert_eq!(heap.collect(&[owner]).unwrap().live_entries, 1);
        attributes.writable = false;
        assert!(
            heap.define(
                owner,
                key.to_vec(),
                Data {
                    value: Value::Null,
                    attributes
                },
                |_, _| true
            )
            .unwrap()
        );
        assert!(!heap.replace_index(owner, 2, Value::Undefined).unwrap());
        assert_eq!(heap.direct_index(owner, 2).unwrap(), Some(Value::Null));
    }

    #[test]
    fn direct_reads_and_field_budget_preserve_descriptors() {
        let mut heap = Heap::new(1 << 16);
        let owner = heap.array().unwrap();
        let key = b"3".map(u16::from);
        let value = Value::Number(42.);
        let initial = heap.used();
        let budget = initial + Properties::<Member>::field_cost(&key).unwrap();
        heap.limit = budget - 1;
        assert_eq!(
            heap.create_data_property(owner, key.to_vec(), value),
            Err(StorageError::Limit)
        );
        assert_eq!(heap.used(), initial);
        assert_eq!(heap.direct_value(owner, &key).unwrap(), None);
        assert_eq!(
            heap.direct_value(owner, LENGTH).unwrap(),
            Some(Value::Number(0.))
        );
        heap.limit = budget;
        assert!(
            heap.create_data_property(owner, key.to_vec(), value)
                .unwrap()
        );
        assert_eq!(heap.used(), budget);
        assert_eq!(
            heap.direct_value(owner, LENGTH).unwrap(),
            Some(Value::Number(4.))
        );
        assert_eq!(heap.direct_value(owner, &key).unwrap(), Some(value));
        heap.fail_at = Some(0);
        assert!(
            heap.create_data_property(owner, key.to_vec(), Value::Null)
                .unwrap()
        );
        assert_eq!(heap.direct_value(owner, &key).unwrap(), Some(Value::Null));
        assert!(heap.delete(owner, &key).unwrap());
        assert_eq!(heap.used(), initial);
        assert_eq!(
            heap.create_data_property(owner, key.to_vec(), value),
            Err(StorageError::Allocation)
        );
        assert_eq!(heap.member(owner, &key).unwrap(), None);
        assert_eq!(heap.used(), initial);
    }

    #[test]
    fn lazy_method_is_atomic_and_traced_after_publication() {
        const CODE: core::num::NonZeroU16 = core::num::NonZeroU16::new(5).unwrap();
        const TABLE: MethodTable =
            MethodTable::checked(&[(&[109, 101, 116, 104, 111, 100], (CODE, 2))]).unwrap();
        for fixed in [false, true] {
            let mut failures = 0;
            for stop in 0..12 {
                let mut heap = Heap::new(1 << 16);
                let owner = heap.object().unwrap();
                let key = b"method".map(u16::from);
                if fixed {
                    heap.defer_methods(owner, &TABLE).unwrap();
                } else {
                    heap.defer_builtin(owner, key.to_vec(), CODE, 2).unwrap();
                }
                assert_eq!(heap.direct_value(owner, &key).unwrap(), None);
                let original = heap.member(owner, &key).unwrap();
                let bytes = heap.used();
                assert!(matches!(
                    original,
                    Some(Data {
                        value: Member::Deferred { .. },
                        ..
                    })
                ));
                heap.fail_at = Some(stop);
                let result = heap.observed_member(owner, &key);
                heap.fail_at = None;
                if result == Err(StorageError::Allocation) {
                    failures += 1;
                    assert_eq!(heap.member(owner, &key).unwrap(), original);
                    heap.collect(&[owner]).unwrap();
                    assert_eq!(heap.used(), bytes);
                } else {
                    result.unwrap();
                }
                let d = heap.observed_member(owner, &key).unwrap().unwrap();
                let Member::Value(Value::Object(f)) = d.value else {
                    panic!()
                };
                assert_eq!(
                    heap.direct_value(owner, &key).unwrap(),
                    Some(Value::Object(f))
                );
                assert_eq!(heap.native(f).unwrap(), Some(CODE));
                assert_eq!(
                    heap.own(f, &b"length".map(u16::from))
                        .unwrap()
                        .unwrap()
                        .value,
                    Value::Number(2.)
                );
                let Value::String(PayloadKey::Dynamic(label)) =
                    heap.own(f, &b"name".map(u16::from)).unwrap().unwrap().value
                else {
                    panic!()
                };
                assert_eq!(heap.collect(&[owner]).unwrap().live_entries, 3);
                assert_eq!(heap.get(label), Some(key.as_slice()));
                let charged = heap.used();
                assert_eq!(heap.observed_member(owner, &key).unwrap(), Some(d));
                assert_eq!(heap.used(), charged);
                assert!(heap.delete(owner, &key).unwrap());
                assert_eq!(heap.observed_member(owner, &key).unwrap(), None);
                assert_eq!(heap.collect(&[owner]).unwrap().live_entries, 1);
            }
            assert!(failures >= 4);
        }
    }

    #[test]
    fn ordinary_creation_checks_virtual_keys_and_keeps_replacement_atomic() {
        let mut heap = Heap::new(4096);
        let object = heap.object().unwrap();
        let array = heap.array().unwrap();
        let text = heap.insert(vec![97]).unwrap();
        let wrapper = heap.string_object(Some(text), object).unwrap();
        let x = b"x".map(u16::from);
        assert!(
            heap.create_data_property(object, x.to_vec(), Value::Number(1.))
                .unwrap()
        );
        let before = heap.used();
        heap.limit = before;
        assert!(
            !heap
                .create_data_property(wrapper, vec![48], Value::Null)
                .unwrap()
        );
        assert!(
            !heap
                .create_data_property(array, LENGTH.to_vec(), Value::Null)
                .unwrap()
        );
        assert!(
            heap.create_data_property(object, x.to_vec(), Value::Number(42.))
                .unwrap()
        );
        assert_eq!(
            heap.create_data_property(object, vec![49], Value::Null),
            Err(StorageError::Limit)
        );
        assert_eq!(heap.direct_value(object, &x), Ok(Some(Value::Number(42.))));
        assert_eq!(heap.used(), before);
        assert_eq!(heap.keys(object).unwrap().count(), 1);
        assert_eq!(heap.collect(&[]).unwrap().live_bytes, 0);
    }

    #[test]
    fn array_sparse_charges_edges_and_failure() {
        let mut heap = Heap::new(4096);
        let a = heap.array().unwrap();
        let text = heap.insert(vec![0xd800]).unwrap();
        let before = heap.used();
        let key = || "4294967294".encode_utf16().collect();
        let data = Data::ordinary(Value::String(PayloadKey::Dynamic(text)));
        heap.limit = before;
        assert_eq!(
            heap.define(a, key(), data, |_, _| false),
            Err(StorageError::Limit)
        );
        assert_eq!(heap.length(a).unwrap().unwrap().value, 0);
        heap.limit = 4096;
        assert!(heap.define(a, key(), data, |_, _| false).unwrap());
        assert_eq!(heap.length(a).unwrap().unwrap().value, u32::MAX);
        assert_eq!(heap.field(a, 1).unwrap().unwrap().0, LENGTH);
        assert!(!heap.delete(a, LENGTH).unwrap());
        assert_eq!(heap.collect(&[a]).unwrap().live_entries, 2);
        assert_eq!(heap.resize_step(a, 0, true), Ok(Resize::More));
        assert_eq!(heap.used(), before);
        assert_eq!(heap.collect(&[a]).unwrap().live_entries, 1);
        assert!(heap.get(text).is_none());
        assert_eq!(heap.resize_step(a, 0, true), Ok(Resize::Complete(true)));
        assert_eq!(heap.field(a, 0).unwrap().unwrap().0, LENGTH);
        assert_eq!(heap.keys(a).unwrap().count(), 1);
        assert_eq!(heap.collect(&[]).unwrap().live_bytes, 0);
    }
    #[test]
    fn aliases_cycles_prototype_and_budget() {
        let mut heap = Heap::new(1 << 16);
        let first = heap.object().unwrap();
        let second = heap.object().unwrap();
        assert!(heap.set_prototype(first, Prototype::Link(second)).unwrap());
        assert!(!heap.set_prototype(second, Prototype::Link(first)).unwrap());
        let text = heap.insert(vec![0xd800, 65]).unwrap();
        let integer = heap.insert_integer(vec![1, 2]).unwrap();
        for (i, v) in [
            Value::Null,
            Value::Object(first),
            Value::String(PayloadKey::Dynamic(text)),
            Value::BigInt {
                negative: false,
                words: PayloadKey::Dynamic(integer),
            },
        ]
        .into_iter()
        .enumerate()
        {
            assert!(
                heap.define(second, vec![i as u16], Data::ordinary(v), |_, _| false)
                    .unwrap()
            );
        }
        assert!(heap.take_overwritten(text).is_none());
        let bytes = heap.used();
        assert_eq!(
            heap.collect_with_work(&[first], 23),
            Err(StorageError::Work)
        );
        assert_eq!(heap.collect(&[first]).unwrap().live_entries, 4);
        assert_eq!(heap.get(text), Some([0xd800, 65].as_slice()));
        assert_eq!(heap.integer(integer), Some([1, 2].as_slice()));
        assert!(heap.delete(second, &[2]).unwrap());
        assert!(heap.used() < bytes);
        assert_eq!(heap.collect(&[first]).unwrap().live_entries, 3);
        assert_eq!(heap.get(text), None);
        assert_eq!(heap.collect(&[]).unwrap().live_bytes, 0);
        assert_eq!(heap.objects, 0);
    }
    #[test]
    fn failed_edits_leave_the_record_and_accounting_intact() {
        let mut heap = Heap::new(1 << 16);
        let h = heap.object().unwrap();
        let initial = heap.used();
        heap.limit = initial;
        let v = Data::ordinary(Value::Number(1.));
        assert_eq!(
            heap.define(h, vec![1], v, |_, _| true),
            Err(StorageError::Limit)
        );
        assert_eq!(heap.used(), initial);
        heap.limit = 1 << 16;
        heap.fail_at = Some(0);
        assert_eq!(
            heap.define(h, vec![1], v, |_, _| true),
            Err(StorageError::Allocation)
        );
        assert_eq!(heap.own(h, &[1]).unwrap(), None);
        heap.fail_at = None;
        assert!(heap.define(h, vec![1], v, |_, _| true).unwrap());
        let mut other = Heap::new(1 << 16);
        let bad = Data::ordinary(Value::Object(other.object().unwrap()));
        assert_eq!(
            heap.define(h, vec![1], bad, |_, _| false),
            Err(StorageError::InvalidHandle)
        );
        assert_eq!(heap.own(h, &[1]).unwrap(), Some(v));
        heap.prevent_extensions(h).unwrap();
        assert!(!heap.define(h, vec![2], v, |_, _| false).unwrap());
        assert!(!heap.set_prototype(h, Prototype::Null).unwrap());
        assert_eq!(heap.keys(h).unwrap().count(), 1);
        assert!(heap.delete(h, &[1]).unwrap());
        assert_eq!(heap.used(), initial);
    }
}

/// Target kind and call metadata reside in one checked header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallTarget {
    Absent,
    Guest(Callable),
    /// Private dense record containing target, receiver, then leading arguments.
    Bound(Handle),
    Native(core::num::NonZeroU16),
}

/// Only the program owning the task interprets the function index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Callable {
    pub index: u16,
    pub environment: Option<Handle>,
}
impl Heap {
    pub fn error_object(&mut self, code: core::num::NonZeroU16) -> Result<Handle, StorageError> {
        let h = self.object()?;
        self.header_mut(h)?.error = Some(code);
        Ok(h)
    }
    pub fn error_code(&self, h: Handle) -> Result<Option<core::num::NonZeroU16>, StorageError> {
        Ok(self.header(h)?.error)
    }
    pub fn builtin(&mut self, code: core::num::NonZeroU16) -> Result<Handle, StorageError> {
        let h = self.object()?;
        self.header_mut(h)?.identity = Identity::Function(CallTarget::Native(code));
        Ok(h)
    }
    pub fn native(&self, h: Handle) -> Result<Option<core::num::NonZeroU16>, StorageError> {
        Ok(match self.call_target(h)? {
            CallTarget::Native(code) => Some(code),
            _ => None,
        })
    }
    pub fn is_callable(&self, h: Handle) -> Result<bool, StorageError> {
        Ok(self.call_target(h)? != CallTarget::Absent)
    }
    pub fn closure(&mut self, function: Callable) -> Result<Handle, StorageError> {
        if let Some(h) = function.environment {
            self.scope(h)?;
        }
        let h = self.object()?;
        self.header_mut(h)?.identity = Identity::Function(CallTarget::Guest(function));
        Ok(h)
    }
    pub fn callable(&self, h: Handle) -> Result<Option<Callable>, StorageError> {
        Ok(match self.call_target(h)? {
            CallTarget::Guest(function) => Some(function),
            _ => None,
        })
    }
    pub fn call_target(&self, h: Handle) -> Result<CallTarget, StorageError> {
        Ok(self.header(h)?.identity.call())
    }
}
