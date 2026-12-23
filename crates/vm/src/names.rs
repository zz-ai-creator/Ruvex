//! Task-private Script bindings. No handle for this table escapes to a guest.
//! Use the existing traced data store and bounded key accounting. A variable
//! is enumerable, a lexical name is not. Configurable marks a provisional
//! entry (an implicit global or an uninitialized lexical declaration).
use super::*;
use alloc::vec::Vec;
use ruvex_bytecode::Decoded;
use ruvex_heap::{Attributes, Data, Member, Prototype};

// Private realm entries are normally writable methods. A deleted entry
// retains its key to inhibit lazy installation and releases its value.
// Subsequent ordinary assignments create properties on the receiver.
pub(super) const DELETED: Attributes = Heap::GLOBAL_TOMBSTONE;

/// Resolve an own data property without exposing the lexical table.
/// The owner is kept internal so stores update the same record as an
/// identifier assignment, including lazily installed realm bindings.
pub(super) fn global_data(
    heap: &mut Heap,
    library: Option<&'static services::Library>,
    names: Option<Handle>,
    global: Handle,
    key: &[u16],
) -> Result<Option<(Handle, Data<Slot>)>, Failure> {
    if heap.is_realm_global(global)?
        && heap.realm_of(global)?.map(|r| r.bindings) != heap.realm().map(|r| r.bindings)
    {
        let previous = heap.enter_realm_of(global)?;
        let result = global_data(heap, library, heap.parked_names(), global, key);
        heap.enter_realm_of(previous)?;
        return result;
    }
    let visible = |heap: &Heap, mut d: Data<Slot>| -> Result<Data<Slot>, StorageError> {
        if heap.global_bindings_restricted(global, false)? {
            d.attributes.configurable = false;
            if heap.global_bindings_restricted(global, true)? {
                d.attributes.writable = false;
            }
        }
        Ok(d)
    };
    if let Some(table) = names
        && let Some(d) = heap.own(table, key)?
        && d.attributes.enumerable
    {
        return Ok(Some((table, visible(heap, d)?)));
    }
    if let Some(d) = heap.member(global, key)? {
        // Accessors are handled by the ordinary object operation so that
        // their callbacks observe the correct receiver and continuation.
        return match d.value {
            Member::Value(value) => Ok(Some((
                global,
                Data {
                    value,
                    attributes: d.attributes,
                },
            ))),
            Member::Accessor(_) => Ok(None),
            _ => Err(StorageError::Kind.into()),
        };
    }
    let lib = library.ok_or(Failure::Unsupported(Feature::ObjectPrototype))?;
    if heap.realm().is_none() {
        (lib.install)(heap)?;
    }
    let bindings = heap.realm().ok_or(StorageError::Kind)?.bindings;
    if let Some(d) = heap.own(bindings, key)? {
        return Ok((d.attributes != DELETED).then_some((bindings, visible(heap, d)?)));
    }
    let fixed = if key == b"NaN".map(u16::from) {
        Some(Value::Number(f64::NAN))
    } else if key == b"Infinity".map(u16::from) {
        Some(Value::Number(f64::INFINITY))
    } else if key == b"undefined".map(u16::from) {
        Some(Value::Undefined)
    } else {
        None
    };
    if let Some(value) = fixed {
        return Ok(Some((
            bindings,
            Data {
                value,
                attributes: Attributes {
                    writable: false,
                    enumerable: false,
                    configurable: false,
                },
            },
        )));
    }
    if key == b"globalThis".map(u16::from) {
        let data = Data {
            value: Value::Object(global),
            attributes: Attributes {
                writable: true,
                enumerable: false,
                configurable: true,
            },
        };
        heap.define_initial(bindings, objects::copy_key(key)?, data)?;
        return Ok(Some((bindings, visible(heap, data)?)));
    }
    (lib.install_global)(heap, key)?;
    let found = heap.own(bindings, key)?;
    if found.is_none() && (lib.unavailable_intrinsic)(key) {
        return Err(Failure::Unsupported(Feature::HostBinding));
    }
    Ok(found
        .map(|d| visible(heap, d))
        .transpose()?
        .map(|d| (bindings, d)))
}

impl Task<'_> {
    /// Return the native error code only for an uncaught error whose immediate
    /// prototype is the named intrinsic in its creation realm. Never run guest code.
    pub fn uncaught_intrinsic_error(&self, name: &[u16]) -> Option<core::num::NonZeroU16> {
        if !matches!(self.result, Some(Err(Failure::Uncaught))) {
            return None;
        }
        let Value::Object(object) = self.calls.thrown? else {
            return None;
        };
        let heap = &self.strings;
        let code = heap.error_code(object).ok()??;
        let realm = heap.realm_of(object).ok()??;
        let Value::Object(proto) = heap.own(realm.registry, name).ok()??.value else {
            return None;
        };
        (heap.prototype(object).ok()? == Prototype::Link(proto)).then_some(code)
    }

    /// Inspect a terminal uncaught object's immediate prototype identity
    /// against a callable Script binding. Never invoke getters or guest code.
    /// This is a diagnostic, not an authenticity or provenance check.
    pub fn uncaught_has_prototype(&self, name: &[u16]) -> bool {
        if !matches!(self.result, Some(Err(Failure::Uncaught))) {
            return false;
        }
        let (Some(Value::Object(object)), Some(names)) = (self.calls.thrown, self.calls.names)
        else {
            return false;
        };
        let heap = &self.strings;
        let Ok(Some(Data {
            value: Value::Object(ctor),
            ..
        })) = heap.own(names, name)
        else {
            return false;
        };
        let Ok(Some(Data {
            value: Value::Object(proto),
            ..
        })) = heap.own(ctor, &b"prototype".map(u16::from))
        else {
            return false;
        };
        heap.is_callable(ctor) == Ok(true) && heap.prototype(object) == Ok(Prototype::Link(proto))
    }

    fn global_accessor(
        &mut self,
        ins: Decoded,
        h: Handle,
        get: Option<Handle>,
        set: Option<Handle>,
    ) -> Result<(), Failure> {
        use Op::*;
        let index = usize::from(ins.a);
        // Reuse ordinary access continuations so a getter that replaces
        // itself cannot run again when the guest frame returns.
        let receiver = Value::Object(h);
        let slots = self.frame.slots();
        match ins.op {
            LoadName | ProbeName => {
                if let Some(method) = get {
                    return self.callback(
                        Decoded { op: Get, ..ins },
                        objects::Invoke {
                            method,
                            argument: objects::Argument::Get(receiver),
                        },
                    );
                }
                slots[index] = Value::Undefined;
            }
            StoreLoose | StoreName => {
                if let Some(method) = set {
                    let value = slots[index];
                    return self.callback(
                        Decoded { op: Set, ..ins },
                        objects::Invoke {
                            method,
                            argument: objects::Argument::Set(receiver, value),
                        },
                    );
                }
                if ins.op == StoreName {
                    return Err(Failure::Thrown(Exception::TypeError));
                }
            }
            _ => return Err(StorageError::Kind.into()),
        }
        Ok(())
    }

    pub(super) fn script_name(&mut self, mut ins: Decoded) -> Result<(), Failure> {
        use Op::*;
        let saved = matches!(ins.op, ResolveLoose | PutLoose);
        if matches!(ins.op, ResolveLoose | CaptureLoose) {
            let name = self.program.text(ins.bc()).ok_or(StorageError::Kind)?;
            if let Some(level) = self.strings.binding_distance(
                self.calls.eval_environment(),
                name,
                self.hints.at(ins.bc()),
            )? {
                self.frame.slots()[usize::from(ins.a)] = Value::Number(f64::from(level));
                return Ok(());
            }
            if ins.op == CaptureLoose {
                // The following load performs the observable global lookup.
                self.frame.slots()[usize::from(ins.a)] = Value::Boolean(false);
                return Ok(());
            }
            ins.op = MissingName;
        }
        let unresolved = if ins.op == PutLoose {
            let strict = self.strict_caller();
            let out = usize::from(ins.a);
            let missing = match self.frame.slots()[out] {
                Value::Boolean(b) => b,
                Value::Number(n) if n == f64::from(n as u16) => {
                    let env = self.calls.eval_environment().ok_or(StorageError::Kind)?;
                    let table = self
                        .strings
                        .activation_variables(env, n as u16)?
                        .ok_or(StorageError::Kind)?;
                    let name = self.program.text(ins.bc()).ok_or(StorageError::Kind)?;
                    let value = self.frame.slots()[out + 1];
                    if !self
                        .strings
                        .replace_hint(table, name, value, self.hints.at(ins.bc()))?
                    {
                        if strict {
                            return Err(Failure::Thrown(Exception::ReferenceError));
                        }
                        if !self.strings.define(
                            table,
                            objects::copy_key(name)?,
                            Data::ordinary(value),
                            |_, _| false,
                        )? {
                            return Err(StorageError::Kind.into());
                        }
                    }
                    return Ok(());
                }
                _ => return Err(StorageError::Kind.into()),
            };
            ins.a += 1;
            if strict && missing {
                return Err(Failure::Thrown(Exception::ReferenceError));
            }
            ins.op = if strict { StoreName } else { StoreLoose };
            missing
        } else {
            false
        };
        let key = self.program.text(ins.bc()).ok_or(StorageError::Kind)?;
        if matches!(
            ins.op,
            ScopedLoad | ScopedStore | ScopedDelete | ScopedResolve | ScopedPut | ShadowsScope
        ) {
            let [depth, cell, mode, name @ ..] = key else {
                return Err(StorageError::Kind.into());
            };
            let env = self.calls.eval_environment().ok_or(StorageError::Kind)?;
            let out = usize::from(ins.a);
            let immutable = *mode == 1 || (*mode == 2 && self.strict_caller());
            let slots = self.frame.slots();
            let bound = self.strings.scoped_depth(env, *depth as u8, *cell as u8)?;
            // Function identities and formals from parameter expressions
            // live outside the body's variable environment. Include it
            // in the search for declarations introduced by direct eval.
            let bound = if *mode >= 2 {
                bound.checked_add(1).ok_or(StorageError::Limit)?
            } else {
                bound
            };
            if ins.op == ShadowsScope {
                slots[out] = Value::Boolean(
                    self.strings
                        .variable_binding(
                            Some(env),
                            name,
                            usize::from(bound),
                            self.hints.at(ins.bc()),
                        )?
                        .is_some(),
                );
                return Ok(());
            }
            if ins.op == ScopedResolve {
                slots[out] = Value::Number(f64::from(self.strings.variable_depth_hint(
                    env,
                    name,
                    bound,
                    self.hints.at(ins.bc()),
                )?));
                return Ok(());
            }
            let hint = self.hints.at(ins.bc());
            let table = if ins.op == ScopedPut {
                let Value::Number(level) = slots[out] else {
                    return Err(StorageError::Kind.into());
                };
                if level != f64::from(level as u16)
                    || (level as u16 & 255) > u16::from(bound)
                    || (level >= 256.0 && (level as u16 & 255) == u16::from(bound))
                {
                    return Err(StorageError::Kind.into());
                }
                if level == f64::from(bound) {
                    None
                } else {
                    Some(
                        self.strings
                            .activation_variables(env, level as u16)?
                            .ok_or(StorageError::Kind)?,
                    )
                }
            } else {
                let found =
                    self.strings
                        .variable_binding(Some(env), name, usize::from(bound), hint)?;
                if ins.op == ScopedLoad
                    && let Some((_, binding)) = found
                {
                    slots[out] = binding.value;
                    return Ok(());
                }
                found.map(|(h, _)| h)
            };
            let out = out + usize::from(ins.op == ScopedPut);
            if let Some(table) = table {
                match ins.op {
                    ScopedDelete => slots[out] = Value::Boolean(self.strings.delete(table, name)?),
                    ScopedStore | ScopedPut => {
                        let value = slots[out];
                        if !self.strings.replace_hint(table, name, value, hint)? {
                            // The RHS can delete a saved reference, including while
                            // suspended. SetMutableBinding keeps its original base.
                            if ins.op != ScopedPut {
                                return Err(StorageError::Kind.into());
                            }
                            if self.strict_caller() {
                                return Err(Failure::Thrown(Exception::ReferenceError));
                            }
                            if !self.strings.define(
                                table,
                                objects::copy_key(name)?,
                                Data::ordinary(value),
                                |_, _| false,
                            )? {
                                return Err(StorageError::Kind.into());
                            }
                        }
                    }
                    _ => unreachable!(),
                }
            } else if ins.op == ScopedDelete {
                slots[out] = Value::Boolean(false);
            } else {
                let reference = Failure::Thrown(Exception::ReferenceError);
                let v = self
                    .strings
                    .cell(env, *depth as u8, *cell as u8)?
                    .ok_or(reference)?;
                if ins.op == ScopedLoad {
                    slots[out] = v
                } else if immutable {
                    return Err(Failure::Thrown(Exception::TypeError));
                } else if matches!(*mode, 0 | 3)
                    && !self
                        .strings
                        .set_cell(env, *depth as u8, *cell as u8, slots[out], false)?
                {
                    return Err(reference);
                }
            }
            return Ok(());
        }
        let preflight = ins.op == DeclareName && ins.a & 0x80 != 0;
        if preflight {
            ins.a &= 0x7f;
        }
        let hint = self.hints.at(ins.bc());
        let env = self.calls.eval_environment();
        let resolved = if !saved
            && matches!(
                ins.op,
                DeleteName | LoadName | ProbeName | MissingName | StoreName | StoreLoose
            ) {
            self.strings.variable_binding(env, key, usize::MAX, hint)?
        } else {
            None
        };
        let (dynamic, prior) = if let Some((owner, binding)) = resolved {
            (Some(owner), Some(binding))
        } else {
            let dynamic = if ins.op == DeclareName && matches!(ins.a, 3 | 4) {
                self.strings.variable_owner(env, key, true)?
            } else {
                None
            };
            let prior = if let Some(h) = dynamic.or(self.calls.names) {
                self.strings.own_hint(h, key, hint)?
            } else {
                None
            };
            (dynamic, prior)
        };
        // Script var bindings are global properties. Lexical and local
        // eval bindings remain independent of the object's integrity.
        let prior = if dynamic.is_none()
            && matches!(ins.op, StoreName | StoreLoose | DeleteName | DeclareName)
            && let Some(mut d) = prior
            && d.attributes.enumerable
            && let Some(global) = self.calls.global
            && self.strings.global_bindings_restricted(global, false)?
        {
            d.attributes.configurable = false;
            if self.strings.global_bindings_restricted(global, true)? {
                d.attributes.writable = false;
                if ins.op == StoreLoose {
                    return Ok(());
                }
            }
            Some(d)
        } else {
            prior
        };
        #[cfg(feature = "host-memory")]
        let prior = if prior.is_none()
            && matches!(
                ins.op,
                DeleteName | MissingName | LoadName | ProbeName | StoreName | StoreLoose
            ) {
            self.memory_binding(ins.bc())?
        } else {
            prior
        };
        #[cfg(feature = "host-memory")]
        let key = self.program.text(ins.bc()).ok_or(StorageError::Kind)?;
        if prior.is_none()
            && ins.op != DeclareName
            && self
                .unavailable_globals
                .iter()
                .any(|name| key.iter().copied().eq(name.encode_utf16()))
        {
            return Err(Failure::Unsupported(Feature::HostBinding));
        }
        let index = usize::from(ins.a);
        let physical = if dynamic.is_none()
            && prior.is_none()
            && !(ins.op == DeclareName && matches!(ins.a, 1 | 2))
            && let Some(h) = self.calls.global
        {
            self.strings.member(h, key)?.map(|entry| (h, entry))
        } else {
            None
        };
        if let Some((
            h,
            Data {
                value: Member::Accessor(pair),
                attributes,
            },
        )) = physical
        {
            let (get, set) = pair.methods();
            // Keep lexical and eval bindings ahead of physical properties.
            let slots = self.frame.slots();
            match ins.op {
                LoadName | ProbeName | StoreLoose | StoreName => {
                    return self.global_accessor(ins, h, get, set);
                }
                DeleteName => slots[index] = Value::Boolean(self.strings.delete(h, key)?),
                MissingName => slots[index] = Value::Boolean(false),
                DeclareName if matches!(ins.a, 0 | 3) => {}
                DeclareName if matches!(ins.a, 4 | 5) => {
                    if !attributes.configurable {
                        return Err(Failure::Thrown(Exception::TypeError));
                    }
                    if !preflight {
                        let mut data = Data::ordinary(Value::Undefined);
                        data.attributes.configurable = ins.a == 4;
                        if !self
                            .strings
                            .define(h, objects::copy_key(key)?, data, |_, _| false)?
                        {
                            return Err(Failure::Thrown(Exception::TypeError));
                        }
                    }
                }
                _ => return Err(Failure::Unsupported(Feature::ObjectPrototype)),
            }
            return Ok(());
        }
        // Object-created properties are visible to unqualified identifiers
        // unless a lexical, host or declared Script binding takes priority.
        let property = if dynamic.is_none()
            && prior.is_none()
            && (ins.op != DeclareName || matches!(ins.a, 0 | 3..=5))
        {
            if self.library.is_some_and(|lib| (lib.realm_global)(key)) {
                let h = match self.calls.global {
                    Some(h) => h,
                    None => {
                        let h = self.strings.global_object()?;
                        self.calls.global = Some(h);
                        h
                    }
                };
                global_data(&mut self.strings, self.library, self.calls.names, h, key)?
            } else if let Some((h, entry)) = physical {
                let Member::Value(value) = entry.value else {
                    return Err(StorageError::Kind.into());
                };
                Some((
                    h,
                    Data {
                        value,
                        attributes: entry.attributes,
                    },
                ))
            } else {
                None
            }
        } else {
            None
        };
        if ins.op == DeclareName
            && matches!(ins.a, 1 | 2)
            && let Some(global) = self.calls.global
            && let Some(own) = self.strings.member(global, key)?
            && !own.attributes.configurable
        {
            return Err(Failure::Thrown(Exception::SyntaxError));
        }
        let prior = prior.or(property.map(|(_, d)| d));
        // Script bindings and object properties share the global object's
        // extensibility even when their storage is separate.
        if dynamic.is_none()
            && prior.is_none()
            && (ins.op == StoreLoose || (ins.op == DeclareName && matches!(ins.a, 0 | 3..=5)))
            && let Some(global) = self.calls.global
            && !self.strings.extensible(global)?
            && global_data(
                &mut self.strings,
                self.library,
                self.calls.names,
                global,
                key,
            )?
            .is_none()
        {
            if ins.op == StoreLoose {
                return Ok(());
            }
            return Err(Failure::Thrown(Exception::TypeError));
        }
        let reference = Failure::Thrown(Exception::ReferenceError);
        // Resolution must not read a lexical binding in its temporal dead zone.
        if ins.op == DeleteName {
            let ok = if let Some(d) = prior {
                let owner = dynamic.or(property.map(|p| p.0)).or(self.calls.names);
                if d.attributes.configurable
                    && (d.attributes.enumerable || property.is_some())
                    && let Some(owner) = owner
                {
                    if self.strings.realm().is_some_and(|r| r.bindings == owner) {
                        self.strings.define(
                            owner,
                            objects::copy_key(key)?,
                            Data {
                                value: Value::Undefined,
                                attributes: DELETED,
                            },
                            |_, _| false,
                        )?
                    } else {
                        self.strings.delete(owner, key)?
                    }
                } else {
                    false
                }
            } else {
                true
            };
            self.frame.slots()[index] = Value::Boolean(ok);
            return Ok(());
        }
        // A global lexical declaration shadows the global object's prototype.
        // Inherited data is read from its owner, but a write creates an own
        // property and must never update the prototype's descriptor.
        if prior.is_none()
            && matches!(
                ins.op,
                LoadName | ProbeName | MissingName | StoreName | StoreLoose
            )
        {
            use objects::Found;
            let unsupported = Failure::Unsupported(Feature::PrimitivePrototype);
            let parent = match self.calls.global {
                Some(h) => self.strings.prototype(h)?,
                None => Prototype::Intrinsic,
            };
            let start = match parent {
                Prototype::Link(h) => Some(h),
                Prototype::Null => None,
                Prototype::Intrinsic => {
                    if self.strings.realm().is_none() && objects::intrinsic(key) {
                        (self.library.ok_or(unsupported)?.install)(&mut self.strings)?;
                    }
                    self.strings.realm().map(|realm| realm.object)
                }
            };
            if let Some(h) = start {
                if let Some(global) = self.calls.global
                    && objects::proxy_lookup(&self.strings, h, key, None)?
                {
                    let method =
                        (self.library.ok_or(unsupported)?.reflect)(&mut self.strings, ins.op)?;
                    let receiver = Value::Object(global);
                    let name = Value::String(Key::Literal(ins.bc()));
                    let write = matches!(ins.op, StoreLoose | StoreName);
                    let argument = if write {
                        objects::Argument::Four(
                            Value::Undefined,
                            [
                                receiver,
                                name,
                                self.frame.slots()[index],
                                Value::Boolean(unresolved),
                            ],
                        )
                    } else {
                        let strict = self.strict_caller();
                        objects::Argument::Visit(
                            Value::Undefined,
                            [receiver, name, Value::Boolean(strict)],
                        )
                    };
                    return self.callback(
                        Decoded {
                            op: if write { Set } else { Get },
                            ..ins
                        },
                        objects::Invoke { method, argument },
                    );
                }
                match objects::lookup(
                    &mut self.strings,
                    self.library,
                    self.calls.names,
                    self.calls.global,
                    h,
                    key,
                )? {
                    Found::Absent | Found::InvalidIndex(_) => {}
                    _ if ins.op == MissingName => {
                        self.frame.slots()[index] = Value::Boolean(false);
                        return Ok(());
                    }
                    Found::Accessor { get, set } => {
                        let receiver = match self.calls.global {
                            Some(h) => h,
                            None => {
                                let h = self.strings.global_object()?;
                                self.calls.global = Some(h);
                                h
                            }
                        };
                        return self.global_accessor(ins, receiver, get, set);
                    }
                    Found::Data(_, d) => {
                        if matches!(ins.op, LoadName | ProbeName) {
                            self.frame.slots()[index] = d.value;
                            return Ok(());
                        }
                        if !d.attributes.writable {
                            return if ins.op == StoreLoose {
                                Ok(())
                            } else {
                                Err(Failure::Thrown(Exception::TypeError))
                            };
                        }
                        let global = match self.calls.global {
                            Some(h) => h,
                            None => {
                                let h = self.strings.global_object()?;
                                self.calls.global = Some(h);
                                h
                            }
                        };
                        let mut name = self.strings.buffer(key.len())?;
                        name.extend_from_slice(key);
                        if !self.strings.define(
                            global,
                            name,
                            Data::ordinary(self.frame.slots()[index]),
                            |_, _| false,
                        )? && ins.op == StoreName
                        {
                            return Err(Failure::Thrown(Exception::TypeError));
                        }
                        return Ok(());
                    }
                    _ => return Err(unsupported),
                }
            }
        }
        if ins.op == MissingName {
            self.frame.slots()[index] = Value::Boolean(prior.is_none());
            return Ok(());
        }
        let next = match ins.op {
            DeclareName => {
                let var = matches!(ins.a, 0 | 3..=5);
                if let Some(d) = prior {
                    if property.is_some() && var {
                        if !matches!(ins.a, 4 | 5) {
                            return Ok(());
                        }
                        if !d.attributes.configurable {
                            if !d.attributes.enumerable || !d.attributes.writable {
                                return Err(Failure::Thrown(Exception::TypeError));
                            }
                            return Ok(());
                        }
                    } else if !d.attributes.enumerable || (!var && !d.attributes.configurable) {
                        return Err(Failure::Thrown(Exception::SyntaxError));
                    }
                    if property.is_none()
                        && var
                        && (matches!(ins.a, 3 | 4) || !d.attributes.configurable)
                    {
                        return Ok(());
                    }
                }
                Data {
                    value: if var {
                        prior.map_or(Value::Undefined, |d| d.value)
                    } else {
                        Value::Undefined
                    },
                    attributes: Attributes {
                        enumerable: var,
                        configurable: !var || matches!(ins.a, 3 | 4),
                        writable: ins.a != 2,
                    },
                }
            }
            InitName => {
                let mut d = prior.ok_or(reference)?;
                if d.attributes.enumerable || !d.attributes.configurable {
                    return Err(reference);
                }
                d.value = self.frame.slots()[index];
                d.attributes.configurable = false;
                d
            }
            LoadName | ProbeName | StoreName | StoreLoose => {
                if let Some(mut d) = prior {
                    if property.is_none() && !d.attributes.enumerable && d.attributes.configurable {
                        return Err(reference);
                    }
                    if matches!(ins.op, LoadName | ProbeName) {
                        self.frame.slots()[index] = d.value;
                        return Ok(());
                    }
                    if !d.attributes.writable {
                        if ins.op == StoreLoose
                            && (property.is_some()
                                || (dynamic.is_none() && d.attributes.enumerable))
                        {
                            return Ok(());
                        }
                        return Err(Failure::Thrown(Exception::TypeError));
                    }
                    // Existing lexical and eval bindings keep their descriptor.
                    // Reuse the stored key after TDZ and writability checks.
                    if property.is_none()
                        && let Some(owner) = dynamic.or(self.calls.names)
                        && self.strings.replace_hint(
                            owner,
                            key,
                            self.frame.slots()[index],
                            self.hints.at(ins.bc()),
                        )?
                    {
                        return Ok(());
                    }
                    d.value = self.frame.slots()[index];
                    d
                } else if ins.op == ProbeName {
                    self.frame.slots()[index] = Value::Undefined;
                    return Ok(());
                } else if ins.op == StoreLoose {
                    if dynamic.is_none()
                        && let Some(global) = self.calls.global
                        && !self.strings.extensible(global)?
                    {
                        return Ok(());
                    }
                    Data::ordinary(self.frame.slots()[index])
                } else {
                    return Err(reference);
                }
            }
            _ => unreachable!(),
        };
        if preflight {
            return Ok(());
        }
        let h = if let Some(h) = dynamic {
            h
        } else if let Some((global, _)) = property {
            global
        } else if let Some(h) = self.calls.names {
            h
        } else {
            let h = self.strings.object()?;
            self.strings.set_prototype(h, Prototype::Null)?;
            self.calls.names = Some(h);
            h
        };
        let mut name = Vec::new();
        name.try_reserve_exact(key.len())
            .map_err(|_| StorageError::Allocation)?;
        name.extend_from_slice(key);
        if !self.strings.define(h, name, next, |_, _| false)? {
            return Err(StorageError::Kind.into());
        }
        Ok(())
    }
}
