//! Task-scoped data records. Only pool offsets and checked identities enter
//! stored values. Dynamic keys own their UTF-16 units. Fixed keys may borrow static data.
mod binary;
mod generator;
pub(crate) use generator::Suspension;
pub use generator::{GeneratorFrame, GeneratorState, SavedFrame};
mod symbols;
pub(super) use binary::Layout;
pub use binary::{Element, NumericKey};

/// Semantics of a string-key assignment before receiver value conversion.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AssignmentTarget {
    Ordinary,
    Proxy,
    Namespace,
    ArrayLength,
    Indexed(Option<u32>),
}

/// A single checked lookup. Integer-indexed misses are terminal even
/// when the receiver has a prototype with a property of the same name.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MemberStep {
    Own(Data<Member>),
    Inherited(Prototype),
    InvalidIndex,
}

/// Outcome of the receiver step of string-key assignment.
pub enum OwnAssignment {
    Proxy,
    Indexed(Option<u32>),
    ArrayLength,
    Complete(bool),
    Inherited(Prototype),
    Setter(Handle),
    Restricted,
}

pub use symbols::{PropertyKey, SymbolLookup};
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
mod weak;
pub(crate) use weak::Registry;
mod wrappers;
use crate::{
    Handle, Heap, StorageError,
    arena::{Entry, Payload},
};
use alloc::vec::Vec;
pub use ruvex_object::FieldName;
use ruvex_object::{Data, LENGTH, Properties, Resize};
use ruvex_value::Value;
use wrappers::Identity;
pub use wrappers::Scalar;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PayloadKey {
    words: [u32; 2],
    owner: u32,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PayloadKind {
    Empty,
    Literal(u16),
    Dynamic(Handle),
    Unit(u16),
    Small([u32; 2]),
}
// Managed identities have a nonzero owner and generation. Reserve owner zero
// for raw integer limbs and generation zero for immediate text and constants.
#[allow(non_snake_case, non_upper_case_globals)]
impl PayloadKey {
    pub const Empty: Self = Self {
        words: [0, 0],
        owner: 1,
    };
    pub const fn Literal(id: u16) -> Self {
        Self {
            words: [id as u32, 0],
            owner: 2,
        }
    }
    pub const fn Unit(unit: u16) -> Self {
        Self {
            words: [unit as u32, 0],
            owner: 3,
        }
    }
    pub const fn Small(words: [u32; 2]) -> Self {
        Self { words, owner: 0 }
    }
    #[inline]
    pub fn Dynamic(h: Handle) -> Self {
        // A malformed external Symbol can also be converted into a Handle.
        // It must never be interpreted as immediate integer limbs.
        if h.owner == 0 {
            return Self {
                words: [crate::arena::NONE, 1],
                owner: 1,
            };
        }

        Self {
            words: [h.index, h.generation.get()],
            owner: h.owner,
        }
    }
    #[inline]
    pub fn dynamic(self) -> Option<Handle> {
        if self.owner == 0 {
            return None;
        }
        Some(Handle {
            owner: self.owner,
            index: self.words[0],
            generation: core::num::NonZeroU32::new(self.words[1])?,
        })
    }
    #[inline]
    pub fn literal(self) -> Option<u16> {
        (self.owner == 2 && self.words[1] == 0).then_some(self.words[0] as u16)
    }
    pub fn small(&self) -> Option<&[u32; 2]> {
        (self.owner == 0).then_some(&self.words)
    }
    #[inline]
    pub fn kind(self) -> PayloadKind {
        if self.owner == 0 {
            return PayloadKind::Small(self.words);
        }
        if let Some(h) = self.dynamic() {
            return PayloadKind::Dynamic(h);
        }
        match self.owner {
            1 => PayloadKind::Empty,
            2 => PayloadKind::Literal(self.words[0] as u16),
            _ => PayloadKind::Unit(self.words[0] as u16),
        }
    }
}
const _: () = assert!(size_of::<PropertyValue>() == 16);
#[inline]
pub fn payloads(slot: PropertyValue) -> Value<PayloadKind, PayloadKind, Handle> {
    slot.map_payloads(PayloadKey::kind, PayloadKey::kind)
}
pub struct SharedValues<'a>(&'a [Option<Data<Member>>]);
impl SharedValues<'_> {
    #[inline]
    pub fn get(&self, slot: usize) -> Option<PropertyValue> {
        Heap::own_value(self.0.get(slot)?.as_ref())
    }
}

pub type PropertyValue = Value<PayloadKey, PayloadKey, Handle>;
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MemoryRead {
    Data(PropertyValue),
    NativeGetter(core::num::NonZeroU16),
}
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
    Accessor(Accessors),
}

/// Getter and setter belong to one heap. Each edge keeps its own generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Accessors {
    owner: u32,
    get: Option<crate::arena::LocalHandle>,
    set: Option<crate::arena::LocalHandle>,
}
impl Accessors {
    pub fn get(self) -> Option<Handle> {
        self.get.map(|h| h.handle(self.owner))
    }
    pub fn set(self) -> Option<Handle> {
        self.set.map(|h| h.handle(self.owner))
    }
    pub fn methods(self) -> (Option<Handle>, Option<Handle>) {
        (self.get(), self.set())
    }
}
impl Member {
    /// Heap installation separately validates liveness and callability.
    pub fn accessor(get: Option<Handle>, set: Option<Handle>) -> Result<Self, StorageError> {
        if let (Some(g), Some(s)) = (get, set)
            && g.owner != s.owner
        {
            return Err(StorageError::InvalidHandle);
        }
        Ok(Self::Accessor(Accessors {
            owner: get.or(set).map_or(0, |h| h.owner),
            get: get.map(Into::into),
            set: set.map(Into::into),
        }))
    }
}
pub type FieldView<'a> = (FieldName<'a>, Data<Member>);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Namespace {
    Math,
    Atomics,
    Reflect,
    Json,
    SharedArrayBuffer,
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

#[derive(PartialEq, Eq)]
enum Parent {
    Intrinsic,
    Null,
    Link(crate::arena::LocalHandle),
}

impl Parent {
    fn resolve(&self, owner: u32) -> Prototype {
        match *self {
            Self::Intrinsic => Prototype::Intrinsic,
            Self::Null => Prototype::Null,
            Self::Link(link) => Prototype::Link(link.handle(owner)),
        }
    }
}

impl Header {
    const REALM_GLOBAL: u8 = 1;
    const ARGUMENTS: u8 = 2;
    const IMPLICIT_ITERATOR: u8 = 4;
    const MODULE_NAMESPACE: u8 = 8;
    const RAW_JSON: u8 = 16;
    const SEALED_BINDINGS: u8 = 32;
    const FROZEN_BINDINGS: u8 = 64;

    fn has(&self, flag: u8) -> bool {
        self.flags & flag != 0
    }

    // The enclosing object supplies the owner during lookup and tracing.
    fn set_parent(&mut self, object: Handle, parent: Prototype) -> Result<(), StorageError> {
        self.parent = match parent {
            Prototype::Intrinsic => Parent::Intrinsic,
            Prototype::Null => Parent::Null,
            Prototype::Link(h) if h.owner == object.owner => Parent::Link(h.into()),
            Prototype::Link(_) => return Err(StorageError::InvalidHandle),
        };
        Ok(())
    }
}

/// A checked ordinary record. The exclusive borrow prevents shape
/// changes, collection or guest calls between operand reads and the store.
pub struct NumberFields<'a>(&'a mut Properties<Member>);

impl<'a> NumberFields<'a> {
    #[inline]
    pub fn read_slot(&self, layout: &crate::SharedLayout, slot: usize) -> Option<PropertyValue> {
        Heap::own_value(self.0.shared_slots(layout)?.get(slot)?.as_ref())
    }

    #[inline]
    pub fn replace_number(&mut self, key: &[u16], hint: &mut u16, next: f64) -> bool {
        let Some(Member::Value(Value::Number(current))) = self.0.writable_hinted(key, hint) else {
            return false;
        };
        *current = next;
        true
    }

    #[inline]
    pub fn read(&self, key: &[u16], hint: &mut u16) -> Option<f64> {
        match &self.0.hinted(key, hint)?.value {
            Member::Value(Value::Number(n)) => Some(*n),
            _ => None,
        }
    }

    #[inline]
    pub fn writable(self, key: &[u16], hint: &mut u16) -> Option<&'a mut f64> {
        match self.0.writable_hinted(key, hint)? {
            Member::Value(Value::Number(n)) => Some(n),
            _ => None,
        }
    }
}

struct Header {
    realm_id: u16,
    identity: Identity,
    error: Option<core::num::NonZeroU16>,
    parent: Parent,
    flags: u8,
    fields: Properties<Member>,
    has_getters: bool,
    // Conservative after a mapped field is removed or reconfigured.
    has_mappings: bool,
}

// A fallibly allocated, single header keeps the common arena entry as
// small as its flat-text representation on every supported target.
pub(super) struct Object(Vec<Header>, pub(super) Option<crate::arena::LocalHandle>);
impl Object {
    fn spare_bytes(&self) -> usize {
        self.0.capacity() * size_of::<Header>() + self.0[0].fields.field_capacity_bytes()
    }
}
impl Object {
    pub(super) fn release_empty_storage(&mut self) {
        // Retain small tables and let repeated fills reuse large buffers
        // between collections. Capacity is outside the logical field quota.
        self.0[0].fields.release_empty_storage(64 << 10);
    }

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
                Identity::FinalizationRegistry(h)
                | Identity::RegExpIterator(h)
                | Identity::Promise(h)
                | Identity::Collection(h)
                | Identity::Memory(h)
                | Identity::RegExpDynamic(h)
                | Identity::RegExpDerived(h)
                | Identity::Proxy(h, _)
                | Identity::NamedBuiltin(h, _)
                | Identity::Captured(h, _)
                | Identity::Revoker(h, _)
                | Identity::Integer(_, h)
                | Identity::Duration(h)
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
                Parent::Link(h) => Some(h.handle(owner)),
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
            Member::Accessor(pair) => {
                let (get, set) = pair.methods();
                if index & 1 == 0 { get } else { set }
            }
            Member::Mapped { environment, .. } if index & 1 == 0 => Some(environment),
            Member::Value(v) if index & 1 == 0 => super::environment::root(Some(v)),
            _ => None,
        })
    }
}

/// A numeric store sequence with exclusive access to the heap. No guest
/// callback, prototype mutation or collection can cross the borrowed scope.
pub struct IndexedWrites<'a> {
    heap: &'a mut Heap,
    mode: WriteMode,
}

#[derive(Clone, Copy)]
enum WriteMode {
    Initial,
    Direct,
    Append(Handle, u32),
    Dense(Handle, u32),
}

impl IndexedWrites<'_> {
    #[inline]
    pub fn collection_due(&self) -> bool {
        self.heap.collection_due()
    }

    #[inline]
    pub fn store(&mut self, h: Handle, index: u32, number: f64) -> Result<bool, StorageError> {
        let value = Value::Number(number);
        match self.mode {
            WriteMode::Direct => {}
            WriteMode::Dense(owner, end) if owner == h && index < end => {
                // The exclusive borrow prevents collection. Only replacements
                // keep this mode, so the physical index stays valid. Each
                // descriptor still owns its writable and accessor checks.
                let Some(Payload::Object(object)) =
                    self.heap.entries[h.index as usize].payload.as_mut()
                else {
                    return Err(StorageError::Kind);
                };
                return Ok(Heap::replace_value(
                    object.0[0].fields.writable_at(index as usize),
                    value,
                ));
            }
            WriteMode::Append(owner, stop) if owner == h && index < stop => {
                // Only append at or beyond the proven lower bound. The
                // current array length cannot shrink inside this scope.
                return self
                    .heap
                    .write_array_validated(h, Some(index), value, ArrayWrite::Append);
            }
            _ => {
                let initial = matches!(self.mode, WriteMode::Initial);
                self.mode = WriteMode::Direct;
                if initial && let Some(length) = self.heap.length(h)? {
                    if index != length.value {
                        if index < length.value
                            && self.heap.header(h)?.fields.dense_length().is_some()
                        {
                            self.mode = WriteMode::Dense(h, length.value);
                        }
                        return self
                            .heap
                            .store_index_direct(h, index, value, |_| unreachable!());
                    }
                    let mut stop = u32::MAX;
                    if !self.heap.append_allowed(h, |fields| {
                        if let Some(next) = fields.next_index(index) {
                            stop = stop.min(next);
                        }
                        stop == index
                    })? || index >= stop
                    {
                        return Ok(false);
                    }
                    self.mode = WriteMode::Append(h, stop);
                    return self.heap.write_array_validated(
                        h,
                        Some(index),
                        value,
                        ArrayWrite::Append,
                    );
                }
            }
        }
        self.heap
            .store_index_direct(h, index, value, |_| unreachable!())
    }
}

enum ArrayWrite {
    Append,
    Assign,
    Define,
}

impl Heap {
    pub fn indexed_writes(&mut self) -> IndexedWrites<'_> {
        IndexedWrites {
            heap: self,
            mode: WriteMode::Initial,
        }
    }

    pub fn global_object(&mut self) -> Result<Handle, StorageError> {
        let h = self.object()?;
        self.header_mut(h)?.flags |= Header::REALM_GLOBAL;
        Ok(h)
    }
    /// Virtual own properties share the global object's integrity level.
    /// Keep the lexical environment and unobserved intrinsics separate.
    pub fn restrict_global_bindings(
        &mut self,
        h: Handle,
        frozen: bool,
    ) -> Result<(), StorageError> {
        let header = self.header_mut(h)?;
        if header.fields.extensible() {
            return Err(StorageError::Kind);
        }
        header.flags |= Header::SEALED_BINDINGS;
        if frozen {
            header.flags |= Header::FROZEN_BINDINGS;
        }
        Ok(())
    }

    /// Private binding marker. True preserves the intrinsic's original key
    /// position while ordinary storage owns its descriptor. Undefined marks
    /// deletion, so a later insertion receives a new position.
    pub const GLOBAL_TOMBSTONE: crate::Attributes = crate::Attributes {
        configurable: true,
        enumerable: false,
        writable: false,
    };

    /// Move an existing configurable intrinsic into ordinary property storage.
    pub fn materialize_global(
        &mut self,
        h: Handle,
        key: Vec<u16>,
        data: Data<PropertyValue>,
    ) -> Result<(), StorageError> {
        self.validate_member(data.value)?;
        if !self.header(h)?.has(Header::REALM_GLOBAL)
            || !data.attributes.configurable
            || self.global_bindings_restricted(h, false)?
        {
            return Err(StorageError::Kind);
        }
        let (entry, reserve) = self.entry_with_budget(h.index as usize);
        let Some(Payload::Object(object)) = entry.payload.as_mut() else {
            return Err(StorageError::Kind);
        };
        let mut cost = 0;
        if !object.0[0].fields.materialize_existing(
            key,
            Data {
                value: Member::Value(data.value),
                attributes: data.attributes,
            },
            |key| {
                cost = Properties::<Member>::field_cost(key).ok_or(StorageError::Limit)?;
                reserve(cost)
            },
        )? {
            return Err(StorageError::Kind);
        }
        self.charge(cost);
        Ok(())
    }

    pub fn global_bindings_restricted(
        &self,
        h: Handle,
        frozen: bool,
    ) -> Result<bool, StorageError> {
        Ok(self.header(h)?.has(if frozen {
            Header::FROZEN_BINDINGS
        } else {
            Header::SEALED_BINDINGS
        }))
    }

    #[inline]
    pub fn is_realm_global(&self, h: Handle) -> Result<bool, StorageError> {
        Ok(!self.suspended.is_empty() && self.header(h)?.has(Header::REALM_GLOBAL))
    }
    pub fn has_realms(&self) -> bool {
        !self.suspended.is_empty()
    }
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
    pub fn mark_derived_regexp(&mut self, h: Handle) -> Result<(), StorageError> {
        let head = self.header_mut(h)?;
        let Identity::RegExpDynamic(raw) = head.identity else {
            return Err(StorageError::Kind);
        };
        head.identity = Identity::RegExpDerived(raw);
        Ok(())
    }

    pub fn can_recompile(&self, target: Handle, method: Handle) -> Result<bool, StorageError> {
        Ok(matches!(
            self.header(target)?.identity,
            Identity::RegExpDynamic(_) | Identity::RegExpLiteral(_)
        ) && self.creation_realm(target)? == self.creation_realm(method)?)
    }

    /// Reuse the immutable pattern, never the source object's properties or brand.
    pub fn copy_regexp_pattern(
        &mut self,
        target: Handle,
        source: Handle,
    ) -> Result<(), StorageError> {
        let pattern = match self.header(source)?.identity {
            Identity::RegExpLiteral(i) => Identity::RegExpLiteral(i),
            Identity::RegExpDynamic(h) | Identity::RegExpDerived(h) => Identity::RegExpDynamic(h),
            _ => return Err(StorageError::Kind),
        };
        self.replace_pattern(target, pattern)
    }

    pub fn replace_regexp_pattern(
        &mut self,
        target: Handle,
        raw: Handle,
    ) -> Result<(), StorageError> {
        self.get(raw).ok_or(StorageError::InvalidHandle)?;
        self.replace_pattern(target, Identity::RegExpDynamic(raw))
    }

    fn replace_pattern(&mut self, target: Handle, pattern: Identity) -> Result<(), StorageError> {
        let head = self.header_mut(target)?;
        if !matches!(
            head.identity,
            Identity::RegExpDynamic(_) | Identity::RegExpLiteral(_)
        ) {
            return Err(StorageError::Kind);
        }
        head.identity = pattern;
        Ok(())
    }

    pub fn regexp_source(&self, h: Handle) -> Result<Option<PayloadKey>, StorageError> {
        Ok(match self.header(h)?.identity {
            Identity::RegExpLiteral(index) => Some(PayloadKey::Literal(index)),
            Identity::RegExpDynamic(raw) | Identity::RegExpDerived(raw) => {
                Some(PayloadKey::Dynamic(raw))
            }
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
        self.header_mut(h)?.flags |= Header::RAW_JSON;
        Ok(h)
    }
    pub fn raw_json(&self, h: Handle) -> Result<Option<PropertyValue>, StorageError> {
        if !self.header(h)?.has(Header::RAW_JSON) {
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
        self.header_mut(h)?.flags |= Header::ARGUMENTS;
        self.header_mut(h)?.flags |= Header::IMPLICIT_ITERATOR;
        Ok(h)
    }
    pub fn is_arguments(&self, h: Handle) -> Result<bool, StorageError> {
        Ok(self.header(h)?.has(Header::ARGUMENTS))
    }
    pub fn index_count(&self, h: Handle) -> Result<usize, StorageError> {
        self.header(h)?
            .fields
            .length_position()
            .ok_or(StorageError::Kind)
    }
    pub fn array(&mut self) -> Result<Handle, StorageError> {
        let fields = self
            .pool
            .first_mut()
            .and_then(crate::reuse::Pool::take_array)
            .unwrap_or_else(Properties::contiguous_array);
        self.allocate_object(fields)
    }
    /// Create an own numeric property. A pre-sized array may have a hole
    /// below length. Existing descriptors still require full redefinition.
    pub fn create_index_property(
        &mut self,
        h: Handle,
        index: u32,
        value: PropertyValue,
    ) -> Result<bool, StorageError> {
        let head = self.header(h)?;
        if matches!(head.identity, Identity::Ordinary)
            && !head.has_mappings
            && !head.has(Header::MODULE_NAMESPACE | Header::ARGUMENTS | Header::REALM_GLOBAL)
            && head.fields.length().is_some()
            && index != u32::MAX
        {
            self.validate_member(value)?;
            if self.write_array_validated(h, Some(index), value, ArrayWrite::Define)? {
                return Ok(true);
            }
        }
        let name = FieldName::index(index);
        self.define_text_key(
            h,
            alloc::borrow::Cow::Borrowed(&name),
            Data::ordinary(value),
            |_, _| false,
        )
    }

    /// CreateDataProperty at an array's current length. This does not
    /// perform assignment through the prototype chain.
    pub fn append_element(
        &mut self,
        h: Handle,
        value: PropertyValue,
    ) -> Result<bool, StorageError> {
        self.validate_member(value)?;
        self.header(h)?;
        self.write_array_validated(h, None, value, ArrayWrite::Append)
    }
    #[inline]
    fn write_array_validated(
        &mut self,
        h: Handle,
        index: Option<u32>,
        value: PropertyValue,
        mode: ArrayWrite,
    ) -> Result<bool, StorageError> {
        let (entry, reserve) = self.entry_with_budget(h.index as usize);
        let Some(Payload::Object(object)) = entry.payload.as_mut() else {
            return Err(StorageError::Kind);
        };
        let mut cost = 0;
        let fields = &mut object.0[0].fields;
        let Some(length) = fields.length() else {
            return Ok(false);
        };
        let index = index.unwrap_or(length.value);
        if index < length.value {
            match mode {
                ArrayWrite::Append => return Ok(false),
                ArrayWrite::Assign => {
                    if let Some(slot) = fields.writable_index(index) {
                        return Ok(Self::replace_value(Some(slot), value));
                    }
                }
                ArrayWrite::Define => {}
            }
        }
        let done = fields.insert_index_charged(index, Member::Value(value), |bytes| {
            cost = bytes;
            reserve(cost)
        })?;
        if done {
            self.charge(cost)
        }
        Ok(done)
    }

    /// Try a strict append without invoking inherited setters. The length
    /// must still match the caller's snapshot, including after a pause.
    pub fn try_append_assignment(
        &mut self,
        h: Handle,
        index: u32,
        value: PropertyValue,
    ) -> Result<bool, StorageError> {
        self.validate_member(value)?;
        if self.length(h)?.is_none_or(|l| l.value != index) {
            return Ok(false);
        }
        self.append_assignment(h, index, value)
    }

    // Only bypass ordinary Set for a proven absence of inherited indices.
    fn append_assignment(
        &mut self,
        h: Handle,
        index: u32,
        value: PropertyValue,
    ) -> Result<bool, StorageError> {
        if !self.append_allowed(h, |fields| fields.indexed(index).is_some())? {
            return Ok(false);
        }
        self.write_array_validated(h, Some(index), value, ArrayWrite::Append)
    }

    /// Append a paid register slice without guest reentry. A partial result
    /// leaves the first uncommitted argument to ordinary strict assignment.
    pub fn append_registers(&mut self, h: Handle, index: u32, values: &[PropertyValue]) -> usize {
        if values.is_empty() || !matches!(self.length(h), Ok(Some(l)) if l.value == index) {
            return 0;
        }
        let mut end = index.saturating_add(u32::try_from(values.len()).unwrap_or(u32::MAX));
        if !matches!(
            self.append_allowed(h, |fields| {
                if let Some(next) = fields.next_index(index) {
                    end = end.min(next);
                }
                end == index
            }),
            Ok(true)
        ) {
            return 0;
        }
        let mut committed = 0;
        for &value in &values[..(end - index) as usize] {
            if self.collection_due()
                || self.validate_member(value).is_err()
                || !matches!(
                    self.write_array_validated(h, None, value, ArrayWrite::Append),
                    Ok(true)
                )
            {
                break;
            }
            committed += 1;
        }
        committed
    }

    /// Move own data values in place. Never move descriptors or bypass a
    /// missing element. For swaps, validate both writes before changing either.
    pub fn move_array_prefix<const SWAP: bool>(
        &mut self,
        h: Handle,
        from: u32,
        to: u32,
        count: u32,
        backward: bool,
    ) -> u32 {
        if self.collection_due() {
            return 0;
        }
        let Ok(head) = self.header_mut(h) else {
            return 0;
        };
        if !matches!(head.identity, Identity::Ordinary)
            || head.has(Header::REALM_GLOBAL | Header::ARGUMENTS | Header::MODULE_NAMESPACE)
        {
            return 0;
        }
        let fields = &mut head.fields;
        let Some(len) = fields.dense_length() else {
            return 0;
        };
        let len = len as u32;
        if from >= len || to >= len {
            return 0;
        }
        let reads = if backward { from + 1 } else { len - from };
        let writes = if SWAP || backward { to + 1 } else { len - to };
        let limit = count.min(reads).min(writes);
        let mut done = 0;
        while done < limit {
            let src = if backward { from - done } else { from + done };
            let dst = if SWAP || backward {
                to - done
            } else {
                to + done
            };
            let Some(Data {
                value: Member::Value(value),
                attributes,
            }) = fields.indexed(src).copied()
            else {
                break;
            };
            if SWAP && !attributes.writable {
                break;
            }
            let Some(Member::Value(target)) = fields.writable_index(dst) else {
                break;
            };
            let previous = core::mem::replace(target, value);
            if SWAP {
                *fields.writable_index(src).expect("checked source") = Member::Value(previous);
            }
            done += 1;
        }
        done
    }

    /// Fill only within the current array length. Stop before any inherited
    /// index or rejected write so ordinary Set can handle the first miss.
    pub fn fill_array_prefix(
        &mut self,
        h: Handle,
        start: u32,
        count: u32,
        value: PropertyValue,
    ) -> u32 {
        let Ok(head) = self.header(h) else { return 0 };
        if !matches!(head.identity, Identity::Ordinary)
            || head.has(Header::REALM_GLOBAL | Header::ARGUMENTS | Header::MODULE_NAMESPACE)
            || self.validate_member(value).is_err()
        {
            return 0;
        }
        let Some(length) = head.fields.length() else {
            return 0;
        };
        let mut end = start.saturating_add(count).min(length.value);
        if start >= end
            || !matches!(
                self.append_allowed(h, |fields| {
                    if let Some(i) = fields.next_index(start) {
                        end = end.min(i);
                    }
                    end == start
                }),
                Ok(true)
            )
        {
            return 0;
        }
        if end - start >= 4 && !self.collection_due() {
            let room = self
                .limit
                .min(self.byte_threshold)
                .saturating_sub(self.stats.live_bytes);
            let (entry, reserve) = self.entry_with_budget(h.index as usize);
            let Some(Payload::Object(object)) = entry.payload.as_mut() else {
                return 0;
            };
            let fields = &mut object.0[0].fields;
            if fields.dense_length().is_some() {
                return fields.update_dense_prefix(start, end, |slot| {
                    Self::replace_value(Some(slot), value)
                });
            }
            let cost = fields.fill_absent_tail(start, end, Member::Value(value), |bytes| {
                bytes <= room && reserve(bytes).is_ok()
            });
            if let Some(bytes) = cost {
                self.charge(bytes);
                return end - start;
            }
        }
        let mut i = start;
        while i < end
            && !self.collection_due()
            && matches!(
                self.write_array_validated(h, Some(i), value, ArrayWrite::Assign),
                Ok(true)
            )
        {
            i += 1;
        }
        i - start
    }

    fn append_allowed(
        &self,
        h: Handle,
        mut blocked: impl FnMut(&Properties<Member>) -> bool,
    ) -> Result<bool, StorageError> {
        let head = self.header(h)?;
        match head.parent {
            Parent::Null => {}
            Parent::Intrinsic => {
                if let Some(realm) = self.realm_at(head.realm_id) {
                    let array = self.header(realm.array)?;
                    let object = self.header(realm.object)?;
                    if array.parent != Parent::Link(realm.object.into())
                        || object.parent != Parent::Null
                        || blocked(&array.fields)
                        || blocked(&object.fields)
                    {
                        return Ok(false);
                    }
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    pub fn length(&self, h: Handle) -> Result<Option<Data<u32>>, StorageError> {
        Ok(self.header(h)?.fields.length())
    }
    /// Remove at most one configurable index per paid deletion. Account
    /// for the reclaimed fields once, without allocating or invoking JS.
    pub fn remove_index_tail(
        &mut self,
        h: Handle,
        target: u32,
        limit: u64,
    ) -> Result<u64, StorageError> {
        let fields = &mut self.header_mut(h)?.fields;
        let before = fields.bytes();
        let removed = fields.remove_index_tail(target, limit);
        let delta = before - fields.bytes();
        self.reclaim_fields(delta);
        Ok(removed)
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
        let object = self.prepare_object(fields)?;
        self.publish(Payload::Object(object), false)
    }

    fn prepare_object(&mut self, fields: Properties<Member>) -> Result<Object, StorageError> {
        if self.available() < size_of::<Header>() + size_of::<Entry>() {
            return Err(StorageError::Limit);
        }
        self.reservation()?;
        if !cfg!(feature = "disable-object-pool")
            && fields.length().is_none()
            && let Some(mut object) = self.recycled.pop()
        {
            if let Some(p) = self.pool.first_mut() {
                let bytes = object.spare_bytes();
                p.debit(bytes);
                p.request(crate::reuse::Kind::Object, size_of::<Header>(), bytes);
            }
            object.0[0].realm_id = self.current_realm;
            return Ok(object);
        }
        if let Some(p) = self.pool.first_mut() {
            p.request(crate::reuse::Kind::Object, size_of::<Header>(), 0);
        }
        let mut cells = Vec::new();
        cells
            .try_reserve_exact(1)
            .map_err(|_| StorageError::Allocation)?;
        cells.push(Self::fresh_header(fields, self.current_realm));
        Ok(Object(cells, None))
    }

    fn fresh_header(fields: Properties<Member>, realm_id: u16) -> Header {
        Header {
            realm_id,
            identity: Identity::Ordinary,
            error: None,
            parent: Parent::Intrinsic,
            flags: 0,
            fields,
            has_getters: false,
            has_mappings: false,
        }
    }

    /// Opt in to reuse of cleared small records. Reserve before collection
    /// so tracing and sweeping never allocate. Zero releases all spare storage.
    pub fn set_object_reuse(&mut self, slots: usize) -> Result<(), StorageError> {
        if !self.pool.is_empty() {
            return Err(StorageError::Kind);
        }
        if slots > (self.limit >> 15).min(256) {
            return Err(StorageError::Limit);
        }
        if self.recycled.capacity() != slots {
            let mut next = Vec::new();
            next.try_reserve_exact(slots)?;
            self.recycled = next;
        }
        Ok(())
    }

    /// Bytes held outside the live graph by the bounded object reuse pool.
    /// Includes the free list itself. Scans at most 256 empty headers.
    pub fn recycled_object_bytes(&self) -> usize {
        self.recycled.capacity() * size_of::<Object>()
            + self
                .recycled
                .iter()
                .map(|o| {
                    o.0.capacity() * size_of::<Header>() + o.0[0].fields.field_capacity_bytes()
                })
                .sum::<usize>()
    }

    pub(super) fn recycle_object(&mut self, mut object: Object) {
        if let Some(p) = self.pool.first_mut() {
            p.return_array(&mut object.0[0].fields);
        }
        if !cfg!(feature = "disable-object-pool") && self.recycled.len() < self.recycled.capacity()
        {
            let mut fields = core::mem::take(&mut object.0[0].fields);
            fields.reset_small();
            object.0[0] = Self::fresh_header(fields, 0);
            object.1 = None;
            if let Some(p) = self.pool.first_mut()
                && !p.retain(crate::reuse::Kind::Object, object.spare_bytes(), true)
            {
                return;
            }
            self.recycled.push(object);
        }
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
    pub(super) fn creation_realm(&self, h: Handle) -> Result<u16, StorageError> {
        Ok(self.header(h)?.realm_id)
    }
    pub fn realm_of(&self, h: Handle) -> Result<Option<Realm>, StorageError> {
        Ok(self.realm_at(self.creation_realm(h)?))
    }
    pub fn realm(&self) -> Option<Realm> {
        self.realm
    }
    pub fn install_realm(&mut self, realm: Realm) -> Result<(), StorageError> {
        for h in [
            realm.object,
            realm.array,
            realm.registry,
            realm.bindings,
            realm.function,
            realm.function_constructor,
            realm.thrower,
            realm.string,
        ] {
            if self.creation_realm(h)? != self.current_realm {
                return Err(StorageError::Kind);
            }
        }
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
        Ok(self.resolve_parent(self.header(h)?))
    }

    fn resolve_parent(&self, header: &Header) -> Prototype {
        let parent = header.parent.resolve(self.owner);
        if parent != Prototype::Intrinsic {
            return parent;
        }
        let Some(realm) = self.realm_ref_at(header.realm_id) else {
            return parent;
        };
        Prototype::Link(if header.fields.length().is_some() {
            realm.array
        } else if header.identity.call() != CallTarget::Absent {
            realm.function
        } else {
            realm.object
        })
    }
    pub fn set_prototype(&mut self, h: Handle, next: Prototype) -> Result<bool, StorageError> {
        let current = self.header(h)?;
        if self.prototype(h)? == next {
            return Ok(true);
        }
        if next == Prototype::Intrinsic
            || self
                .realm_at(current.realm_id)
                .is_some_and(|r| r.object == h)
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
        self.header_mut(h)?.set_parent(h, next)?;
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
    /// Read only ordinary records and arrays. Never invoke a proxy, getter,
    /// inherited property or deferred native initializer.
    pub fn own_record_data(
        &self,
        h: Handle,
        key: &[u16],
    ) -> Result<Option<PropertyValue>, StorageError> {
        if !matches!(self.header(h)?.identity, Identity::Ordinary) {
            return Err(StorageError::Kind);
        }
        Ok(self.own(h, key)?.map(|data| data.value))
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
    /// Like own, with a revalidated field position for ordinary name tables.
    /// Never cache a descriptor or a resolved binding.
    #[inline]
    pub fn own_hint(
        &self,
        h: Handle,
        key: &[u16],
        hint: &mut u16,
    ) -> Result<Option<Data<PropertyValue>>, StorageError> {
        // Name tables can bypass ordinary descriptor resolution even when
        // slot prediction is disabled. Keep the two controls independent.
        if cfg!(feature = "disable-binding-read") {
            return self.own(h, key);
        }
        let object = self.header(h)?;
        if !matches!(object.identity, Identity::Ordinary) || object.fields.length().is_some() {
            return self.own(h, key);
        }
        match object.fields.hinted(key, hint) {
            Some(Data {
                value: Member::Value(value),
                attributes,
            }) => Ok(Some(Data {
                value: *value,
                attributes: *attributes,
            })),
            None => Ok(None),
            Some(_) => self.own(h, key),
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
        self.member(h, key)?
            .map(|data| self.observe(h, key, data))
            .transpose()
    }

    /// Resolve an own descriptor or return the next link without rechecking
    /// the receiver or parsing a canonical numeric key twice.
    #[inline]
    pub fn observed_step(&mut self, h: Handle, key: &[u16]) -> Result<MemberStep, StorageError> {
        let mut next = None;
        match self.probe_member(h, key, |head| next = Some(self.resolve_parent(head)))? {
            Some(data) => self.observe(h, key, data).map(MemberStep::Own),
            None => Ok(next.map_or(MemberStep::InvalidIndex, MemberStep::Inherited)),
        }
    }

    #[inline]
    fn observe(
        &mut self,
        h: Handle,
        key: &[u16],
        data: Data<Member>,
    ) -> Result<Data<Member>, StorageError> {
        // A foreign restricted accessor must throw in its own realm. Keep
        // the compact local representation for same-realm reads and writes.
        if let Data {
            value: Member::Restricted,
            attributes,
        } = data
            && !self.created_in_current_realm(h)?
        {
            let method = Some(self.realm_of(h)?.ok_or(StorageError::Kind)?.thrower);
            return Ok(Data {
                value: Member::accessor(method, method)?,
                attributes,
            });
        }
        let Data {
            value: Member::Deferred { code, arity },
            attributes,
        } = data
        else {
            return Ok(data);
        };
        let previous = self.current_realm;
        self.select(self.creation_realm(h)?);
        let result = self.materialize(h, key, code, arity, attributes);
        self.select(previous);
        result
    }

    fn materialize(
        &mut self,
        h: Handle,
        key: &[u16],
        code: core::num::NonZeroU16,
        arity: u8,
        attributes: crate::Attributes,
    ) -> Result<Data<Member>, StorageError> {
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
        Ok(next)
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
    /// Resolve a heap string under a shared borrow. Only the offset crosses
    /// into the mutable borrow, with no intervening mutation or user code.
    #[inline]
    pub fn replace_dynamic(
        &mut self,
        h: Handle,
        key: Handle,
        value: PropertyValue,
        hint: &mut u16,
    ) -> Result<bool, StorageError> {
        self.replace_dynamic_with(h, key, value, |_| hint)
    }

    /// Select a candidate from the borrowed key without looking up its
    /// handle twice. The spelling and descriptor are checked before writing.
    #[inline]
    pub fn replace_dynamic_with<'a>(
        &mut self,
        h: Handle,
        key: Handle,
        value: PropertyValue,
        select: impl FnOnce(&[u16]) -> &'a mut u16,
    ) -> Result<bool, StorageError> {
        self.dynamic_store(h, key, value, select, false)
    }

    /// Ordinary assignment may also create a missing own data property.
    #[inline]
    pub fn assign_dynamic_with<'a>(
        &mut self,
        h: Handle,
        key: Handle,
        value: PropertyValue,
        select: impl FnOnce(&[u16]) -> &'a mut u16,
    ) -> Result<bool, StorageError> {
        self.dynamic_store(h, key, value, select, true)
    }

    #[inline]
    fn dynamic_store<'a>(
        &mut self,
        h: Handle,
        key: Handle,
        value: PropertyValue,
        select: impl FnOnce(&[u16]) -> &'a mut u16,
        create: bool,
    ) -> Result<bool, StorageError> {
        if !matches!(
            value,
            Value::Number(_) | Value::Boolean(_) | Value::Undefined | Value::Null
        ) {
            self.validate_member(value)?;
        }
        let name = self.get(key).ok_or(StorageError::InvalidHandle)?;
        let hint = select(name);
        let i = self.check(h)?;
        let Some(Payload::Object(obj)) = &self.entries[i].payload else {
            return Err(StorageError::Kind);
        };
        let head = &obj.0[0];
        let eligible = create
            && name.len() <= 16
            && !matches!(name.first(), Some(48..=57))
            && name != [95, 95, 112, 114, 111, 116, 111, 95, 95]
            && matches!(
                value,
                Value::Number(_) | Value::Boolean(_) | Value::Undefined | Value::Null
            )
            && matches!(head.identity, Identity::Ordinary)
            && !head.has(Header::REALM_GLOBAL | Header::ARGUMENTS | Header::MODULE_NAMESPACE)
            && !head.has_mappings
            && head.fields.length().is_none();
        // Compact literals use the short-entry allocator. On larger tables
        // keep a matching hint cheap and defer the search to assign_checked.
        let compact = head.fields.physical_count() < 8;
        if cfg!(feature = "disable-slot-hints")
            || !eligible
            || compact
            || head.fields.matches_hint(name, *hint)
        {
            if let Some(offset) = head.fields.hinted_position(name, hint) {
                let Some(Payload::Object(obj)) = &mut self.entries[i].payload else {
                    unreachable!()
                };
                return Ok(Self::replace_value(
                    obj.0[0].fields.writable_at(offset),
                    value,
                ));
            }
            if !eligible {
                return Ok(false);
            }
        }
        let parent = match self.prototype(h)? {
            Prototype::Null | Prototype::Intrinsic => None,
            Prototype::Link(parent)
                if self
                    .realm_at(head.realm_id)
                    .is_some_and(|r| r.object == parent)
                    && self.prototype(parent)? == Prototype::Null =>
            {
                Some(parent)
            }
            _ => return Ok(false),
        };
        let mut units = [0; 16];
        let key = &mut units[..name.len()];
        key.copy_from_slice(name);
        if compact {
            if let Some(parent) = parent
                && self.header(parent)?.fields.get(key).is_some()
            {
                return Ok(false);
            }
            return self.create_literal_property(h, key, value);
        }
        let parent = parent.map(|p| self.check(p)).transpose()?;
        let (entries, reserve) = self.entries_with_budget();
        let (entry, inherited) = if let Some(j) = parent {
            let Ok([entry, base]) = entries.get_disjoint_mut([i, j]) else {
                return Ok(false);
            };
            let Some(Payload::Object(base)) = &base.payload else {
                return Ok(false);
            };
            (entry, Some(&base.0[0].fields))
        } else {
            (&mut entries[i], None)
        };
        let Some(Payload::Object(obj)) = &mut entry.payload else {
            unreachable!()
        };
        let mut bytes = 0;
        let done = obj.0[0].fields.assign_checked(
            key,
            hint,
            Member::Value(value),
            |slot, _| Self::replace_value(Some(slot), value),
            || -> Result<bool, StorageError> {
                if inherited.is_some_and(|fields| fields.get(key).is_some()) {
                    return Ok(false);
                }
                bytes = Properties::<Member>::field_cost(key).ok_or(StorageError::Limit)?;
                reserve(bytes)?;
                Ok(true)
            },
        )?;
        if done && bytes != 0 {
            self.charge(bytes);
        }
        Ok(done)
    }

    /// Revalidate the receiver, literal spelling, descriptor and value.
    #[inline]
    pub fn replace_hint(
        &mut self,
        h: Handle,
        key: &[u16],
        value: PropertyValue,
        hint: &mut u16,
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
    /// Borrow only an existing ordinary numeric data property. No reference
    /// to a descriptor or handle can be installed through this borrow.
    #[inline]
    pub fn writable_number(&mut self, h: Handle, key: &[u16], hint: &mut u16) -> Option<&mut f64> {
        self.number_fields(h)?.writable(key, hint)
    }

    #[inline]
    pub fn number_fields(&mut self, h: Handle) -> Option<NumberFields<'_>> {
        let head = self.header_mut(h).ok()?;
        if !matches!(head.identity, Identity::Ordinary)
            || head.has(Header::REALM_GLOBAL | Header::ARGUMENTS | Header::MODULE_NAMESPACE)
            || head.fields.length().is_some()
            || head.fields.physical_count() == 0
        {
            return None;
        }
        Some(NumberFields(&mut head.fields))
    }

    /// Write a private array slot without allocating a temporary property key.
    /// Never invokes setters or consults prototypes. Only data slots may be
    /// overwritten, and an absent slot must pass normal admission checks.
    pub fn store_array_slot(
        &mut self,
        h: Handle,
        index: u32,
        value: PropertyValue,
    ) -> Result<bool, StorageError> {
        self.validate_member(value)?;
        self.check(h)?;
        self.write_array_validated(h, Some(index), value, ArrayWrite::Assign)
    }

    /// Commit a private array run without crossing a collection or quota
    /// boundary. Leave room for the parser's bounded numeric scratch space.
    pub fn append_scalar_run(
        &mut self,
        h: Handle,
        start: u32,
        values: &[Member],
        scratch: usize,
    ) -> bool {
        if self.collection_due()
            || !values.iter().all(|m| {
                matches!(
                    m,
                    Member::Value(Value::Number(_) | Value::Boolean(_) | Value::Null)
                )
            })
        {
            return false;
        }
        #[cfg(test)]
        if self.fail_at.is_some() {
            return false;
        }
        let limit = self.available().saturating_sub(scratch).min(
            self.byte_threshold
                .saturating_sub(self.used())
                .saturating_sub(1),
        );
        let Ok(head) = self.header_mut(h) else {
            return false;
        };
        if !matches!(head.identity, Identity::Ordinary)
            || head.has_mappings
            || head.has(Header::REALM_GLOBAL | Header::ARGUMENTS | Header::MODULE_NAMESPACE)
        {
            return false;
        }
        let Some(cost) = head
            .fields
            .append_dense(start, values, |cost| cost <= limit)
        else {
            return false;
        };
        self.preflight(cost).expect("run admitted within quota");
        self.charge(cost);
        true
    }

    /// Copy a private snapshot into existing writable array elements.
    /// Both handles must belong to this heap. No guest call, allocation,
    /// or descriptor change can invalidate the source during the copy.
    pub fn publish_dense_prefix(
        &mut self,
        target: Handle,
        start: u32,
        source: Handle,
        offset: usize,
        count: u32,
    ) -> u32 {
        let (Ok(to), Ok(from)) = (self.check(target), self.check(source)) else {
            return 0;
        };
        let Ok([dst, src]) = self.entries.get_disjoint_mut([to, from]) else {
            return 0;
        };
        let Some(Payload::Object(object)) = dst.payload.as_mut() else {
            return 0;
        };
        let head = &mut object.0[0];
        if !matches!(head.identity, Identity::Ordinary)
            || head.has(Header::REALM_GLOBAL | Header::ARGUMENTS | Header::MODULE_NAMESPACE)
        {
            return 0;
        }
        let Some(length) = head.fields.length() else {
            return 0;
        };
        let end = start.saturating_add(count).min(length.value);
        let mut at = offset;
        match &src.payload {
            Some(Payload::Dense(values)) => head.fields.update_dense_prefix(start, end, |slot| {
                let Some(&value) = values.get(at) else {
                    return false;
                };
                at += 1;
                Self::replace_value(Some(slot), value)
            }),
            Some(Payload::NumericTail(prefix, values)) if offset >= prefix.len() => {
                at -= prefix.len();
                head.fields.update_dense_prefix(start, end, |slot| {
                    let Some(&n) = values.get(at) else {
                        return false;
                    };
                    at += 1;
                    Self::replace_value(Some(slot), Value::Number(n))
                })
            }
            _ => 0,
        }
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
        self.load_index_with(h, index, |fields| Self::own_value(fields.indexed(index)))
    }

    #[inline]
    pub fn load_index_cursor(
        &self,
        h: Handle,
        index: u32,
        cursor: &mut u32,
    ) -> Result<Option<PropertyValue>, StorageError> {
        self.load_index_with(h, index, |fields| {
            Self::own_value(fields.indexed_cursor(index, cursor))
        })
    }

    #[inline]
    fn load_index_with(
        &self,
        h: Handle,
        index: u32,
        own: impl FnOnce(&Properties<Member>) -> Option<PropertyValue>,
    ) -> Result<Option<PropertyValue>, StorageError> {
        let head = self.header(h)?;
        if let Identity::Memory(id) = head.identity
            && let Some(value) = self.read_memory_index(id, index)?
        {
            return Ok(Some(value));
        }
        Ok(own(&head.fields))
    }

    /// Borrow contiguous own array entries. A missing value marks an accessor
    /// or another member that requires ordinary property lookup.
    #[inline]
    pub fn dense_elements(
        &self,
        h: Handle,
        range: core::ops::Range<usize>,
    ) -> Option<impl DoubleEndedIterator<Item = Option<PropertyValue>> + '_> {
        let head = self.header(h).ok()?;
        if !matches!(head.identity, Identity::Ordinary)
            || head.has(Header::REALM_GLOBAL | Header::ARGUMENTS | Header::MODULE_NAMESPACE)
        {
            return None;
        }
        Some(head.fields.dense_values(range)?.map(|m| match m {
            Member::Value(v) => Some(*v),
            _ => None,
        }))
    }

    /// A non-number (including an accessor) ends a speculative numeric run.
    #[inline]
    pub fn dense_numbers(
        &self,
        h: Handle,
        range: core::ops::Range<usize>,
    ) -> Option<impl DoubleEndedIterator<Item = Option<f64>> + Clone> {
        let fields = &self.header(h).ok()?.fields;
        Some(fields.dense_values(range)?.map(|m| match m {
            Member::Value(Value::Number(n)) => Some(*n),
            _ => None,
        }))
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
            || object.has(Header::MODULE_NAMESPACE | Header::ARGUMENTS)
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
    #[inline]
    fn pristine_fields(&self, h: Handle) -> Result<Option<&Properties<Member>>, StorageError> {
        let head = self.header(h)?;
        if head.has_getters
            || !matches!(head.identity, Identity::Ordinary)
            || head.has(Header::REALM_GLOBAL | Header::ARGUMENTS | Header::MODULE_NAMESPACE)
            || !matches!(self.prototype(h)?, Prototype::Null | Prototype::Intrinsic)
        {
            return Ok(None);
        }
        Ok(Some(&head.fields))
    }

    /// Excludes arrays. The caller must rule out implicit intrinsic names.
    #[inline]
    pub fn pristine_record_miss(&self, h: Handle, name: &[u16]) -> Result<bool, StorageError> {
        Ok(self
            .pristine_fields(h)?
            .is_some_and(|fields| fields.length().is_none() && fields.get(name).is_none()))
    }

    /// Implicit pristine prototypes have no integer-indexed properties.
    #[inline]
    pub fn pristine_index_miss(&self, h: Handle, index: u32) -> Result<bool, StorageError> {
        Ok(index != u32::MAX
            && self
                .pristine_fields(h)?
                .is_some_and(|fields| fields.indexed(index).is_none()))
    }

    /// Plain records have no synthetic names or observable enumeration traps.
    pub fn plain_record(&self, h: Handle) -> Result<bool, StorageError> {
        let head = self.header(h)?;
        Ok(matches!(head.identity, Identity::Ordinary)
            && !head.has(Header::REALM_GLOBAL | Header::ARGUMENTS | Header::MODULE_NAMESPACE)
            && head.fields.length().is_none())
    }

    /// Borrow a key for an own data read on a plain record or array.
    /// Exotic receivers, mapped aliases and accessors require normal lookup.
    pub fn ordinary_data(
        &self,
        h: Handle,
        key: &[u16],
    ) -> Result<Option<PropertyValue>, StorageError> {
        let head = self.header(h)?;
        if !matches!(head.identity, Identity::Ordinary)
            || head.has(Header::REALM_GLOBAL | Header::ARGUMENTS | Header::MODULE_NAMESPACE)
        {
            return Ok(None);
        }
        Ok(Self::own_value(head.fields.get(key)))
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
        if key == LENGTH
            && let Some(length) = fields.length()
        {
            return Ok(Some(Value::Number(length.value.into())));
        }
        Ok(Self::own_value(fields.get(key)))
    }

    #[inline]
    pub fn shared_slots(
        &self,
        h: Handle,
        layout: &crate::SharedLayout,
    ) -> Result<Option<SharedValues<'_>>, StorageError> {
        Ok(self
            .header(h)?
            .fields
            .shared_slots(layout)
            .map(SharedValues))
    }

    #[inline]
    pub fn store_shared_slot(
        &mut self,
        h: Handle,
        layout: &crate::SharedLayout,
        slot: usize,
        value: PropertyValue,
    ) -> Result<bool, StorageError> {
        if !matches!(
            value,
            Value::Number(_) | Value::Boolean(_) | Value::Undefined | Value::Null
        ) {
            self.validate_member(value)?;
        }
        Ok(Self::replace_value(
            self.header_mut(h)?.fields.shared_writable(layout, slot),
            value,
        ))
    }

    /// The hint carries no object, prototype, or descriptor identity.
    #[inline]
    pub fn load_hint(
        &self,
        h: Handle,
        key: &[u16],
        hint: &mut u16,
    ) -> Result<Option<PropertyValue>, StorageError> {
        self.literal_data::<false>(h, key, hint, None)
    }

    /// Read own data or probe explicit ordinary links on a field miss.
    #[inline]
    pub fn load_literal(
        &self,
        h: Handle,
        key: &[u16],
        hint: &mut u16,
        global: Option<Handle>,
    ) -> Result<Option<PropertyValue>, StorageError> {
        self.literal_data::<true>(h, key, hint, global)
    }

    #[inline]
    fn literal_data<const INHERIT: bool>(
        &self,
        h: Handle,
        key: &[u16],
        hint: &mut u16,
        global: Option<Handle>,
    ) -> Result<Option<PropertyValue>, StorageError> {
        let head = self.header(h)?;
        if key == LENGTH
            && let Some(length) = head.fields.length()
        {
            return Ok(Some(Value::Number(length.value.into())));
        }
        match head.fields.hinted(key, hint) {
            Some(field) => Ok(Self::own_value(Some(field))),
            // An implicit array parent belongs to the receiver's creation
            // realm. Recheck its current descriptor on every hit, retaining
            // only the position hint. Accessors and deferred fields fall back.
            None if INHERIT
                && matches!(head.parent, Parent::Intrinsic)
                && head.fields.length().is_some()
                && matches!(head.identity, Identity::Ordinary)
                && !head
                    .has(Header::REALM_GLOBAL | Header::ARGUMENTS | Header::MODULE_NAMESPACE)
                && global != Some(h) =>
            {
                let Some(realm) = self.realm_at(head.realm_id) else {
                    return Ok(None);
                };
                let parent = self.header(realm.array)?;
                if global == Some(realm.array)
                    || !matches!(parent.identity, Identity::Ordinary)
                    || parent
                        .has(Header::REALM_GLOBAL | Header::ARGUMENTS | Header::MODULE_NAMESPACE)
                {
                    return Ok(None);
                }
                Ok(Self::own_value(parent.fields.hinted(key, hint)))
            }
            None if INHERIT && matches!(head.parent, Parent::Link(_)) && global != Some(h) => {
                self.inherited_literal(head, key, hint, global)
            }
            None => Ok(None),
        }
    }

    #[inline(never)]
    fn inherited_literal(
        &self,
        head: &Header,
        key: &[u16],
        hint: &mut u16,
        global: Option<Handle>,
    ) -> Result<Option<PropertyValue>, StorageError> {
        if !matches!(head.identity, Identity::Ordinary)
            || head.fields.length().is_some()
            || head.has(Header::REALM_GLOBAL | Header::ARGUMENTS | Header::MODULE_NAMESPACE)
        {
            return Ok(None);
        }
        let mut parent = head.parent.resolve(self.owner);
        for _ in 0..4 {
            let Prototype::Link(next) = parent else { break };
            if Some(next) == global {
                break;
            }
            let current = self.header(next)?;
            if !matches!(current.identity, Identity::Ordinary)
                || current.has(Header::REALM_GLOBAL | Header::ARGUMENTS | Header::MODULE_NAMESPACE)
                || current.fields.length().is_some()
            {
                break;
            }
            if let Some(field) = current.fields.hinted(key, hint) {
                return Ok(Self::own_value(Some(field)));
            }
            parent = current.parent.resolve(self.owner);
        }
        Ok(None)
    }

    /// Resolve materialized data or a native getter on a buffer or view.
    /// Only a position is remembered. Every read rechecks each shadowing
    /// descriptor, the actual links and the getter's current identity.
    #[inline(never)]
    pub fn memory_read(
        &self,
        h: Handle,
        key: &[u16],
        hint: &mut u16,
        global: Option<Handle>,
    ) -> Option<MemoryRead> {
        // A lowercase ASCII initial excludes all canonical numeric strings.
        if !matches!(key.first(), Some(97..=122)) {
            return None;
        }
        let mut current = h;
        for depth in 0..4 {
            if global == Some(current) {
                return None;
            }
            let head = self.header(current).ok()?;
            let supported = if depth == 0 {
                matches!(head.identity, Identity::Memory(_))
            } else {
                matches!(head.identity, Identity::Ordinary | Identity::Namespace(_))
            };
            if !supported
                || head.fields.length().is_some()
                || head.has(Header::REALM_GLOBAL | Header::ARGUMENTS | Header::MODULE_NAMESPACE)
            {
                return None;
            }
            if let Some(field) = head.fields.hinted(key, hint) {
                let pair = match field.value {
                    Member::Value(value) => return Some(MemoryRead::Data(value)),
                    Member::Accessor(pair) => pair,
                    _ => return None,
                };
                return match self.header(pair.get()?).ok()?.identity {
                    Identity::NamedBuiltin(_, code)
                    | Identity::Function(CallTarget::Native(code)) => {
                        Some(MemoryRead::NativeGetter(code))
                    }
                    _ => None,
                };
            }
            let Prototype::Link(next) = head.parent.resolve(self.owner) else {
                return None;
            };
            current = next;
        }
        None
    }

    /// Find the next present array index without reading any property value.
    /// String indices are implicit. Callers must check prototypes separately.
    pub fn next_own_index(&self, h: Handle, first: u32) -> Result<Option<u32>, StorageError> {
        let header = self.header(h)?;
        if let Identity::Text(Some(id)) = header.identity
            && (first as usize) < self.get(id).ok_or(StorageError::InvalidHandle)?.len()
        {
            return Ok(Some(first));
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
        self.probe_member(h, key, |_| {})
    }

    // An ordinary miss permits traversal. Integer-indexed misses stop here.
    // Own-only consumers never need to resolve the receiver's prototype.
    #[inline]
    fn probe_member(
        &self,
        h: Handle,
        key: &[u16],
        on_miss: impl FnOnce(&Header),
    ) -> Result<Option<Data<Member>>, StorageError> {
        let head = self.header(h)?;
        if matches!(head.identity, Identity::Memory(_)) {
            match self.numeric_key(h, key)? {
                NumericKey::Ordinary => {}
                NumericKey::Invalid => return Ok(None),
                NumericKey::Element(i) => {
                    let immutable = self.immutable_view(h)?;
                    return Ok(self.indexed_value(h, i)?.map(|v| {
                        let mut d = Data::ordinary(Member::Value(v));
                        if immutable {
                            d.attributes.writable = false;
                            d.attributes.configurable = false;
                        }
                        d
                    }));
                }
            }
        }
        match self.named_member(head, key) {
            Some(data) => self.resolve(data).map(Some),
            None => {
                on_miss(head);
                Ok(None)
            }
        }
    }

    /// A proxy can intercept the key only before the first own descriptor.
    /// Neither a mapped binding nor an indexed element needs its value read.
    pub fn proxy_parent(&self, h: Handle, key: &[u16]) -> Result<Prototype, StorageError> {
        let head = self.header(h)?;
        if (matches!(head.identity, Identity::Memory(_))
            && self.numeric_key(h, key)? != NumericKey::Ordinary)
            || self.named_member(head, key).is_some()
        {
            return Ok(Prototype::Null);
        }
        Ok(self.resolve_parent(head))
    }

    #[inline]
    fn named_member(&self, head: &Header, key: &[u16]) -> Option<Data<Member>> {
        if let Some(ch) = self.character_at(head, key) {
            return Some(ch);
        }
        let fields = &head.fields;
        if key == LENGTH
            && let Some(d) = fields.length()
        {
            return Some(length_descriptor(d));
        }
        fields.get(key).copied()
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
    /// Classify the receiver once. An invalid canonical index still requires
    /// value conversion but cannot write an element.
    pub fn assignment_target(
        &self,
        h: Handle,
        key: &[u16],
    ) -> Result<AssignmentTarget, StorageError> {
        self.classify(h, self.header(h)?, key)
    }

    fn classify(
        &self,
        h: Handle,
        head: &Header,
        key: &[u16],
    ) -> Result<AssignmentTarget, StorageError> {
        if matches!(
            head.identity,
            Identity::Proxy(..) | Identity::RevokedProxy(_)
        ) {
            return Ok(AssignmentTarget::Proxy);
        }
        if head.has(Header::MODULE_NAMESPACE) {
            return Ok(AssignmentTarget::Namespace);
        }
        if matches!(head.identity, Identity::Memory(_)) {
            match self.numeric_key(h, key)? {
                NumericKey::Ordinary => {}
                NumericKey::Invalid => return Ok(AssignmentTarget::Indexed(None)),
                NumericKey::Element(i) => return Ok(AssignmentTarget::Indexed(Some(i))),
            }
        }
        if key == LENGTH && head.fields.length().is_some() {
            return Ok(AssignmentTarget::ArrayLength);
        }
        Ok(AssignmentTarget::Ordinary)
    }

    /// Classify and update the receiver in one borrow. Return exotic targets
    /// to the caller for interception or value conversion.
    /// No physical offset escapes the borrow or crosses a guest callback.
    pub fn assign_receiver(
        &mut self,
        h: Handle,
        key: &[u16],
        value: PropertyValue,
    ) -> Result<OwnAssignment, StorageError> {
        use OwnAssignment::*;
        let head = self.header(h)?;
        match self.classify(h, head, key)? {
            AssignmentTarget::Ordinary => {}
            AssignmentTarget::Namespace => return Ok(Complete(false)),
            AssignmentTarget::Proxy => return Ok(Proxy),
            AssignmentTarget::Indexed(index) => return Ok(Indexed(index)),
            AssignmentTarget::ArrayLength => return Ok(ArrayLength),
        }
        if self.character_at(head, key).is_some() {
            return Ok(Complete(false));
        }
        let Some(i) = head.fields.position(key) else {
            return Ok(Inherited(self.resolve_parent(head)));
        };
        let data = head.fields.data_at(i).ok_or(StorageError::Kind)?;
        match data.value {
            Member::Value(_) => {
                if !data.attributes.writable {
                    return Ok(Complete(false));
                }
                self.validate_member(value)?;
                // header validated the receiver. The intervening descriptor
                // and member checks are read-only and cannot invalidate it.
                let Some(Payload::Object(record)) = &mut self.entries[h.index as usize].payload
                else {
                    return Err(StorageError::Kind);
                };
                let slot = record.0[0]
                    .fields
                    .writable_at(i)
                    .ok_or(StorageError::Kind)?;
                *slot = Member::Value(value);
                Ok(Complete(true))
            }
            Member::Accessor(pair) => Ok(pair.set().map_or(Complete(false), Setter)),
            Member::Mapped { environment, index } => {
                self.resolve(*data)?;
                if !data.attributes.writable {
                    return Ok(Complete(false));
                }
                self.set_cell(environment, 0, index, value, false)
                    .map(Complete)
            }
            Member::Restricted | Member::Deferred { .. } => {
                // Observation can materialize a function or enter a foreign
                // realm. Its result must be installed through a fresh lookup.
                let current = self.observed_member(h, key)?.ok_or(StorageError::Kind)?;
                match current.value {
                    Member::Restricted => Ok(Restricted),
                    Member::Accessor(pair) => Ok(pair.set().map_or(Complete(false), Setter)),
                    Member::Value(_) if !current.attributes.writable => Ok(Complete(false)),
                    Member::Value(_) => self
                        .define_text_key(
                            h,
                            alloc::borrow::Cow::Borrowed(key),
                            Data {
                                value,
                                attributes: current.attributes,
                            },
                            |_, _| false,
                        )
                        .map(Complete),
                    _ => Err(StorageError::Kind),
                }
            }
        }
    }

    pub fn is_module_namespace(&self, h: Handle) -> Result<bool, StorageError> {
        Ok(self.header(h)?.has(Header::MODULE_NAMESPACE))
    }
    pub fn namespace_has(&self, h: Handle, key: &[u16]) -> Result<Option<bool>, StorageError> {
        let head = self.header(h)?;
        Ok(head
            .has(Header::MODULE_NAMESPACE)
            .then(|| head.fields.get(key).is_some()))
    }
    pub fn namespace_key(&self, h: Handle, i: usize) -> Result<Option<&[u16]>, StorageError> {
        let head = self.header(h)?;
        Ok(if head.has(Header::MODULE_NAMESPACE) {
            head.fields.lexical_key(i)
        } else {
            None
        })
    }
    pub fn module_namespace(&mut self) -> Result<Handle, StorageError> {
        let h = self.object()?;
        let head = self.header_mut(h)?;
        head.fields = Properties::lexical();
        head.flags |= Header::MODULE_NAMESPACE;
        head.parent = Parent::Null;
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
        if !head.has(Header::MODULE_NAMESPACE) || head.fields.extensible() {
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
        if !head.has(Header::MODULE_NAMESPACE)
            || !head.fields.extensible()
            || head.fields.get(&key).is_some()
        {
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
        key: impl AsRef<[u16]>,
        environment: Handle,
        index: u8,
    ) -> Result<(), StorageError> {
        let key = key.as_ref();
        let Some(field) = self.header(h)?.fields.get(key) else {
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
        if let Some(old) = self.member(h, &key)?
            && !old.attributes.configurable
        {
            return Ok(old.attributes == attributes
                && (old.value == Member::accessor(get, set)?
                    || old.value == Member::Restricted
                        && self
                            .realm_of(h)?
                            .is_some_and(|r| get == Some(r.thrower) && set == get)));
        }
        let ok = self.install(
            h,
            key,
            Data {
                value: Member::accessor(get, set)?,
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
        if name == LENGTH
            && let Some(n) = self.length(h)?
        {
            if frozen && self.resize_step(h, n.value, false)? != Resize::Complete(true) {
                return Err(StorageError::Kind);
            }
            return Ok(true);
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
            Member::Accessor(pair) => {
                self.define_accessor(h, key, pair.get(), pair.set(), attrs)?
            }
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
    pub fn install_accessor<'a>(
        &mut self,
        h: Handle,
        key: impl Into<alloc::borrow::Cow<'a, [u16]>>,
        method: Handle,
        getter: bool,
        enumerable: bool,
    ) -> Result<bool, StorageError> {
        let key = key.into();
        if !self.is_callable(method)? {
            return Err(StorageError::Kind);
        }
        let (mut get, mut set) = match self.member(h, &key)? {
            Some(Data {
                value: Member::Accessor(pair),
                ..
            }) => pair.methods(),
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
                value: Member::accessor(get, set)?,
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
        if matches!(head.identity, Identity::Memory(_))
            && let Some(count) = self.indexed_length(h)?
        {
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
        if let Identity::Text(Some(id)) = head.identity {
            let len = self.get(id).ok_or(StorageError::InvalidHandle)?.len();
            if index < len {
                return Ok(Some((
                    FieldName::index(index as u32),
                    string::character(self.get(id).ok_or(StorageError::InvalidHandle)?[index]),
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
            .map(|(k, v)| Ok((k, self.resolve(*v)?)))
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
        Ok((0..len).map(FieldName::index).chain(head.fields.keys()))
    }
    pub(super) fn validate_member(&self, v: PropertyValue) -> Result<(), StorageError> {
        match payloads(v) {
            Value::Symbol(id) => {
                self.symbol_description(id)?;
            }
            Value::String(PayloadKind::Small(_))
            | Value::BigInt {
                words: PayloadKind::Small([0, 0]),
                ..
            } => return Err(StorageError::Kind),
            Value::BigInt {
                words: PayloadKind::Unit(..),
                ..
            } => return Err(StorageError::Kind),
            Value::String(PayloadKind::Dynamic(id)) => {
                self.get(id).ok_or(StorageError::InvalidHandle)?;
            }
            Value::BigInt {
                words: PayloadKind::Dynamic(id),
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
        self.define_initial_key(h, alloc::borrow::Cow::Owned(key), data)
    }

    pub fn define_initial_key(
        &mut self,
        h: Handle,
        key: alloc::borrow::Cow<'_, [u16]>,
        data: Data<PropertyValue>,
    ) -> Result<(), StorageError> {
        self.validate_member(data.value)?;
        let field = Data {
            value: Member::Value(data.value),
            attributes: data.attributes,
        };
        if !self.install_descriptor(h, key, field, None::<fn(&Member, &Member) -> bool>)? {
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

    /// Probe an ordinary table once, then require a proven shared layout.
    pub fn layout_candidate(&self, h: Handle, first_pair: bool) -> bool {
        self.header(h).is_ok_and(|head| {
            let fields = &head.fields;
            fields.has_shared_layout()
                || (first_pair && (4..=12).contains(&fields.physical_count()))
        })
    }

    /// Compare the preceding record without retaining any of its values.
    pub fn matching_layout(&self, h: Handle, names: &[&[u16]]) -> Option<crate::SharedLayout> {
        let head = self.header(h).ok()?;
        head.fields.matching_layout(names)
    }

    /// Install scalar fields directly from an immutable register window.
    /// Validate every source before publishing the layout or charging it.
    pub fn initialize_literal_from_slots(
        &mut self,
        h: Handle,
        layout: &crate::SharedLayout,
        slots: &[PropertyValue],
        sources: &[u8],
    ) -> Result<bool, StorageError> {
        let bytes = layout.cost::<Member>();
        if sources.len() != layout.len()
            || bytes > self.available()
            || self.collection_due()
            || bytes >= self.byte_threshold.saturating_sub(self.used())
        {
            return Ok(false);
        }
        #[cfg(test)]
        if self.fail_at.is_some() {
            return Ok(false);
        }
        let head = self.header_mut(h)?;
        if !matches!(head.identity, Identity::Ordinary)
            || head.has_mappings
            || head.has(Header::REALM_GLOBAL | Header::ARGUMENTS | Header::MODULE_NAMESPACE)
            || !head.fields.try_initialize_layout(layout, |i| {
                let value = *slots.get(usize::from(sources[i]))?;
                match value {
                    Value::Number(_) | Value::Boolean(_) | Value::Undefined | Value::Null => {
                        Some(Member::Value(value))
                    }
                    _ => None,
                }
            })?
        {
            return Ok(false);
        }
        self.preflight(bytes)?;
        self.charge(bytes);
        Ok(true)
    }

    /// A literal name need only live for the duration of the definition.
    pub fn create_literal_property(
        &mut self,
        h: Handle,
        key: &[u16],
        value: PropertyValue,
    ) -> Result<bool, StorageError> {
        self.create_literal_with_growth(h, key, value, 0)
    }

    pub fn create_literal_with_growth(
        &mut self,
        h: Handle,
        key: &[u16],
        value: PropertyValue,
        initial: u8,
    ) -> Result<bool, StorageError> {
        // Bypass both compact fields and direct inline descriptor insertion.
        if cfg!(feature = "disable-literal-storage") {
            return self.define_text_key(
                h,
                alloc::borrow::Cow::Borrowed(key),
                Data::ordinary(value),
                |_, _| false,
            );
        }
        // Validate managed references before borrowing the destination.
        // The compact representation traces the same Member::Value entries
        // as a full descriptor table, including self references.
        self.validate_member(value)?;
        {
            let index = self.check(h)?;
            let (entry, reserve) = self.entry_with_budget(index);
            if let Some(Payload::Object(record)) = entry.payload.as_mut() {
                let head = &mut record.0[0];
                if matches!(head.identity, Identity::Ordinary)
                    && !head.has_mappings
                    && !head.has(Header::MODULE_NAMESPACE)
                    && head.fields.length().is_none()
                {
                    let mut bytes = 0;
                    let done = head.fields.define_literal_with_growth(
                        key,
                        Member::Value(value),
                        initial,
                        |name| {
                            bytes = Properties::<Member>::field_cost(name)
                                .ok_or(StorageError::Limit)?;
                            reserve(bytes)
                        },
                    )?;
                    if done {
                        self.charge(bytes);
                    }
                    return Ok(done);
                }
            }
        }
        self.define_text_key(
            h,
            alloc::borrow::Cow::Borrowed(key),
            Data::ordinary(value),
            |_, _| false,
        )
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
        self.define_text_key(h, alloc::borrow::Cow::Owned(key), next, same)
    }

    /// Retain the spelling only if the descriptor creates a new field.
    pub fn define_text_key(
        &mut self,
        h: Handle,
        key: alloc::borrow::Cow<'_, [u16]>,
        next: Data<PropertyValue>,
        same: impl FnOnce(&PropertyValue, &PropertyValue) -> bool,
    ) -> Result<bool, StorageError> {
        self.validate_member(next.value)?;
        let head = self.header(h)?;
        if head.has(Header::MODULE_NAMESPACE) {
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
    fn install<'a>(
        &mut self,
        h: Handle,
        key: impl Into<alloc::borrow::Cow<'a, [u16]>>,
        next: Data<Member>,
        same: impl FnOnce(&Member, &Member) -> bool,
    ) -> Result<bool, StorageError> {
        self.install_descriptor(h, key.into(), next, Some(same))
    }

    // A missing equality policy means that replacement is forbidden.
    fn install_descriptor(
        &mut self,
        h: Handle,
        key: alloc::borrow::Cow<'_, [u16]>,
        next: Data<Member>,
        replace: Option<impl FnOnce(&Member, &Member) -> bool>,
    ) -> Result<bool, StorageError> {
        let mut head = self.header(h)?;
        if matches!(head.identity, Identity::Memory(_)) {
            // A typed element write can commit before reaching the table.
            if replace.is_none() && head.fields.get(&key).is_some() {
                return Ok(false);
            }
            if let Some(done) = self.install_element(h, &key, &next)? {
                return Ok(done);
            }
            head = self.header(h)?;
        }
        if let Some(old) = self.character_at(head, &key) {
            return Ok(matches!(next.value, Member::Value(_))
                && old.attributes.allows(next.attributes, || {
                    replace.is_some_and(|same| same(&old.value, &next.value))
                }));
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
        let admit = |key: &[u16]| {
            cost = Properties::<Member>::field_cost(key).ok_or(StorageError::Limit)?;
            reserve(cost)
        };
        let fields = &mut object.0[0].fields;
        let done = match replace {
            Some(same) => fields.define_checked(key, next, same, admit)?,
            None => fields.initialize_checked(key, next, admit)?,
        };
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
        let global = head.has(Header::REALM_GLOBAL);
        let fields = &mut self.header_mut(h)?.fields;
        let before = fields.bytes();
        if !fields.try_delete(key)? {
            return Ok(false);
        }
        let delta = before - fields.bytes();
        self.reclaim_fields(delta);
        if global
            && let Some(realm) = self.realm_of(h)?
            && let Some(d) = self.own(realm.bindings, key)?
            && d.attributes == Self::GLOBAL_TOMBSTONE
            && matches!(d.value, Value::Boolean(true))
        {
            self.define_text_key(
                realm.bindings,
                alloc::borrow::Cow::Borrowed(key),
                Data {
                    value: Value::Undefined,
                    ..d
                },
                |_, _| false,
            )?;
        }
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
    fn global_identity_requires_multiple_realms_before_inspecting_handles() {
        let mut heap = Heap::new(65536);
        let global = heap.global_object().unwrap();
        let ordinary = heap.object().unwrap();
        let stale = heap.object().unwrap();
        heap.collect(&[global, ordinary]).unwrap();
        // The single-realm caller compares its explicit global. This query
        // is only for objects that may carry a different realm's bindings.
        assert_eq!(heap.is_realm_global(global), Ok(false));
        assert_eq!(heap.is_realm_global(ordinary), Ok(false));
        assert_eq!(heap.is_realm_global(stale), Ok(false));
        // Reproduce the retained slot of a failed realm installation.
        heap.suspended.push(Default::default());
        assert_eq!(heap.is_realm_global(global), Ok(true));
        assert_eq!(heap.is_realm_global(ordinary), Ok(false));
        assert_eq!(
            heap.is_realm_global(stale),
            Err(StorageError::InvalidHandle)
        );
    }

    #[test]
    fn publication_checks_both_owners_and_traces_a_committed_prefix() {
        let mut heap = Heap::new(65536);
        let target = heap.array().unwrap();
        for _ in 0..4 {
            heap.append_element(target, Value::Null).unwrap();
        }
        let source = heap.dense_with_slots(8).unwrap();
        heap.numeric_tail(source).unwrap();
        heap.dense_store(source, 8, Value::Number(-0.)).unwrap();
        let foreign = Heap::new(65536).dense_buffer().unwrap();
        assert_eq!(heap.publish_dense_prefix(target, 0, foreign, 0, 1), 0);
        assert_eq!(heap.publish_dense_prefix(target, 0, target, 0, 1), 0);
        assert_eq!(heap.publish_dense_prefix(target, 0, source, 7, 1), 0);
        assert_eq!(heap.publish_dense_prefix(target, 0, source, 8, 4), 1);
        assert!(
            matches!(heap.load_index(target, 0), Ok(Some(Value::Number(n))) if n.is_sign_negative())
        );
        let child = heap.object().unwrap();
        heap.dense_store(source, 9, Value::Object(child)).unwrap();
        heap.dense_store(source, 10, Value::Boolean(true)).unwrap();
        let fixed = Data {
            value: Value::Null,
            attributes: crate::Attributes::FROZEN,
        };
        assert!(heap.define(target, vec![50], fixed, |_, _| true).unwrap());
        let before = heap.used();
        assert_eq!(heap.publish_dense_prefix(target, 0, source, 8, 4), 2);
        assert_eq!(heap.used(), before);
        assert_eq!(heap.load_index(target, 2).unwrap(), Some(Value::Null));
        assert_eq!(heap.collect(&[target]).unwrap().live_entries, 2);
        assert_eq!(
            heap.load_index(target, 1).unwrap(),
            Some(Value::Object(child))
        );
        assert_eq!(heap.publish_dense_prefix(target, 0, source, 8, 1), 0);
    }

    #[test]
    fn dense_index_proof_expires_on_owner_or_length_change() {
        let mut heap = Heap::new(1 << 20);
        let a = heap.array().unwrap();
        let b = heap.array().unwrap();
        for owner in [a, b] {
            for _ in 0..4 {
                assert!(heap.append_element(owner, Value::Null).unwrap());
            }
        }
        let before = heap.used();
        {
            let mut writes = heap.indexed_writes();
            assert!(writes.store(a, 3, 1.).unwrap());
            assert!(matches!(writes.mode, WriteMode::Dense(_, 4)));
            assert!(writes.store(a, 0, 2.).unwrap());
            assert!(writes.store(b, 0, 3.).unwrap());
            assert!(matches!(writes.mode, WriteMode::Direct));
        }
        assert_eq!(heap.used(), before);
        assert_eq!(heap.load_index(a, 0).unwrap(), Some(Value::Number(2.)));
        assert_eq!(heap.load_index(b, 0).unwrap(), Some(Value::Number(3.)));
        {
            let mut writes = heap.indexed_writes();
            assert!(writes.store(a, 1, 4.).unwrap());
            assert!(writes.store(a, 4, 5.).unwrap());
            assert!(matches!(writes.mode, WriteMode::Direct));
        }
        assert!(heap.used() > before);
        assert_eq!(heap.length(a).unwrap().unwrap().value, 5);
        assert_eq!(heap.load_index(a, 4).unwrap(), Some(Value::Number(5.)));
    }

    #[test]
    fn recycled_objects_have_no_live_edges_or_descriptors() {
        let mut heap = Heap::new(1 << 20);
        let root = heap.object().unwrap();
        let baseline = heap.used();
        for _ in 0..64 {
            heap.object().unwrap();
        }
        heap.collect(&[root]).unwrap();
        assert_eq!(heap.recycled_object_bytes(), 0);
        assert_eq!(heap.set_object_reuse(33), Err(StorageError::Limit));
        heap.set_object_reuse(32).unwrap();
        let mut old = Vec::new();
        for _ in 0..100 {
            let a = heap.array().unwrap();
            heap.set_prototype(a, Prototype::Null).unwrap();
            heap.append_element(a, Value::Object(root)).unwrap();
            heap.prevent_extensions(a).unwrap();
            old.push(a);
        }
        heap.collect(&[root]).unwrap();
        assert_eq!(heap.used(), baseline);
        assert_eq!(
            heap.recycled.len(),
            if cfg!(feature = "disable-object-pool") {
                0
            } else {
                32
            }
        );
        assert!(heap.recycled_object_bytes() < heap.limit / 64);
        for _ in 0..32 {
            let h = heap.object().unwrap();
            assert!(heap.extensible(h).unwrap());
            assert_eq!(heap.length(h).unwrap(), None);
            assert_eq!(heap.keys(h).unwrap().count(), 0);
            assert_eq!(
                heap.header(h).unwrap().parent.resolve(h.owner),
                Prototype::Intrinsic
            );
            assert!(
                heap.create_data_property(h, vec![120], Value::Boolean(true))
                    .unwrap()
            );
        }
        assert!(heap.recycled.is_empty());
        for stale in old {
            assert_eq!(heap.length(stale), Err(StorageError::InvalidHandle));
        }
        heap.collect(&[]).unwrap();
        assert_eq!(heap.used(), 0);
        assert!(heap.recycled_object_bytes() != 0);
        heap.set_object_reuse(0).unwrap();
        assert_eq!(heap.recycled_object_bytes(), 0);
    }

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
                let Value::String(PayloadKind::Dynamic(label)) =
                    payloads(heap.own(f, &b"name".map(u16::from)).unwrap().unwrap().value)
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
    fn numeric_creation_matches_decimal_keys_and_quota() {
        let mut direct = Heap::new(1 << 16);
        let mut named = Heap::new(1 << 16);
        let a = direct.array().unwrap();
        let b = named.array().unwrap();
        for i in [0u32, 2, 1, 10, 100, 2, u32::MAX - 1, u32::MAX] {
            let value = Value::Number(i as f64);
            let key = FieldName::index(i);
            assert_eq!(
                direct.create_index_property(a, i, value),
                named.create_data_property(b, key.to_vec(), value)
            );
            assert_eq!(direct.used(), named.used());
            assert_eq!(direct.length(a), named.length(b));
            assert_eq!(direct.own(a, &key), named.own(b, &key));
        }
        let before = direct.used();
        direct.limit = before;
        assert_eq!(
            direct.create_index_property(a, 12, Value::Null),
            Err(StorageError::Limit)
        );
        assert_eq!(direct.used(), before);
        assert!(direct.own(a, &FieldName::index(12)).unwrap().is_none());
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
    fn private_slots_validate_values_and_keep_failed_insertions_atomic() {
        let mut heap = Heap::new(1 << 16);
        let a = heap.array().unwrap();
        let foreign = Heap::new(1 << 16).object().unwrap();
        assert!(heap.store_array_slot(a, 4, Value::Number(1.)).unwrap());
        let used = heap.used();
        heap.limit = used;
        assert_eq!(
            heap.store_array_slot(a, 2, Value::Null),
            Err(StorageError::Limit)
        );
        assert_eq!(heap.direct_index(a, 2).unwrap(), None);
        assert_eq!(
            heap.store_array_slot(a, 4, Value::Object(foreign)),
            Err(StorageError::InvalidHandle)
        );
        assert_eq!(heap.direct_index(a, 4).unwrap(), Some(Value::Number(1.)));
        assert!(heap.store_array_slot(a, 4, Value::Number(42.)).unwrap());
        assert_eq!(heap.used(), used);
        assert_eq!(heap.length(a).unwrap().unwrap().value, 5);
        assert_eq!(heap.direct_index(a, 4).unwrap(), Some(Value::Number(42.)));
    }

    #[test]
    fn compact_parents_preserve_owner_generation_and_object_flags() {
        let mut heap = Heap::new(1 << 16);
        heap.set_object_reuse(2).unwrap();
        let foreign = Heap::new(1 << 16).object().unwrap();
        let parent = heap.object().unwrap();
        let child = heap.arguments_object().unwrap();
        assert!(heap.set_prototype(child, Prototype::Link(parent)).unwrap());
        assert_eq!(
            heap.set_prototype(child, Prototype::Link(foreign)),
            Err(StorageError::InvalidHandle)
        );
        assert_eq!(heap.collect(&[child]).unwrap().live_entries, 2);
        assert_eq!(heap.prototype(child).unwrap(), Prototype::Link(parent));
        assert!(heap.is_arguments(child).unwrap());
        assert!(heap.set_prototype(child, Prototype::Null).unwrap());
        assert_eq!(heap.collect(&[child]).unwrap().live_entries, 1);
        let fresh = heap.object().unwrap();
        assert_eq!(
            heap.set_prototype(child, Prototype::Link(parent)),
            Err(StorageError::InvalidHandle)
        );
        assert_eq!(heap.prototype(child).unwrap(), Prototype::Null);
        assert_eq!(heap.prototype(fresh).unwrap(), Prototype::Intrinsic);
        heap.collect(&[]).unwrap();
        for _ in 0..2 {
            let h = heap.object().unwrap();
            assert_eq!(heap.header(h).unwrap().flags, 0);
            assert_eq!(heap.prototype(h).unwrap(), Prototype::Intrinsic);
        }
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
    fn empty_array_refill_preserves_small_buffers_and_rebuilds_large_ones() {
        for count in [8, 4096] {
            let mut heap = Heap::new(1 << 20);
            let h = heap.array().unwrap();
            for _ in 0..count {
                assert!(heap.append_element(h, Value::Null).unwrap());
            }
            let capacity = heap.header(h).unwrap().fields.field_capacity_bytes();
            assert_eq!(heap.remove_index_tail(h, 0, count).unwrap(), count);
            heap.collect(&[h]).unwrap();
            let retained = heap.header(h).unwrap().fields.field_capacity_bytes();
            assert_eq!(retained, if count == 8 { capacity } else { 0 });
            assert!(heap.append_element(h, Value::Number(42.)).unwrap());
            assert_eq!(heap.direct_index(h, 0).unwrap(), Some(Value::Number(42.)));
        }
    }

    #[test]
    fn empty_array_buffer_is_reused_until_successful_collection() {
        let mut heap = Heap::new(1 << 20);
        let h = heap.array().unwrap();
        let capacity = |heap: &Heap| heap.header(h).unwrap().fields.field_capacity_bytes();
        for _ in 0..4096 {
            assert!(heap.append_element(h, Value::Null).unwrap());
        }
        let large = capacity(&heap);
        assert!(large > 65536);
        heap.collect(&[h]).unwrap();
        assert_eq!(capacity(&heap), large);
        assert_eq!(heap.remove_index_tail(h, 0, 4096).unwrap(), 4096);
        assert!(heap.append_element(h, Value::Null).unwrap());
        assert_eq!(capacity(&heap), large);
        assert_eq!(heap.remove_index_tail(h, 0, 1).unwrap(), 1);
        heap.resize_step(h, 123, false).unwrap();
        let before = heap.length(h).unwrap();
        let charge = heap.used();
        assert_eq!(heap.collect_with_work(&[h], 0), Err(StorageError::Work));
        assert_eq!(capacity(&heap), large);
        heap.collect(&[h]).unwrap();
        assert_eq!(capacity(&heap), 0);
        assert_eq!(heap.length(h).unwrap(), before);
        assert_eq!(heap.used(), charge);
        assert!(!heap.append_element(h, Value::Null).unwrap());
    }

    #[test]
    fn indexed_literal_rejects_bad_sources_before_installation() {
        let mut heap = Heap::new(1 << 20);
        let h = heap.object().unwrap();
        let mut builder = crate::LiteralLayout::default();
        for k in 97..101 {
            assert!(builder.push(&[k]));
        }
        let layout = builder.seal();
        let slots = [Value::Null, Value::Number(42.), Value::Object(h)];
        let before = heap.used();
        for sources in [&[0, 1][..], &[1, 0, 1, 255], &[1, 1, 0, 2]] {
            assert!(
                !heap
                    .initialize_literal_from_slots(h, &layout, &slots, sources)
                    .unwrap()
            );
            assert_eq!(heap.used(), before);
            assert_eq!(heap.header(h).unwrap().fields.physical_count(), 0);
        }
        assert!(
            heap.initialize_literal_from_slots(h, &layout, &slots, &[1, 0, 0, 1])
                .unwrap()
        );
        for (key, index) in (97..101).zip([1, 0, 0, 1]) {
            assert_eq!(heap.own(h, &[key]).unwrap().unwrap().value, slots[index]);
        }
        assert_eq!(heap.used(), before + layout.cost::<Member>());
    }

    #[test]
    fn shared_literal_capacity_keeps_logical_charges() {
        extern crate std;
        for n in [4u16, 8, 12] {
            let mut builder = crate::LiteralLayout::default();
            let mut ordinary = Properties::<Member>::default();
            for i in 0..n {
                let k = [97 + i];
                assert!(builder.push(&k));
                ordinary
                    .define_literal_checked(&k, Member::Value(Value::Null), |_| {
                        Ok::<_, StorageError>(())
                    })
                    .unwrap();
            }
            let layout = builder.seal();
            let mut p = Properties::<Member>::default();
            p.initialize_layout(&layout, |_| Member::Value(Value::Null))
                .unwrap();
            assert_eq!(p.bytes(), ordinary.bytes());
            assert_eq!(p.bytes(), layout.cost::<Member>());
            let compact = p.field_capacity_bytes();
            let old_stride = if n <= 8 && usize::BITS >= 64 {
                ordinary.field_capacity_bytes() / usize::from(n)
            } else {
                Properties::<Member>::field_cost(&[]).unwrap()
            };
            std::println!(
                "fields={n} independent={} shared={compact} metadata={}",
                old_stride * usize::from(n),
                size_of::<crate::LiteralLayout>()
            );
            assert!(compact < old_stride * usize::from(n));
        }
    }

    #[test]
    fn compact_literal_growth_preserves_charges_and_reuse() {
        let mut baseline = None;
        for initial in [4, 0, 1, 2, 3, u8::MAX] {
            let mut heap = Heap::new(1 << 20);
            heap.set_object_reuse(1).unwrap();
            let h = heap.object().unwrap();
            let key = [120];
            assert!(
                heap.create_literal_with_growth(h, &key, Value::Null, initial)
                    .unwrap()
            );
            let capacity = heap.header(h).unwrap().fields.field_capacity_bytes();
            let used = heap.used();
            let (bytes, charge) = *baseline.get_or_insert((capacity, used));
            assert_eq!(used, charge);
            let fields = match initial {
                0 if cfg!(target_pointer_width = "64")
                    && !cfg!(feature = "disable-literal-storage") =>
                {
                    2
                }
                1..=3 if !cfg!(feature = "disable-literal-storage") => initial,
                _ => 4,
            };
            assert_eq!(capacity, bytes / 4 * usize::from(fields));
            #[cfg(all(target_pointer_width = "64", not(feature = "disable-literal-storage")))]
            assert!(
                capacity < usize::from(fields) * Properties::<Member>::field_cost(&[]).unwrap()
            );
            assert!(
                heap.create_literal_property(h, &key, Value::Number(41.))
                    .unwrap()
            );
            assert_eq!(heap.used(), used);
            assert!(
                heap.create_literal_property(h, &[121], Value::Number(1.))
                    .unwrap()
            );
            assert_eq!(
                heap.own(h, &key).unwrap().unwrap().value,
                Value::Number(41.)
            );
            heap.collect(&[]).unwrap();
            let fresh = heap.object().unwrap();
            assert!(heap.own(fresh, &key).unwrap().is_none());
            assert!(heap.own(fresh, &[121]).unwrap().is_none());
        }
    }

    #[test]
    fn compact_fields_trace_managed_values_and_reject_stale_handles() {
        let mut heap = Heap::new(65536);
        let parent = heap.object().unwrap();
        let child = heap.object().unwrap();
        let text = heap.insert(vec![65]).unwrap();
        let string = Value::String(PayloadKey::Dynamic(text));
        assert!(
            heap.create_literal_property(parent, &[97], Value::Object(child))
                .unwrap()
        );
        assert!(heap.create_literal_property(parent, &[98], string).unwrap());
        assert!(
            heap.create_literal_property(child, &[99], Value::Object(parent))
                .unwrap()
        );
        heap.collect(&[parent]).unwrap();
        assert_eq!(heap.get(text), Some(&[65][..]));
        assert_eq!(
            heap.direct_value(child, &[99]).unwrap(),
            Some(Value::Object(parent))
        );
        assert!(
            heap.create_literal_property(parent, &[97], Value::Null)
                .unwrap()
        );
        assert!(
            heap.create_literal_property(parent, &[98], Value::Null)
                .unwrap()
        );
        heap.collect(&[parent]).unwrap();
        for value in [Value::Object(child), string] {
            assert_eq!(
                heap.create_literal_property(parent, &[97], value),
                Err(StorageError::InvalidHandle)
            );
            assert_eq!(heap.direct_value(parent, &[97]).unwrap(), Some(Value::Null));
        }
    }

    #[test]
    fn literal_fields_preserve_quota_on_retry_and_overwrite() {
        let mut heap = Heap::new(65536);
        let h = heap.object().unwrap();
        let key = [0xd800, 120];
        let initial = heap.used();
        heap.limit = initial;
        assert_eq!(
            heap.create_literal_property(h, &key, Value::Null),
            Err(StorageError::Limit)
        );
        heap.limit = 65536;
        heap.fail_at = Some(0);
        assert_eq!(
            heap.create_literal_property(h, &key, Value::Boolean(true)),
            Err(StorageError::Allocation)
        );
        assert_eq!(heap.used(), initial);
        assert_eq!(heap.own(h, &key).unwrap(), None);
        heap.fail_at = None;
        assert!(
            heap.create_literal_property(h, &key, Value::Number(1.))
                .unwrap()
        );
        let charged = heap.used();
        heap.limit = charged;
        heap.fail_at = Some(0);
        assert!(
            heap.create_literal_property(h, &key, Value::Number(42.))
                .unwrap()
        );
        assert_eq!(heap.used(), charged);
        assert_eq!(
            heap.direct_value(h, &key).unwrap(),
            Some(Value::Number(42.))
        );
        assert!(heap.delete(h, &key).unwrap());
        assert_eq!(heap.used(), initial);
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
