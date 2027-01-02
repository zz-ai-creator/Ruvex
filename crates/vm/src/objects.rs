//! Primitive key conversion and ordinary data operations on the task heap.
//! A callback returns to dispatch before any guest code runs. A missing capability is a distinct exit.
use super::{Exception, Failure, Feature, Key, Slot, property, text, view};
use alloc::{borrow::Cow, vec::Vec};
use ruvex_bytecode::Op;
use ruvex_heap::{Data, Handle, Heap, Member, MemoryRead, Prototype};
use ruvex_value::Value;
const TYPE: Failure = Failure::Thrown(Exception::TypeError);
const COERCE: Failure = Failure::Unsupported(Feature::ObjectCoercion);
const PROTOTYPE: Failure = Failure::Unsupported(Feature::ObjectPrototype);

mod arrays;
mod home;
mod primitive;
mod symbols;
pub(super) use primitive::{Conversion, Hint};
pub(crate) use symbols::lookup_symbol;
fn spelled(key: &[u16], name: &str) -> bool {
    key.iter().copied().eq(name.encode_utf16())
}
pub(super) fn intrinsic(key: &[u16]) -> bool {
    [
        "constructor",
        "hasOwnProperty",
        "isPrototypeOf",
        "propertyIsEnumerable",
        "toLocaleString",
        "toString",
        "valueOf",
        "__proto__",
        "__defineGetter__",
        "__defineSetter__",
        "__lookupGetter__",
        "__lookupSetter__",
    ]
    .into_iter()
    .any(|name| key.len() == name.len() && spelled(key, name))
}

/// Only a library continuation can request delivery of an abrupt guest
/// completion. Its payload uses the normal traced callback reply slot.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Catch {
    #[default]
    Off,
    Armed,
    Value,
    Builtin(Exception),
}

pub(super) const PROXY_REPLY: u8 = u8::MAX;

#[derive(Clone, Copy, Default)]
pub(super) struct PropertyState {
    pub catch: Catch,
    pub cursor: usize,
    pub native_phase: u8,
    pub converting_key: bool,
    pub checking_presence: bool,
    pub saved: Option<Slot>,
    pub native_length: u64,
    pub resize: Option<u32>,
    pub(super) conversion: Conversion,
    pub keys: Option<Handle>,
    pub prototype: Option<Handle>,
    ready: bool,
    pub value: Option<Slot>,
}
#[derive(Clone, Copy)]
pub(super) struct Invoke {
    pub method: Handle,
    pub argument: Argument,
}
/// Ordinary callbacks carry an explicit receiver. A reduction always uses
/// undefined, so its four actuals fit in the same space as a visitor.
#[derive(Clone, Copy)]
pub(super) enum Argument {
    Get(Slot),
    Set(Slot, Slot),
    Pass(Slot, Slot),
    Construct([Slot; 3], u8),
    Pair(Slot, [Slot; 2]),
    Visit(Slot, [Slot; 3]),
    Four(Slot, [Slot; 4]),
    Fold([Slot; 4]),
}
impl Argument {
    pub fn receiver(&self) -> Slot {
        match self {
            Self::Get(v)
            | Self::Set(v, _)
            | Self::Pass(v, _)
            | Self::Pair(v, _)
            | Self::Visit(v, _)
            | Self::Four(v, _) => *v,
            Self::Fold(_) | Self::Construct(..) => Value::Undefined,
        }
    }
    pub fn values(&self) -> &[Slot] {
        match self {
            Self::Get(_) => &[],
            Self::Pass(_, v) | Self::Set(_, v) => core::slice::from_ref(v),
            Self::Construct(v, n) => &v[..usize::from(*n)],
            Self::Pair(_, values) => values,
            Self::Visit(_, values) => values,
            Self::Fold(values) | Self::Four(_, values) => values,
        }
    }
    pub fn returns_value(&self) -> bool {
        !matches!(self, Self::Set(..))
    }
}
pub(super) enum Found {
    InvalidIndex(Handle),
    Accessor {
        get: Option<Handle>,
        set: Option<Handle>,
    },
    Data(Handle, Data<Slot>),
    Intrinsic,
    Restricted,
    Absent,
}
#[inline]
pub(super) fn canonical_index(n: f64) -> bool {
    let i = n as u32;
    i != u32::MAX && f64::from(i) == n
}

/// A task-local, direct-mapped cache of candidate field positions.
/// Entries contain no heap references and grant no access on their own.
pub(super) struct FieldHints {
    offsets: [u16; 64],
    cursor: u32,
    pub(super) plans: alloc::vec::Vec<super::initialization::LiteralPlan>,
}

impl FieldHints {
    pub(super) const EMPTY: Self = Self {
        offsets: [0; 64],
        cursor: 0,
        plans: alloc::vec::Vec::new(),
    };

    #[inline]
    pub(super) fn index_cursor(&mut self) -> &mut u32 {
        &mut self.cursor
    }

    // Reconstructed short names should hit the same slot across allocations.
    // Bound the work on long strings and never retain a key or a receiver.
    #[inline]
    fn dynamic(&mut self, key: Key, text: &[u16]) -> &mut u16 {
        self.at(match key.kind() {
            ruvex_heap::PayloadKind::Dynamic(_) if text.len() <= 10 => {
                text.iter().fold(0u16, |hash, &unit| {
                    hash.wrapping_mul(11)
                        .wrapping_add(unit ^ (unit >> 6) ^ (unit >> 12))
                })
            }
            ruvex_heap::PayloadKind::Dynamic(id) => id.cache_hint(),
            ruvex_heap::PayloadKind::Unit(..) => text[0],
            ruvex_heap::PayloadKind::Empty => 0,
            _ => unreachable!(),
        })
    }

    #[inline]
    pub(super) fn offset(&self, literal: u16) -> &u16 {
        &self.offsets[usize::from(literal) % self.offsets.len()]
    }
    #[inline]
    pub(super) fn at(&mut self, literal: u16) -> &mut u16 {
        let index = usize::from(literal) % self.offsets.len();
        &mut self.offsets[index]
    }
}

// A borrowed dynamic key cannot survive a mutable heap access.
const SHORT_KEY: usize = 32;

/// Only existing writable data or an integer-indexed own store can
/// bypass the ordinary assignment protocol.
#[inline]
pub(super) fn store_direct(
    heap: &mut Heap,
    hints: &mut FieldHints,
    program: &crate::Code<'_>,
    global: Option<Handle>,
    base: Slot,
    key: Slot,
    value: Slot,
) -> Result<bool, Failure> {
    if !super::shortcuts::DIRECT {
        return Ok(false);
    }
    let Value::Object(h) = base else {
        return Ok(false);
    };
    if global == Some(h) {
        return Ok(false);
    }
    Ok(match key {
        Value::String(raw) if raw.literal().is_some() => {
            let k = raw.literal().unwrap();
            let slot = usize::from(*hints.at(k));
            if let Some(layout) = hints.plans.first().and_then(|p| p.guard(k, slot))
                && heap.store_shared_slot(h, layout, slot, value)?
            {
                return Ok(true);
            }
            heap.replace_hint(
                h,
                program.text(k).expect("verified property name"),
                value,
                hints.at(k),
            )?
        }
        Value::String(k) => {
            if heap.is_realm_global(h)? {
                return Ok(false);
            }
            match k.kind() {
                ruvex_heap::PayloadKind::Dynamic(id) => {
                    heap.assign_dynamic_with(h, id, value, |key| hints.dynamic(k, key))?
                }
                ruvex_heap::PayloadKind::Empty => heap.replace_hint(h, &[], value, hints.at(0))?,
                ruvex_heap::PayloadKind::Unit(..) => {
                    let key = [text::string(k, program, heap)[0]];
                    heap.replace_hint(h, &key, value, hints.at(key[0]))?
                }
                ruvex_heap::PayloadKind::Small(_) | ruvex_heap::PayloadKind::Literal(_) => {
                    unreachable!()
                }
            }
        }
        Value::Number(n) if canonical_index(n) => {
            heap.store_index_direct(h, n as u32, value, |heap| {
                let Value::BigInt { negative, words } = view(&value, program, heap) else {
                    unreachable!()
                };
                super::integer::low_bits(negative, words)
            })?
        }
        _ => false,
    })
}

/// A string or integral index can select stored data without conversion.
/// Accessors and deferred methods use ordinary lookup.
#[inline]
pub(super) fn read_direct(
    heap: &Heap,
    hints: &mut FieldHints,
    program: &crate::Code<'_>,
    global: Option<Handle>,
    base: Slot,
    index: Slot,
) -> Result<Option<Slot>, Failure> {
    if !super::shortcuts::DIRECT {
        return Ok(None);
    }
    // Primitive string length is an own, non-configurable data property.
    // Do not coerce computed keys or bypass exotic behavior on wrappers.
    if let (Value::String(value), Value::String(key)) = (base, index) {
        let name = text::string(key, program, heap);
        if name == ruvex_heap::LENGTH {
            return Ok(Some(Value::Number(
                text::string(value, program, heap).len() as f64,
            )));
        }
        // A non-index name cannot shadow a UTF-16 element. Revalidate the
        // descriptor on the active realm's prototype, never the method name.
        if let ruvex_heap::PayloadKind::Literal(id) = key.kind()
            && !matches!(name.first(), Some(48..=57))
            && let Some(realm) = heap.realm()
        {
            return Ok(heap.load_literal(realm.string, name, hints.at(id), global)?);
        }
    }
    let Value::Object(h) = base else {
        return Ok(None);
    };
    if global == Some(h) {
        return Ok(None);
    }
    match index {
        Value::String(raw) if raw.literal().is_some() => {
            let k = raw.literal().unwrap();
            let key = program.text(k).expect("verified property name");
            let value = heap.load_literal(h, key, hints.at(k), global)?;
            if super::shortcuts::MISS
                && value.is_none()
                && heap.pristine_record_miss(h, key)?
                && !intrinsic(key)
            {
                return Ok(Some(Value::Undefined));
            }
            Ok(value)
        }
        Value::String(k) => {
            if heap.is_realm_global(h)? {
                return Ok(None);
            }
            let key = text::string(k, program, heap);
            Ok(heap.load_literal(h, key, hints.dynamic(k, key), global)?)
        }
        Value::Number(n) if canonical_index(n) => {
            let index = n as u32;
            let value = heap.load_index_cursor(h, index, hints.index_cursor())?;
            if super::shortcuts::MISS && value.is_none() && heap.pristine_index_miss(h, index)? {
                return Ok(Some(Value::Undefined));
            }
            Ok(value)
        }
        _ => Ok(None),
    }
}

pub(super) fn lookup(
    heap: &mut Heap,
    library: Option<&'static super::services::Library>,
    names: Option<Handle>,
    global: Option<Handle>,
    h: Handle,
    key: &[u16],
) -> Result<Found, Failure> {
    walk(heap, library, names, global, h, key, false)?.ok_or(PROTOTYPE)
}

// None hands the original request to Reflect at the first proxy. Resolve
// each preceding descriptor once and retain the original receiver.
pub(super) fn walk(
    heap: &mut Heap,
    library: Option<&'static super::services::Library>,
    names: Option<Handle>,
    global: Option<Handle>,
    mut h: Handle,
    key: &[u16],
    intercept: bool,
) -> Result<Option<Found>, Failure> {
    loop {
        // A global can occur anywhere on the chain. The binding table
        // stores the value, but the observable property belongs to h.
        if (global == Some(h) || heap.is_realm_global(h)?)
            && let Some((_, data)) = super::names::global_data(heap, library, names, h, key)?
        {
            return Ok(Some(Found::Data(h, data)));
        }
        use ruvex_heap::MemberStep;
        let parent = match heap.observed_step(h, key)? {
            MemberStep::InvalidIndex => return Ok(Some(Found::InvalidIndex(h))),
            MemberStep::Inherited(parent) => parent,
            MemberStep::Own(data) => {
                return Ok(Some(match data.value {
                    Member::Value(value) => Found::Data(
                        h,
                        Data {
                            value,
                            attributes: data.attributes,
                        },
                    ),
                    Member::Restricted => Found::Restricted,
                    Member::Deferred { .. } | Member::Mapped { .. } => {
                        unreachable!("heap resolves mapped values")
                    }
                    Member::Accessor(pair) => Found::Accessor {
                        get: pair.get(),
                        set: pair.set(),
                    },
                }));
            }
        };
        match parent {
            Prototype::Link(parent) => {
                if intercept && heap.is_proxy(parent)? {
                    return Ok(None);
                }
                h = parent;
            }
            Prototype::Null => return Ok(Some(Found::Absent)),
            Prototype::Intrinsic => return intrinsic_member(heap, h, key).map(Some),
        }
    }
}

fn intrinsic_member(heap: &Heap, h: Handle, key: &[u16]) -> Result<Found, Failure> {
    // Implicit callable members exist only on the intrinsic link.
    if heap.realm().is_none() && heap.is_callable(h)? {
        if spelled(key, "caller") || spelled(key, "arguments") {
            return Ok(Found::Restricted);
        }
        if ["call", "bind", "apply"].iter().any(|s| spelled(key, s)) {
            return Ok(Found::Intrinsic);
        }
    }
    Ok(
        if intrinsic(key) || (heap.length(h)?.is_some() && arrays::method(key)) {
            Found::Intrinsic
        } else {
            Found::Absent
        },
    )
}

fn prototype(heap: &mut Heap, h: Handle, value: Slot) -> Result<bool, Failure> {
    Ok(match value {
        Value::Object(next) => heap.set_prototype(h, Prototype::Link(next))?,
        Value::Null => heap.set_prototype(h, Prototype::Null)?,
        _ => true,
    })
}

fn change(
    access: &mut Access<'_>,
    global: Option<Handle>,
    op: Op,
    h: Handle,
    key: Cow<'_, [u16]>,
    value: Slot,
    request: Option<(Slot, &mut PropertyState)>,
) -> Result<bool, Failure> {
    let heap = &mut *access.heap;
    let mut next = Data::ordinary(value);
    if op == Op::ClassMethod {
        next.attributes.enumerable = false;
        return Ok(heap.define_text_key(h, key, next, |_, _| false)?);
    }
    if matches!(
        op,
        Op::Getter | Op::Setter | Op::ClassGetter | Op::ClassSetter
    ) {
        let Value::Object(method) = value else {
            return Err(TYPE);
        };
        if !heap.is_callable(method)? {
            return Err(TYPE);
        }
        return Ok(heap.install_accessor(
            h,
            key,
            method,
            matches!(op, Op::Getter | Op::ClassGetter),
            matches!(op, Op::Getter | Op::Setter),
        )?);
    }
    let outcome = heap.assign_receiver(h, &key, value)?;
    finish_assignment(
        access,
        global,
        h,
        key,
        value,
        request.map(|(index, state)| (op, index, state)),
        outcome,
    )
}

fn finish_assignment(
    access: &mut Access<'_>,
    global: Option<Handle>,
    h: Handle,
    key: Cow<'_, [u16]>,
    value: Slot,
    request: Option<(Op, Slot, &mut PropertyState)>,
    outcome: ruvex_heap::OwnAssignment,
) -> Result<bool, Failure> {
    use ruvex_heap::OwnAssignment;
    let heap = &mut *access.heap;
    let pending = &mut *access.invoke;
    let found = match outcome {
        OwnAssignment::Proxy | OwnAssignment::Indexed(_) | OwnAssignment::ArrayLength => {
            return Err(PROTOTYPE);
        }
        OwnAssignment::Complete(done) => return Ok(done),
        OwnAssignment::Restricted => Found::Restricted,
        OwnAssignment::Setter(method) => Found::Accessor {
            get: None,
            set: Some(method),
        },
        OwnAssignment::Inherited(parent) => match parent {
            Prototype::Link(parent) => {
                let found = if request.is_some() && heap.is_proxy(parent)? {
                    None
                } else {
                    walk(
                        heap,
                        access.library,
                        access.names,
                        global,
                        parent,
                        &key,
                        request.is_some(),
                    )?
                };
                let Some(found) = found else {
                    let (op, index, state) = request.ok_or(PROTOTYPE)?;
                    access.proxy_set(op, h, index, value, state)?;
                    return Ok(true);
                };
                found
            }
            Prototype::Null => Found::Absent,
            Prototype::Intrinsic => intrinsic_member(heap, h, &key)?,
        },
    };
    match found {
        Found::Restricted => return Err(TYPE),
        Found::Accessor { set, .. } => {
            let Some(method) = set else { return Ok(false) };
            *pending = Some(Invoke {
                method,
                argument: Argument::Set(Value::Object(h), value),
            });
            return Ok(true);
        }
        Found::InvalidIndex(owner) => return Ok(!heap.immutable_view(owner)?),
        Found::Data(_, data) if !data.attributes.writable => return Ok(false),
        Found::Intrinsic if spelled(&key, "__proto__") => {
            // A rejected prototype change throws from the setter itself,
            // even for an assignment outside strict code.
            if !prototype(heap, h, value)? {
                return Err(TYPE);
            }
            return Ok(true);
        }
        _ => {}
    }
    // All operations in this path either install a configurable descriptor
    // or replace a writable value. Neither requires comparing frozen data.
    Ok(heap.define_text_key(h, key, Data::ordinary(value), |_, _| false)?)
}

pub(super) struct Access<'a> {
    pub library: Option<&'static super::services::Library>,
    pub program: &'a crate::Code<'a>,
    pub heap: &'a mut Heap,
    pub global: Option<Handle>,
    pub names: Option<Handle>,
    pub read_key: &'a mut Vec<u16>,
    pub work: &'a mut u64,
    pub invoke: &'a mut Option<Invoke>,
}
impl<'program> Access<'program> {
    fn element_value(&mut self, h: Handle, value: Slot) -> Result<Slot, Failure> {
        let kind = self.heap.element(h)?.ok_or(TYPE)?;
        if kind.bigint() {
            let bits = super::integer::bits64(
                view(&value, self.program, self.heap),
                self.work,
                self.heap.available(),
            )?;
            Ok(kind.decode(bits))
        } else {
            Ok(Value::Number(self.number(value)?))
        }
    }

    fn temporary_key<'a>(
        &mut self,
        index: Slot,
        scratch: &'a mut [u16; SHORT_KEY],
    ) -> Result<Cow<'a, [u16]>, Failure>
    where
        'program: 'a,
    {
        if !cfg!(feature = "disable-literal-key")
            && let Value::String(ruvex_heap::PayloadKind::Literal(id)) = ruvex_heap::payloads(index)
        {
            return Ok(Cow::Borrowed(
                self.program.text(id).expect("verified property name"),
            ));
        }
        if matches!(index, Value::Object(_)) {
            return Err(COERCE);
        }
        Ok(text::temporary_key(
            view(&index, self.program, self.heap),
            self.work,
            self.heap.available(),
            scratch,
            &mut Vec::new(),
        )?)
    }

    fn key(&mut self, index: Slot) -> Result<Vec<u16>, Failure> {
        if !cfg!(feature = "disable-literal-key")
            && let Value::String(ruvex_heap::PayloadKind::Literal(id)) = ruvex_heap::payloads(index)
        {
            return copy_key(self.program.text(id).expect("verified property name"));
        }
        if matches!(index, Value::Object(_)) {
            return Err(COERCE);
        }
        Ok(text::key_units(
            view(&index, self.program, self.heap),
            self.work,
            self.heap.available(),
        )?)
    }
    /// If getters can run, snapshot only the key list before the first
    /// read. Each collection or copy step is a separate fuel unit.
    pub fn spread(
        &mut self,
        base: Slot,
        source: Slot,
        excluded: Option<Handle>,
        state: &mut PropertyState,
    ) -> Result<bool, Failure> {
        let Value::Object(target) = base else {
            return Err(TYPE);
        };
        let cursor = state.cursor;
        let (key, value) = match source {
            Value::Object(from) => {
                if self.global == Some(from) {
                    return Err(PROTOTYPE);
                }
                if state.keys.is_none() && self.heap.has_getters(from)? {
                    state.keys = Some(self.heap.object()?);
                    return Ok(true);
                }
                if let Some(keys) = state.keys
                    && !state.ready
                {
                    if let Some((key, _)) = self.heap.own_key_at(from, cursor)? {
                        self.heap
                            .define_key(keys, key, Data::ordinary(Value::Undefined), false)?;
                        state.cursor += 1;
                    } else {
                        state.ready = true;
                        state.cursor = 0;
                    }
                    return Ok(true);
                }
                let Some((key, data)) = self.heap.own_key_at(state.keys.unwrap_or(from), cursor)?
                else {
                    return Ok(false);
                };
                let value = if let Some(v) = state.value {
                    v
                } else {
                    if let Some(excluded) = excluded
                        && self.heap.observed_key(excluded, &key)?.is_some()
                    {
                        state.cursor += 1;
                        return Ok(true);
                    }
                    let current = if state.keys.is_some() {
                        self.heap.observed_key(from, &key)?
                    } else {
                        Some(data)
                    };
                    let Some(d) = current.filter(|v| v.attributes.enumerable) else {
                        state.cursor += 1;
                        return Ok(true);
                    };
                    match d.value {
                        Member::Deferred { .. } | Member::Restricted | Member::Mapped { .. } => {
                            unreachable!("enumerable resolved field")
                        }
                        Member::Value(v) => v,
                        Member::Accessor(pair) => {
                            if let Some(method) = pair.get() {
                                *self.invoke = Some(Invoke {
                                    method,
                                    argument: Argument::Get(Value::Object(from)),
                                });
                                return Ok(true);
                            } else {
                                Value::Undefined
                            }
                        }
                    }
                };
                (key, value)
            }
            Value::String(_) => {
                let Value::String(s) = view(&source, self.program, self.heap) else {
                    unreachable!()
                };
                let Some(&u) = s.get(cursor) else {
                    return Ok(false);
                };
                let key = text::key_units(
                    Value::Number(cursor as f64),
                    self.work,
                    self.heap.available(),
                )?;
                let key = ruvex_heap::PropertyKey::Text(key);
                if let Some(excluded) = excluded
                    && self.heap.observed_key(excluded, &key)?.is_some()
                {
                    state.cursor += 1;
                    return Ok(true);
                }
                let v = property::Read::Unit(u).publish(self.heap)?;
                (key, v)
            }
            _ => return Ok(false),
        };
        if !self
            .heap
            .define_key(target, key, Data::ordinary(value), false)?
        {
            return Err(TYPE);
        }
        state.cursor += 1;
        state.value = None;
        Ok(true)
    }
    // OrdinaryHasInstance on the supported callable kinds. Symbol keys,
    // and proxies remain unsupported. A bound target is unwrapped by the
    // instruction before the ordinary prototype walk. An accessor
    // resumes at this instruction with its result already rooted.
    pub fn instance_of(
        &mut self,
        value: Slot,
        target: Slot,
        returned: Option<Slot>,
    ) -> Result<Slot, Failure> {
        let Value::Object(ctor) = target else {
            return Err(TYPE);
        };
        if !self.heap.is_callable(ctor)? {
            return Err(TYPE);
        }
        let Value::Object(mut cursor) = value else {
            return Ok(Value::Boolean(false));
        };
        let proto = if let Some(v) = returned {
            v
        } else {
            let key = b"prototype".map(u16::from);
            match lookup(self.heap, self.library, self.names, self.global, ctor, &key)? {
                Found::Accessor {
                    get: Some(method), ..
                } => {
                    *self.invoke = Some(Invoke {
                        method,
                        argument: Argument::Get(Value::Object(ctor)),
                    });
                    return Ok(Value::Undefined);
                }
                Found::Data(_, data) => data.value,
                Found::Intrinsic => return Err(PROTOTYPE),
                _ => return Err(TYPE),
            }
        };
        let Value::Object(required) = proto else {
            return Err(TYPE);
        };
        // A lazy intrinsic link cannot equal a guest object. When any
        // intrinsic identity becomes observable the heap resolves links.
        while let Prototype::Link(parent) = self.heap.prototype(cursor)? {
            if required == parent {
                return Ok(Value::Boolean(true));
            }
            cursor = parent;
        }
        Ok(Value::Boolean(false))
    }

    pub fn convert(&mut self, index: Slot) -> Result<Slot, Failure> {
        if matches!(index, Value::String(_) | Value::Symbol(_)) {
            return Ok(index);
        }
        let units = self.key(index)?;
        Ok(Value::String(Key::Dynamic(self.heap.insert(units)?)))
    }
    pub(super) fn primitive_set_base(&mut self, base: Slot, index: Slot) -> Result<Slot, Failure> {
        if let Some(library) = self.library {
            if let Some(scalar) = ruvex_heap::Scalar::from_value(base) {
                return Ok(Value::Object((library.scalar_prototype)(
                    self.heap, scalar,
                )?));
            }
            if matches!(base, Value::String(_))
                && let Some(realm) = self.heap.realm()
                && matches!(
                    property::get(
                        view(&base, self.program, self.heap),
                        view(&index, self.program, self.heap)
                    ),
                    Ok(property::Read::Absent)
                        | Err(Failure::Unsupported(Feature::PrimitivePrototype))
                )
            {
                return Ok(Value::Object(realm.string));
            }
        }
        Ok(base)
    }

    fn primitive_member(
        &mut self,
        proto: Handle,
        base: Slot,
        index: Slot,
        write: Option<Slot>,
    ) -> Result<Slot, Failure> {
        if write.is_none() && self.proxy_path(proto, index, false)? {
            let method = (self.library.ok_or(PROTOTYPE)?.reflect)(self.heap, Op::Get)?;
            *self.invoke = Some(Invoke {
                method,
                argument: Argument::Visit(Value::Undefined, [Value::Object(proto), index, base]),
            });
            return Ok(Value::Undefined);
        }
        let mut scratch = [0; SHORT_KEY];
        let key = self.temporary_key(index, &mut scratch)?;
        match lookup(
            self.heap,
            self.library,
            self.names,
            self.global,
            proto,
            &key,
        )? {
            Found::Accessor { get, set } => {
                let selected = if write.is_some() { set } else { get };
                if let Some(method) = selected {
                    *self.invoke = Some(Invoke {
                        method,
                        argument: write
                            .map_or(Argument::Get(base), |value| Argument::Set(base, value)),
                    });
                }
                Ok(Value::Undefined)
            }
            Found::Data(_, d) => Ok(d.value),
            Found::Absent | Found::InvalidIndex(_) => Ok(Value::Undefined),
            Found::Restricted => Err(TYPE),
            Found::Intrinsic => Err(PROTOTYPE),
        }
    }
    #[inline(never)]
    fn read_primitive(
        &mut self,
        op: Op,
        base: Slot,
        index: Slot,
        deleting: bool,
    ) -> Result<Slot, Failure> {
        if op == Op::Has {
            return Err(TYPE);
        }
        if matches!(index, Value::Object(_)) {
            return Err(COERCE);
        }
        let data = property::get(
            view(&base, self.program, self.heap),
            view(&index, self.program, self.heap),
        );
        if deleting {
            let absent = matches!(
                data,
                Ok(property::Read::Absent) | Err(Failure::Unsupported(Feature::PrimitivePrototype))
            );
            if !absent && op == Op::StrictDelete {
                return Err(TYPE);
            }
            return Ok(Value::Boolean(absent));
        }
        // REVIEW: a known absent primitive key needs no realm or box.
        // Forcing prototype construction here would require storage and a
        // library even for a bare task with a zero-byte heap.
        if matches!(data, Err(Failure::Unsupported(Feature::PrimitivePrototype)))
            || self.heap.realm().is_some() && matches!(data, Ok(property::Read::Absent))
        {
            if let (Some(library), Some(scalar)) =
                (self.library, ruvex_heap::Scalar::from_value(base))
            {
                let proto = (library.scalar_prototype)(self.heap, scalar)?;
                return self.primitive_member(proto, base, index, None);
            }
            if matches!(base, Value::String(_)) {
                let proto = self.heap.realm().ok_or(PROTOTYPE)?.string;
                return self.primitive_member(proto, base, index, None);
            }
        }
        data?.publish(self.heap)
    }
    /// Check for a proxy only up to the first visible descriptor. A
    /// shadowed proxy must not receive an operation or observe the key.
    pub(super) fn proxy_path(
        &mut self,
        h: Handle,
        index: Slot,
        own_only: bool,
    ) -> Result<bool, Failure> {
        // REVIEW: conversion of a non-key may charge work or invoke guest code.
        // Keep the conversion boundary until callers can pass a normalized key.
        if !self.heap.has_proxies()
            && (!cfg!(feature = "disable-proxy-skip")
                || !matches!(index, Value::String(_) | Value::Symbol(_)))
        {
            return Ok(false);
        }
        self.proxy_chain(h, index, own_only)
    }
    #[cold]
    fn proxy_chain(&mut self, h: Handle, index: Slot, own_only: bool) -> Result<bool, Failure> {
        let proxy = self.heap.is_proxy(h)?;
        if own_only || proxy {
            return Ok(proxy);
        }
        if let Value::String(key) = index {
            self.proxy_lookup(h, text::string(key, self.program, self.heap), None)
        } else if let Value::Symbol(id) = index {
            self.proxy_lookup(h, &[], Some(id))
        } else {
            let mut scratch = [0; SHORT_KEY];
            let name = self.temporary_key(index, &mut scratch)?;
            self.proxy_lookup(h, &name, None)
        }
    }

    pub(super) fn proxy_lookup(
        &self,
        h: Handle,
        name: &[u16],
        symbol: Option<ruvex_heap::Symbol>,
    ) -> Result<bool, Failure> {
        proxy_lookup(self.heap, h, name, symbol)
    }

    pub fn read(&mut self, op: Op, base: Slot, index: Slot) -> Result<Slot, Failure> {
        self.read_hinted(op, base, index, &mut 0)
    }

    pub(super) fn read_hinted(
        &mut self,
        op: Op,
        base: Slot,
        index: Slot,
        hint: &mut u16,
    ) -> Result<Slot, Failure> {
        if super::shortcuts::HINTED
            && op == Op::Get
            && let (Value::Object(h), Value::String(ruvex_heap::PayloadKind::Literal(id))) =
                (base, ruvex_heap::payloads(index))
            && !self.heap.has_realms()
            && let Some(lib) = self.library
            && let Some(read) = self.heap.memory_read(
                h,
                self.program.text(id).expect("verified property name"),
                hint,
                self.global,
            )
        {
            match read {
                MemoryRead::Data(value) => return Ok(value),
                MemoryRead::NativeGetter(code) => {
                    if !cfg!(feature = "disable-native-getter")
                        && let Some(Ok(result)) = (lib.read_native)(self.heap, code, base)
                    {
                        return Ok(result);
                    }
                }
            }
        }
        self.read_with_receiver(op, base, index, base)
    }
    fn proxy_set(
        &mut self,
        op: Op,
        h: Handle,
        index: Slot,
        value: Slot,
        state: &mut PropertyState,
    ) -> Result<(), Failure> {
        let method = (self.library.ok_or(PROTOTYPE)?.reflect)(self.heap, op)?;
        let receiver = Value::Object(h);
        *self.invoke = Some(Invoke {
            method,
            argument: Argument::Fold([receiver, index, value, receiver]),
        });
        state.native_phase = PROXY_REPLY;
        Ok(())
    }

    fn proxy_get(&mut self, base: Slot, index: Slot, receiver: Slot) -> Result<Slot, Failure> {
        let method = (self.library.ok_or(PROTOTYPE)?.reflect)(self.heap, Op::Get)?;
        *self.invoke = Some(Invoke {
            method,
            argument: Argument::Visit(Value::Undefined, [base, index, receiver]),
        });
        Ok(Value::Undefined)
    }

    pub(super) fn read_with_receiver(
        &mut self,
        op: Op,
        base: Slot,
        index: Slot,
        receiver: Slot,
    ) -> Result<Slot, Failure> {
        // An immediate proxy receives the original key before any transient
        // key conversion. Textual parent checks continue inside the walk.
        if op == Op::Get
            && let Value::Object(h) = base
            && !matches!(index, Value::Symbol(_))
            && self.heap.is_proxy(h)?
        {
            return self.proxy_get(base, index, receiver);
        }
        let deleting = matches!(op, Op::Delete | Op::StrictDelete);
        if matches!(base, Value::Null | Value::Undefined) {
            return Err(TYPE);
        }
        if let Value::Symbol(id) = index {
            return self.read_symbol(op, base, id, receiver);
        }
        let Value::Object(h) = base else {
            return self.read_primitive(op, base, index, deleting);
        };
        let mut scratch = [0; SHORT_KEY];
        let key = if !cfg!(feature = "disable-literal-key")
            && let Value::String(ruvex_heap::PayloadKind::Literal(id)) = ruvex_heap::payloads(index)
        {
            Cow::Borrowed(self.program.text(id).expect("verified property name"))
        } else {
            if matches!(index, Value::Object(_)) {
                return Err(COERCE);
            }
            text::temporary_key(
                view(&index, self.program, self.heap),
                self.work,
                self.heap.available(),
                &mut scratch,
                self.read_key,
            )?
        };
        let result = self.read_named(op, h, index, receiver, &key);
        // Do not retain more than 4 KiB of temporary storage per task.
        if let Cow::Owned(mut units) = key
            && units.capacity() <= 2048
        {
            units.clear();
            *self.read_key = units;
        }
        result
    }

    fn read_named(
        &mut self,
        op: Op,
        h: Handle,
        index: Slot,
        receiver: Slot,
        key: &[u16],
    ) -> Result<Slot, Failure> {
        let deleting = matches!(op, Op::Delete | Op::StrictDelete);
        let base = Value::Object(h);
        // Only deletion needs the physical owner. Reads and membership
        // tests resolve visible globals once in the shared prototype walk.
        if deleting {
            if (self.global == Some(h) || self.heap.is_realm_global(h)?)
                && let Some((owner, d)) =
                    super::names::global_data(self.heap, self.library, self.names, h, key)?
            {
                if d.attributes.configurable && owner != h && Some(owner) != self.names {
                    let marker = Data {
                        value: Value::Undefined,
                        attributes: super::names::DELETED,
                    };
                    if !self
                        .heap
                        .define(owner, copy_key(key)?, marker, |_, _| false)?
                    {
                        return Err(PROTOTYPE);
                    }
                    return Ok(Value::Boolean(true));
                }
                let ok = d.attributes.configurable && self.heap.delete(owner, key)?;
                if !ok && op == Op::StrictDelete {
                    return Err(TYPE);
                }
                return Ok(Value::Boolean(ok));
            }
            let ok = self.heap.delete(h, key)?;
            if !ok && op == Op::StrictDelete {
                return Err(TYPE);
            }
            return Ok(Value::Boolean(ok));
        }
        if op == Op::Has
            && let Some(has) = self.heap.namespace_has(h, key)?
        {
            return Ok(Value::Boolean(has));
        }
        let Some(found) = walk(
            self.heap,
            self.library,
            self.names,
            self.global,
            h,
            key,
            op == Op::Get,
        )?
        else {
            return self.proxy_get(base, index, receiver);
        };
        if op == Op::Has {
            return Ok(Value::Boolean(!matches!(
                found,
                Found::Absent | Found::InvalidIndex(_)
            )));
        }
        match found {
            Found::Restricted => Err(TYPE),
            Found::Accessor { get, .. } => {
                if let Some(method) = get {
                    *self.invoke = Some(Invoke {
                        method,
                        argument: Argument::Get(receiver),
                    });
                }
                Ok(Value::Undefined)
            }
            Found::Data(_, data) => Ok(data.value),
            Found::Absent | Found::InvalidIndex(_) => Ok(Value::Undefined),
            Found::Intrinsic if spelled(key, "__proto__") => match self.heap.prototype(h)? {
                Prototype::Link(p) => Ok(Value::Object(p)),
                Prototype::Null => Ok(Value::Null),
                _ => Err(PROTOTYPE),
            },
            Found::Intrinsic => Err(PROTOTYPE),
        }
    }
    #[inline(never)]
    fn write_primitive(
        &mut self,
        op: Op,
        base: Slot,
        index: Slot,
        value: Slot,
    ) -> Result<Slot, Failure> {
        if matches!(index, Value::Object(_)) && !matches!(base, Value::Null | Value::Undefined) {
            return Err(COERCE);
        }
        if matches!(op, Op::Set | Op::StrictSet) {
            if let (Value::String(_), Some(realm)) = (base, self.heap.realm()) {
                let own = property::get(
                    view(&base, self.program, self.heap),
                    view(&index, self.program, self.heap),
                );
                if matches!(
                    own,
                    Ok(property::Read::Absent)
                        | Err(Failure::Unsupported(Feature::PrimitivePrototype))
                ) {
                    self.primitive_member(realm.string, base, index, Some(value))?;
                    if self.invoke.is_some() {
                        return Ok(base);
                    }
                }
            }
            if let (Some(library), Some(scalar)) =
                (self.library, ruvex_heap::Scalar::from_value(base))
            {
                let proto = (library.scalar_prototype)(self.heap, scalar)?;
                self.primitive_member(proto, base, index, Some(value))?;
                if self.invoke.is_some() {
                    return Ok(base);
                }
            }
        }
        if op != Op::Set || matches!(base, Value::Null | Value::Undefined) {
            return Err(TYPE);
        }
        Ok(base)
    }
    pub fn write(
        &mut self,
        op: Op,
        base: Slot,
        index: Slot,
        value: Slot,
        state: &mut PropertyState,
    ) -> Result<Slot, Failure> {
        self.write_operation(op, base, index, value, state, false)
    }

    pub(super) fn write_operation<'k>(
        &mut self,
        op: Op,
        base: Slot,
        key: impl Into<WriteKey<'k>>,
        value: Slot,
        state: &mut PropertyState,
        intercept: bool,
    ) -> Result<Slot, Failure> {
        let key = key.into();
        if op != Op::SetPrototype
            && let WriteKey::Operand(Value::Symbol(id)) = key
        {
            return self.write_symbol(op, base, id, value);
        }
        let Value::Object(h) = base else {
            let index = key.materialize(self.heap)?;
            return self.write_primitive(op, base, index, value);
        };
        let operand = match key {
            WriteKey::Operand(index) => Some(index),
            WriteKey::Text(_) => None,
        };
        let request = operand.filter(|_| intercept);
        if self.global == Some(h) || self.heap.is_realm_global(h)? {
            if !matches!(op, Op::Set | Op::StrictSet) {
                return Err(PROTOTYPE);
            }
            let mut scratch = [0; SHORT_KEY];
            let key = match key {
                WriteKey::Operand(index) => self.temporary_key(index, &mut scratch)?,
                WriteKey::Text(text) => text,
            };
            if let Some((owner, d)) =
                super::names::global_data(self.heap, self.library, self.names, h, &key)?
            {
                if !d.attributes.writable {
                    if op == Op::StrictSet {
                        return Err(TYPE);
                    }
                } else if !self
                    .heap
                    .define_text_key(owner, key, Data { value, ..d }, |_, _| false)?
                {
                    return Err(PROTOTYPE);
                }
            } else if !change(
                self,
                None,
                op,
                h,
                key,
                value,
                request.map(|index| (index, state)),
            )? && op == Op::StrictSet
            {
                return Err(TYPE);
            }
            return Ok(base);
        }
        let ok = if let Some(length) = state.resize {
            self.resize(h, length, state)?
        } else if op == Op::SetPrototype {
            let index = key.materialize(self.heap)?;
            prototype(self.heap, h, index)?
        } else {
            let mut scratch = [0; SHORT_KEY];
            let key = match key {
                WriteKey::Operand(index) => self.temporary_key(index, &mut scratch)?,
                WriteKey::Text(text) => text,
            };
            use ruvex_heap::OwnAssignment;
            if op == Op::Define {
                self.heap
                    .define_text_key(h, key, Data::ordinary(value), |_, _| false)?
            } else if matches!(op, Op::Set | Op::StrictSet) {
                match self.heap.assign_receiver(h, &key, value)? {
                    OwnAssignment::Proxy => {
                        self.proxy_set(op, h, operand.ok_or(PROTOTYPE)?, value, state)?;
                        true
                    }
                    OwnAssignment::ArrayLength => self.array_length(h, value, state)?,
                    OwnAssignment::Indexed(index) => {
                        if self.heap.immutable_view(h)? {
                            return if op == Op::StrictSet {
                                Err(TYPE)
                            } else {
                                Ok(base)
                            };
                        }
                        let input = if let Value::Object(receiver) = value {
                            let Some(v) = self.primitive(receiver, state)? else {
                                return Ok(base);
                            };
                            v
                        } else {
                            value
                        };
                        let n = self.element_value(h, input)?;
                        if let Some(i) = index {
                            self.heap.write_indexed(h, i, n)?;
                        }
                        true
                    }
                    outcome => finish_assignment(
                        self,
                        self.global,
                        h,
                        key,
                        value,
                        request.map(|index| (op, index, state)),
                        outcome,
                    )?,
                }
            } else {
                change(self, self.global, op, h, key, value, None)?
            }
        };
        if !ok && op != Op::Set {
            return Err(TYPE);
        }
        Ok(base)
    }
}

// Native services can supply a property name without publishing it on the
// guest heap. A primitive receiver or proxy trap needs an actual JS value.
pub(super) enum WriteKey<'a> {
    Operand(Slot),
    Text(Cow<'a, [u16]>),
}

impl From<Slot> for WriteKey<'_> {
    fn from(index: Slot) -> Self {
        Self::Operand(index)
    }
}

impl WriteKey<'_> {
    pub(super) fn materialize(self, heap: &mut Heap) -> Result<Slot, Failure> {
        let units = match self {
            Self::Operand(index) => return Ok(index),
            Self::Text(Cow::Owned(v)) => v,
            Self::Text(Cow::Borrowed(s)) => copy_key(s)?,
        };
        Ok(Value::String(Key::Dynamic(heap.insert(units)?)))
    }
}

pub(super) fn copy_key(k: &[u16]) -> Result<Vec<u16>, Failure> {
    let mut copy = Vec::new();
    copy.try_reserve_exact(k.len())
        .map_err(|_| ruvex_heap::StorageError::Allocation)?;
    copy.extend_from_slice(k);
    Ok(copy)
}

pub(super) fn proxy_lookup(
    heap: &Heap,
    mut h: Handle,
    name: &[u16],
    symbol: Option<ruvex_heap::Symbol>,
) -> Result<bool, Failure> {
    if !cfg!(feature = "disable-proxy-skip") && !heap.has_proxies() {
        return Ok(false);
    }
    if let Some(id) = symbol {
        return Ok(matches!(
            heap.resolve_symbol(h, id, true)?,
            ruvex_heap::SymbolLookup::Proxy
        ));
    }
    loop {
        if heap.is_proxy(h)? {
            return Ok(true);
        }
        let parent = heap.proxy_parent(h, name)?;
        let Prototype::Link(next) = parent else {
            return Ok(false);
        };
        h = next;
    }
}
