//! Task-private Script bindings. No handle for this table escapes to a guest.
//! Use the existing traced data store and bounded key accounting. A variable
//! is enumerable, a lexical name is not. Configurable marks a provisional
//! entry (an implicit global or an uninitialized lexical declaration).
use super::*;
use alloc::vec::Vec;
use ruvex_bytecode::Decoded;
use ruvex_heap::{Attributes, Data, Prototype};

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
        let prior = if let Some(h) = self.calls.names {
            self.strings.own(h, key)?
        } else {
            None
        };
        #[cfg(feature = "host-memory")]
        let prior =
            if prior.is_none() && matches!(ins.op, LoadName | ProbeName | StoreName | StoreLoose) {
                self.memory_binding(key)?
            } else {
                prior
            };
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
        let reference = Failure::Thrown(Exception::ReferenceError);
        let next = match ins.op {
            DeclareName => {
                let var = ins.a == 0;
                if let Some(d) = prior {
                    if !d.attributes.enumerable || (!var && !d.attributes.configurable) {
                        return Err(Failure::Thrown(Exception::SyntaxError));
                    }
                    if var && !d.attributes.configurable {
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
                        configurable: !var,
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
                    if !d.attributes.enumerable && d.attributes.configurable {
                        return Err(reference);
                    }
                    if matches!(ins.op, LoadName | ProbeName) {
                        self.frame.slots()[index] = d.value;
                        return Ok(());
                    }
                    if !d.attributes.writable {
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
        let h = if let Some(h) = self.calls.names {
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
