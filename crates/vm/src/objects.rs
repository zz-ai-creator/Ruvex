//! Primitive key conversion and ordinary data operations on the task heap.
//! A callback returns to dispatch before any guest code runs. A missing capability is a distinct exit.
use super::{Exception, Failure, Feature, Key, Slot, property, text, view};
use alloc::vec::Vec;
use ruvex_bytecode::{Op, Program};
use ruvex_heap::{Data, Handle, Heap, Member, Prototype};
use ruvex_value::Value;
const TYPE: Failure = Failure::Thrown(Exception::TypeError);
const COERCE: Failure = Failure::Unsupported(Feature::ObjectCoercion);
const PROTOTYPE: Failure = Failure::Unsupported(Feature::ObjectPrototype);

mod arrays;
mod primitive;
mod symbols;
pub(super) use primitive::{Conversion, Hint};
pub(crate) use symbols::lookup_symbol;
fn spelled(key: &[u16], name: &str) -> bool {
    key.iter().copied().eq(name.encode_utf16())
}
fn intrinsic(key: &[u16]) -> bool {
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
    .any(|name| spelled(key, name))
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

#[derive(Clone, Copy, Default)]
pub(super) struct PropertyState {
    pub catch: Catch,
    pub cursor: usize,
    pub native_phase: u8,
    pub converting_key: bool,
    pub saved: Option<Slot>,
    pub native_length: u64,
    pub resize: Option<u32>,
    pub(super) conversion: Conversion,
    pub keys: Option<Handle>,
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
    Construct(Slot),
    Pair(Slot, [Slot; 2]),
    Visit(Slot, [Slot; 3]),
    Fold([Slot; 4]),
}
impl Argument {
    pub fn receiver(&self) -> Slot {
        match self {
            Self::Get(v)
            | Self::Set(v, _)
            | Self::Pass(v, _)
            | Self::Pair(v, _)
            | Self::Visit(v, _) => *v,
            Self::Fold(_) | Self::Construct(_) => Value::Undefined,
        }
    }
    pub fn values(&self) -> &[Slot] {
        match self {
            Self::Get(_) => &[],
            Self::Pass(_, v) | Self::Set(_, v) | Self::Construct(v) => core::slice::from_ref(v),
            Self::Pair(_, values) => values,
            Self::Visit(_, values) => values,
            Self::Fold(values) => values,
        }
    }
    pub fn returns_value(&self) -> bool {
        !matches!(self, Self::Set(..))
    }
}
pub(super) enum Found {
    InvalidIndex,
    Accessor {
        get: Option<Handle>,
        set: Option<Handle>,
    },
    Data(Handle, Data<Slot>),
    Intrinsic,
    Restricted,
    Absent,
}
/// A verified literal and own data need no key conversion or property
/// continuation. Accessors and deferred methods use ordinary lookup.
#[inline]
pub(super) fn own_literal(
    heap: &Heap,
    program: &Program,
    global: Option<Handle>,
    base: Slot,
    index: Slot,
) -> Result<Option<Slot>, Failure> {
    let (Value::Object(h), Value::String(Key::Literal(k))) = (base, index) else {
        return Ok(None);
    };
    if global == Some(h) {
        return Ok(None);
    }
    let key = program.text(k).expect("verified property name");
    Ok(heap.direct_value(h, key)?)
}

pub(super) fn lookup(
    heap: &mut Heap,
    global: Option<Handle>,
    mut h: Handle,
    key: &[u16],
) -> Result<Found, Failure> {
    loop {
        if global == Some(h) {
            return Err(PROTOTYPE);
        }
        if let Some(data) = heap.observed_member(h, key)? {
            return Ok(match data.value {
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
                Member::Accessor { get, set } => Found::Accessor { get, set },
            });
        }
        if heap.numeric_key(h, key)? != ruvex_heap::NumericKey::Ordinary {
            return Ok(Found::InvalidIndex);
        }
        // Before a realm exists the implicit callable parent already has
        // throwing accessors. In particular a write must not create a field.
        if heap.realm().is_none()
            && (spelled(key, "caller") || spelled(key, "arguments"))
            && heap.is_callable(h)?
            && heap.prototype(h)? == Prototype::Intrinsic
        {
            return Ok(Found::Restricted);
        }
        // Installed prototypes use ordinary lookup, including deletion.
        // With no realm, recognize a pristine implicit callable parent.
        if heap.realm().is_none()
            && ["call", "bind", "apply"].iter().any(|s| spelled(key, s))
            && heap.is_callable(h)?
            && heap.prototype(h)? == Prototype::Intrinsic
        {
            return Ok(Found::Intrinsic);
        }
        match heap.prototype(h)? {
            Prototype::Link(parent) => h = parent,
            Prototype::Null => return Ok(Found::Absent),
            Prototype::Intrinsic => {
                return Ok(
                    if intrinsic(key) || (heap.length(h)?.is_some() && arrays::method(key)) {
                        Found::Intrinsic
                    } else {
                        Found::Absent
                    },
                );
            }
        }
    }
}

fn prototype(heap: &mut Heap, h: Handle, value: Slot) -> Result<bool, Failure> {
    Ok(match value {
        Value::Object(next) => heap.set_prototype(h, Prototype::Link(next))?,
        Value::Null => heap.set_prototype(h, Prototype::Null)?,
        _ => true,
    })
}

fn change(
    heap: &mut Heap,
    pending: &mut Option<Invoke>,
    global: Option<Handle>,
    op: Op,
    h: Handle,
    key: Vec<u16>,
    value: Slot,
) -> Result<bool, Failure> {
    let mut next = Data::ordinary(value);
    if matches!(op, Op::Getter | Op::Setter) {
        let Value::Object(method) = value else {
            return Err(TYPE);
        };
        if !heap.is_callable(method)? {
            return Err(TYPE);
        }
        return Ok(heap.accessor(h, key, method, op == Op::Getter)?);
    }
    match lookup(heap, global, h, &key)? {
        Found::Restricted => return Err(TYPE),
        Found::Accessor { set, .. } => {
            let Some(method) = set else { return Ok(false) };
            *pending = Some(Invoke {
                method,
                argument: Argument::Set(Value::Object(h), value),
            });
            return Ok(true);
        }
        Found::InvalidIndex => return Ok(true),
        Found::Data(_, data) if !data.attributes.writable => return Ok(false),
        Found::Data(owner, data) if owner == h => next.attributes = data.attributes,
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
    Ok(heap.define(h, key, next, |_, _| false)?)
}

pub(super) struct Access<'a> {
    pub library: Option<&'static super::services::Library>,
    pub program: &'a Program,
    pub heap: &'a mut Heap,
    pub global: Option<Handle>,
    pub work: &'a mut u64,
    pub invoke: &'a mut Option<Invoke>,
}
impl Access<'_> {
    fn key(&mut self, index: Slot) -> Result<Vec<u16>, Failure> {
        if let Value::String(Key::Literal(id)) = index {
            return copy_key(self.program.text(id).expect("verified property name"));
        }
        if matches!(index, Value::Object(_)) {
            return Err(COERCE);
        }
        Ok(text::key_units(
            view(index, self.program, self.heap),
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
                if let Some(keys) = state.keys {
                    if !state.ready {
                        if let Some((key, _)) = self.heap.own_key_at(from, cursor)? {
                            self.heap.define_key(
                                keys,
                                key,
                                Data::ordinary(Value::Undefined),
                                false,
                            )?;
                            state.cursor += 1;
                        } else {
                            state.ready = true;
                            state.cursor = 0;
                        }
                        return Ok(true);
                    }
                }
                let Some((key, data)) = self.heap.own_key_at(state.keys.unwrap_or(from), cursor)?
                else {
                    return Ok(false);
                };
                let value = if let Some(v) = state.value {
                    v
                } else {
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
                        Member::Accessor { get: None, .. } => Value::Undefined,
                        Member::Accessor {
                            get: Some(method), ..
                        } => {
                            *self.invoke = Some(Invoke {
                                method,
                                argument: Argument::Get(Value::Object(from)),
                            });
                            return Ok(true);
                        }
                    }
                };
                (key, value)
            }
            Value::String(_) => {
                let Value::String(s) = view(source, self.program, self.heap) else {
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
                let v = property::Read::Unit(u).publish(self.heap)?;
                (ruvex_heap::PropertyKey::Text(key), v)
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
            match lookup(self.heap, self.global, ctor, &key)? {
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
    fn primitive_member(
        &mut self,
        proto: Handle,
        base: Slot,
        index: Slot,
        write: Option<Slot>,
    ) -> Result<Slot, Failure> {
        let key = self.key(index)?;
        match lookup(self.heap, self.global, proto, &key)? {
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
            Found::Absent | Found::InvalidIndex => Ok(Value::Undefined),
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
            view(base, self.program, self.heap),
            view(index, self.program, self.heap),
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
        // A known absent key on a pristine chain needs no realm or box.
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
    pub fn read(&mut self, op: Op, base: Slot, index: Slot) -> Result<Slot, Failure> {
        let deleting = matches!(op, Op::Delete | Op::StrictDelete);
        if matches!(base, Value::Null | Value::Undefined) {
            return Err(TYPE);
        }
        if let Value::Symbol(id) = index {
            return self.read_symbol(op, base, id);
        }
        let Value::Object(h) = base else {
            return self.read_primitive(op, base, index, deleting);
        };
        if self.global == Some(h) {
            return Err(PROTOTYPE);
        }
        // Literal names belong to the immutable program. Read, test and
        // delete operations never transfer ownership of the name.
        let converted;
        let key = if let Value::String(Key::Literal(id)) = index {
            self.program.text(id).expect("verified property name")
        } else {
            converted = self.key(index)?;
            &converted
        };
        if deleting {
            let ok = self.heap.delete(h, key)?;
            if !ok && op == Op::StrictDelete {
                return Err(TYPE);
            }
            return Ok(Value::Boolean(ok));
        }
        let found = lookup(self.heap, self.global, h, key)?;
        if op == Op::Has {
            return Ok(Value::Boolean(!matches!(
                found,
                Found::Absent | Found::InvalidIndex
            )));
        }
        match found {
            Found::Restricted => Err(TYPE),
            Found::Accessor { get, .. } => {
                if let Some(method) = get {
                    *self.invoke = Some(Invoke {
                        method,
                        argument: Argument::Get(Value::Object(h)),
                    });
                }
                Ok(Value::Undefined)
            }
            Found::Data(_, data) => Ok(data.value),
            Found::Absent | Found::InvalidIndex => Ok(Value::Undefined),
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
                    view(base, self.program, self.heap),
                    view(index, self.program, self.heap),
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
        if op != Op::SetPrototype
            && let Value::Symbol(id) = index
        {
            return self.write_symbol(op, base, id, value);
        }
        let Value::Object(h) = base else {
            return self.write_primitive(op, base, index, value);
        };
        if self.global == Some(h) {
            return Err(PROTOTYPE);
        }
        let ok = if let Some(length) = state.resize {
            self.resize(h, length, state)?
        } else if op == Op::SetPrototype {
            prototype(self.heap, h, index)?
        } else {
            let key = self.key(index)?;
            if op == Op::Define {
                self.heap.create_data_property(h, key, value)?
            } else if matches!(op, Op::Set | Op::StrictSet)
                && let key_kind = self.heap.numeric_key(h, &key)?
                && key_kind != ruvex_heap::NumericKey::Ordinary
            {
                let input = if let Value::Object(receiver) = value {
                    let Some(v) = self.primitive(receiver, state)? else {
                        return Ok(base);
                    };
                    v
                } else {
                    value
                };
                let n = self.number(input)?;
                if let ruvex_heap::NumericKey::Element(i) = key_kind {
                    self.heap.write_indexed_number(h, i, n)?;
                }
                true
            } else if matches!(op, Op::Set | Op::StrictSet)
                && key == ruvex_heap::LENGTH
                && self.heap.length(h)?.is_some()
            {
                self.array_length(h, value, state)?
            } else {
                change(self.heap, self.invoke, self.global, op, h, key, value)?
            }
        };
        if !ok && op != Op::Set {
            return Err(TYPE);
        }
        Ok(base)
    }
}

pub(super) fn copy_key(k: &[u16]) -> Result<Vec<u16>, Failure> {
    let mut copy = Vec::new();
    copy.try_reserve_exact(k.len())
        .map_err(|_| ruvex_heap::StorageError::Allocation)?;
    copy.extend_from_slice(k);
    Ok(copy)
}
