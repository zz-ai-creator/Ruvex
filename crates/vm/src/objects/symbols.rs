//! Symbol lookup never performs index recognition or name coercion.
use super::*;
use ruvex_heap::{Attributes, Symbol};

// Symbol keys live on the receiver itself, including the global object.
// Only string keys can be backed by a separate binding table.
pub(crate) fn lookup_symbol(heap: &Heap, h: Handle, key: Symbol) -> Result<Found, Failure> {
    walk_symbol(heap, h, key, false)?.ok_or(PROTOTYPE)
}

// A symbol already identifies its property. Keep the original receiver
// for the first visible getter or proxy while walking each link once.
fn walk_symbol(
    heap: &Heap,
    h: Handle,
    key: Symbol,
    intercept: bool,
) -> Result<Option<Found>, Failure> {
    use ruvex_heap::SymbolLookup;
    let (owner, d) = match heap.resolve_symbol(h, key, intercept)? {
        SymbolLookup::Proxy => return Ok(None),
        SymbolLookup::Absent => return Ok(Some(Found::Absent)),
        SymbolLookup::Own(owner, data) => (owner, data),
    };
    Ok(Some(match d.value {
        Member::Accessor(pair) => Found::Accessor {
            get: pair.get(),
            set: pair.set(),
        },
        Member::Value(value) => Found::Data(
            owner,
            Data {
                value,
                attributes: d.attributes,
            },
        ),
        _ => return Err(ruvex_heap::StorageError::Kind.into()),
    }))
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
        let intercept = op == Op::Get && matches!(base, Value::Object(_));
        let Some(d) = walk_symbol(self.heap, h, key, intercept)? else {
            return self.proxy_get(base, Value::Symbol(key), receiver);
        };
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
        let mut attrs = Attributes::ORDINARY;
        attrs.enumerable = !matches!(op, Op::ClassMethod | Op::ClassGetter | Op::ClassSetter);
        let member = match op {
            Op::Getter | Op::Setter | Op::ClassGetter | Op::ClassSetter => {
                let Value::Object(method) = value else {
                    return Err(TYPE);
                };
                let (mut get, mut set) = match self.heap.symbol_member(h, key)?.map(|d| d.value) {
                    Some(Member::Accessor(pair)) => pair.methods(),
                    _ => (None, None),
                };
                if matches!(op, Op::Getter | Op::ClassGetter) {
                    get = Some(method)
                } else {
                    set = Some(method)
                }
                attrs.writable = false;
                Member::accessor(get, set)?
            }
            Op::Define | Op::ClassMethod => Member::Value(value),
            _ => {
                match lookup_symbol(self.heap, h, key)? {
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
