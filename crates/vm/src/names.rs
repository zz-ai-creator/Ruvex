//! Task-private Script bindings. No handle for this table escapes to a guest.
//! Use the existing traced data store and bounded key accounting. A variable
//! is enumerable, a lexical name is not. Configurable marks a provisional
//! entry (an implicit global or an uninitialized lexical declaration).
use super::*;
use alloc::vec::Vec;
use ruvex_bytecode::Decoded;
use ruvex_heap::{Attributes, Data, Prototype};

// Private realm entries are normally writable methods. A deleted entry
// retains its key to inhibit lazy installation and releases its value.
// Subsequent ordinary assignments create properties on the receiver.
pub(super) const DELETED: Attributes = Attributes {
    configurable: true,
    enumerable: false,
    writable: false,
};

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
    if let Some(table) = names
        && let Some(d) = heap.own(table, key)?
        && d.attributes.enumerable
    {
        return Ok(Some((table, d)));
    }
    if let Some(d) = heap.own(global, key)? {
        return Ok(Some((global, d)));
    }
    let lib = library.ok_or(Failure::Unsupported(Feature::ObjectPrototype))?;
    if heap.realm().is_none() {
        (lib.install)(heap)?;
    }
    let bindings = heap.realm().ok_or(StorageError::Kind)?.bindings;
    if let Some(d) = heap.own(bindings, key)? {
        return Ok((d.attributes != DELETED).then_some((bindings, d)));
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
        return Ok(Some((bindings, data)));
    }
    (lib.install_global)(heap, key)?;
    let found = heap.own(bindings, key)?;
    if found.is_none() && (lib.unavailable_intrinsic)(key) {
        return Err(Failure::Unsupported(Feature::HostBinding));
    }
    Ok(found.map(|d| (bindings, d)))
}

impl Task<'_> {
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

    pub(super) fn script_name(&mut self, ins: Decoded) -> Result<(), Failure> {
        use Op::*;
        let key = self.program.text(ins.bc()).ok_or(StorageError::Kind)?;
        if matches!(
            ins.op,
            ScopedLoad | ScopedStore | ScopedDelete | ScopedResolve | ScopedPut
        ) {
            let [depth, cell, mode, name @ ..] = key else {
                return Err(StorageError::Kind.into());
            };
            let env = self.calls.eval_environment().ok_or(StorageError::Kind)?;
            let out = usize::from(ins.a);
            let slots = self.frame.slots();
            if ins.op == ScopedResolve {
                slots[out] = Value::Number(f64::from(self.strings.variable_depth(
                    env,
                    name,
                    *depth as u8,
                )?));
                return Ok(());
            }
            let table = if ins.op == ScopedPut {
                let Value::Number(level) = slots[out] else {
                    return Err(StorageError::Kind.into());
                };
                if level != f64::from(level as u8) || level > f64::from(*depth) {
                    return Err(StorageError::Kind.into());
                }
                if level == f64::from(*depth) {
                    None
                } else {
                    Some(
                        self.strings
                            .activation_variables(env, level as u8)?
                            .ok_or(StorageError::Kind)?,
                    )
                }
            } else {
                self.strings
                    .variable_before(Some(env), name, false, usize::from(*depth))?
            };
            let out = out + usize::from(ins.op == ScopedPut);
            if let Some(table) = table {
                match ins.op {
                    ScopedDelete => slots[out] = Value::Boolean(self.strings.delete(table, name)?),
                    ScopedStore | ScopedPut => {
                        if !self.strings.replace_data(table, name, slots[out])? {
                            return Err(StorageError::Kind.into());
                        }
                    }
                    _ => {
                        slots[out] = self
                            .strings
                            .own(table, name)?
                            .ok_or(StorageError::Kind)?
                            .value
                    }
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
                } else if *mode == 1 {
                    return Err(Failure::Thrown(Exception::TypeError));
                } else if *mode == 0
                    && !self
                        .strings
                        .set_cell(env, *depth as u8, *cell as u8, slots[out], false)?
                {
                    return Err(reference);
                }
            }
            return Ok(());
        }
        let dynamic = if matches!(
            ins.op,
            DeleteName | LoadName | ProbeName | MissingName | StoreName | StoreLoose
        ) || (ins.op == DeclareName && ins.a >= 3)
        {
            self.strings.variable_owner(
                self.calls.eval_environment(),
                key,
                ins.op == DeclareName,
            )?
        } else {
            None
        };
        let prior = if let Some(h) = dynamic.or(self.calls.names) {
            self.strings.own(h, key)?
        } else {
            None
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
        // Object-created properties are visible to unqualified identifiers
        // unless a lexical, host or declared Script binding takes priority.
        let property = if dynamic.is_none()
            && prior.is_none()
            && (ins.op != DeclareName || matches!(ins.a, 0 | 3 | 4))
            && let Some(h) = self.calls.global
        {
            self.strings.own(h, key)?.map(|d| (h, d))
        } else {
            None
        };
        let prior = prior.or(property.map(|(_, d)| d));
        // Script bindings and object properties share the global object's
        // extensibility even when their storage is separate.
        if dynamic.is_none()
            && prior.is_none()
            && (ins.op == StoreLoose || (ins.op == DeclareName && matches!(ins.a, 0 | 3 | 4)))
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
                    self.strings.delete(owner, key)?
                } else {
                    false
                }
            } else {
                true
            };
            self.frame.slots()[index] = Value::Boolean(ok);
            return Ok(());
        }
        if ins.op == MissingName {
            self.frame.slots()[index] = Value::Boolean(prior.is_none());
            return Ok(());
        }
        let next = match ins.op {
            DeclareName => {
                let var = matches!(ins.a, 0 | 3 | 4);
                if let Some(d) = prior {
                    if property.is_some() && var {
                        if ins.a != 4 {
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
                    if property.is_none() && var && (ins.a >= 3 || !d.attributes.configurable) {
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
                        configurable: !var || ins.a >= 3,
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
                        if property.is_some() && ins.op == StoreLoose {
                            return Ok(());
                        }
                        return Err(Failure::Thrown(Exception::TypeError));
                    }
                    d.value = self.frame.slots()[index];
                    d
                } else if ins.op == ProbeName {
                    self.frame.slots()[index] = Value::Undefined;
                    return Ok(());
                } else if ins.op == StoreLoose {
                    Data::ordinary(self.frame.slots()[index])
                } else {
                    return Err(reference);
                }
            }
            _ => unreachable!(),
        };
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
