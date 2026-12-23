//! A super reference fixes the lookup base independently of the receiver.
use super::*;
use ruvex_heap::{Attributes, NumericKey};

impl Access<'_> {
    pub(crate) fn home_prototype(&self, home: Slot) -> Result<Slot, Failure> {
        let Value::Object(h) = home else {
            return Err(TYPE);
        };
        match self.heap.prototype(h)? {
            Prototype::Link(parent) => Ok(Value::Object(parent)),
            Prototype::Null => Ok(Value::Null),
            Prototype::Intrinsic => Err(PROTOTYPE),
        }
    }

    fn super_data(
        &mut self,
        receiver: Handle,
        key: Vec<u16>,
        value: Slot,
        state: &mut PropertyState,
    ) -> Result<bool, Failure> {
        // OrdinarySetWithOwnDescriptor inspects only the receiver's own
        // descriptor. Its prototype cannot supply a second setter.
        let mut next = Data::ordinary(value);
        let own = self.heap.observed_member(receiver, &key)?;
        if let Some(own) = own {
            if !matches!(own.value, Member::Value(_)) || !own.attributes.writable {
                return Ok(false);
            }
            next.attributes = own.attributes;
        }
        if key == ruvex_heap::LENGTH && self.heap.length(receiver)?.is_some() {
            return self.array_length(receiver, value, state);
        }
        match self.heap.numeric_key(receiver, &key)? {
            NumericKey::Ordinary => Ok(self.heap.define(receiver, key, next, |_, _| false)?),
            // DefineOwnProperty rejects a missing element before conversion.
            NumericKey::Element(i) if own.is_some() => {
                let input = if let Value::Object(h) = value {
                    let Some(v) = self.primitive(h, state)? else {
                        return Ok(true);
                    };
                    v
                } else {
                    value
                };
                let n = self.element_value(receiver, input)?;
                self.heap.write_indexed(receiver, i, n)?;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    pub(crate) fn write_super(
        &mut self,
        op: Op,
        base: Slot,
        receiver: Slot,
        index: Slot,
        value: Slot,
        state: &mut PropertyState,
    ) -> Result<(), Failure> {
        let Value::Object(parent) = base else {
            return Err(TYPE);
        };
        let rejected = if op == Op::StrictSetSuper {
            Err(TYPE)
        } else {
            Ok(())
        };
        if let Some(length) = state.resize {
            let Value::Object(h) = receiver else {
                return Err(TYPE);
            };
            return if self.resize(h, length, state)? {
                Ok(())
            } else {
                rejected
            };
        }
        let (found, name) = if let Value::Symbol(id) = index {
            (lookup_symbol(self.heap, parent, id)?, None)
        } else {
            let name = self.key(index)?;
            (
                lookup(
                    self.heap,
                    self.library,
                    self.names,
                    self.global,
                    parent,
                    &name,
                )?,
                Some(name),
            )
        };
        match found {
            Found::InvalidIndex(owner) => {
                if self.heap.immutable_view(owner)? {
                    return if op == Op::StrictSetSuper {
                        Err(TYPE)
                    } else {
                        Ok(())
                    };
                }
                // Integer-indexed assignment ignores an invalid index on a
                // distinct receiver. A direct store still converts the value.
                if matches!(receiver, Value::Object(h) if h == owner) {
                    let set = if op == Op::StrictSetSuper {
                        Op::StrictSet
                    } else {
                        Op::Set
                    };
                    self.write(set, receiver, index, value, state)?;
                }
                return Ok(());
            }
            Found::Restricted => return Err(TYPE),
            Found::Intrinsic => return Err(PROTOTYPE),
            Found::Accessor {
                set: Some(method), ..
            } => {
                *self.invoke = Some(Invoke {
                    method,
                    argument: Argument::Set(receiver, value),
                });
                return Ok(());
            }
            Found::Accessor { .. } => return rejected,
            Found::Data(_, data) if !data.attributes.writable => return rejected,
            _ => {}
        }
        let Value::Object(h) = receiver else {
            return rejected;
        };
        if self.global == Some(h) {
            return Err(PROTOTYPE);
        }
        let ok = if let Some(key) = name {
            self.super_data(h, key, value, state)?
        } else {
            let Value::Symbol(id) = index else {
                unreachable!()
            };
            let mut attributes = Attributes::ORDINARY;
            if let Some(own) = self.heap.symbol_member(h, id)? {
                if !matches!(own.value, Member::Value(_)) || !own.attributes.writable {
                    return rejected;
                }
                attributes = own.attributes;
            }
            self.heap.define_symbol(
                h,
                id,
                Data {
                    value: Member::Value(value),
                    attributes,
                },
                false,
            )?
        };
        if ok { Ok(()) } else { rejected }
    }
}
