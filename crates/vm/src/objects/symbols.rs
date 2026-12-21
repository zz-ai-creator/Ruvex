//! Symbol lookup never performs index recognition or name coercion.
use super::*;
use ruvex_heap::{Attributes, Symbol};

pub(crate) fn lookup_symbol(
    heap: &Heap,
    global: Option<Handle>,
    mut h: Handle,
    key: Symbol,
) -> Result<Found, Failure> {
    loop {
        if Some(h) == global {
            return Err(PROTOTYPE);
        }
        if let Some(d) = heap.symbol_member(h, key)? {
            return Ok(match d.value {
                Member::Accessor { get, set } => Found::Accessor { get, set },
                Member::Value(value) => Found::Data(
                    h,
                    Data {
                        value,
                        attributes: d.attributes,
                    },
                ),
                _ => return Err(ruvex_heap::StorageError::Kind.into()),
            });
        }
        match heap.prototype(h)? {
            Prototype::Link(parent) => h = parent,
            _ => return Ok(Found::Absent),
        }
    }
}
impl Access<'_> {
    fn symbol_base(&mut self, base: Slot) -> Result<Handle, Failure> {
        match base {
            Value::Object(h) => Ok(h),
            Value::String(_) => Ok(self.heap.realm().ok_or(PROTOTYPE)?.string),
            _ => {
                let s = ruvex_heap::Scalar::from_value(base).ok_or(TYPE)?;
                Ok((self.library.ok_or(PROTOTYPE)?.scalar_prototype)(
                    self.heap, s,
                )?)
            }
        }
    }
    pub(super) fn read_symbol(
        &mut self,
        op: Op,
        base: Slot,
        key: Symbol,
        receiver: Slot,
    ) -> Result<Slot, Failure> {
        if matches!(op, Op::Delete | Op::StrictDelete) {
            let ok = if let Value::Object(h) = base {
                if self.global == Some(h) {
                    return Err(PROTOTYPE);
                }
                self.heap.delete_symbol(h, key)?
            } else {
                true
            };
            if !ok && op == Op::StrictDelete {
                return Err(TYPE);
            }
            return Ok(Value::Boolean(ok));
        }
        if op == Op::Has && !matches!(base, Value::Object(_)) {
            return Err(TYPE);
        }
        let h = self.symbol_base(base)?;
        let d = lookup_symbol(self.heap, self.global, h, key)?;
        if op == Op::Has {
            return Ok(Value::Boolean(!matches!(d, Found::Absent)));
        }
        match d {
            Found::Data(_, d) => Ok(d.value),
            Found::Accessor {
                get: Some(method), ..
            } => {
                *self.invoke = Some(Invoke {
                    method,
                    argument: Argument::Get(receiver),
                });
                Ok(Value::Undefined)
            }
            _ => Ok(Value::Undefined),
        }
    }
    pub(super) fn write_symbol(
        &mut self,
        op: Op,
        base: Slot,
        key: Symbol,
        value: Slot,
    ) -> Result<Slot, Failure> {
        let h = self.symbol_base(base)?;
        if self.global == Some(h) {
            return Err(PROTOTYPE);
        }
        let mut attrs = Attributes::ORDINARY;
        attrs.enumerable = !matches!(op, Op::ClassMethod | Op::ClassGetter | Op::ClassSetter);
        let member = match op {
            Op::Getter | Op::Setter | Op::ClassGetter | Op::ClassSetter => {
                let Value::Object(method) = value else {
                    return Err(TYPE);
                };
                let (mut get, mut set) = match self.heap.symbol_member(h, key)?.map(|d| d.value) {
                    Some(Member::Accessor { get, set }) => (get, set),
                    _ => (None, None),
                };
                if matches!(op, Op::Getter | Op::ClassGetter) {
                    get = Some(method)
                } else {
                    set = Some(method)
                }
                attrs.writable = false;
                Member::Accessor { get, set }
            }
            Op::Define | Op::ClassMethod => Member::Value(value),
            _ => {
                match lookup_symbol(self.heap, self.global, h, key)? {
                    Found::Accessor { set, .. } => {
                        if let Some(method) = set {
                            *self.invoke = Some(Invoke {
                                method,
                                argument: Argument::Set(base, value),
                            });
                        } else if op != Op::Set {
                            return Err(TYPE);
                        }
                        return Ok(base);
                    }
                    Found::Data(_, d) if !d.attributes.writable => {
                        return if op == Op::Set { Ok(base) } else { Err(TYPE) };
                    }
                    Found::Data(owner, d) if owner == h => attrs = d.attributes,
                    _ => {}
                }
                Member::Value(value)
            }
        };
        let ok = matches!(base, Value::Object(_))
            && self.heap.define_symbol(
                h,
                key,
                Data {
                    value: member,
                    attributes: attrs,
                },
                false,
            )?;
        if !ok && op != Op::Set {
            return Err(TYPE);
        }
        Ok(base)
    }
}
