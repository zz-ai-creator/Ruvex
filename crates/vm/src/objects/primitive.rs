//! Ordinary conversions use a paid callback and resume at the same opcode.
use super::*;
use ruvex_heap::StorageError;

#[derive(Clone, Copy, Default)]
pub(crate) struct Conversion {
    pub(super) first: Option<u32>,
    pub(super) second: bool,
    pub(super) phase: Phase,
}

#[derive(Clone, Copy, Default)]
pub(super) enum Phase {
    #[default]
    Start,
    SpecialGetter,
    SpecialResult,
    Lookup,
    Getter,
    Result,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Hint {
    Default,
    Number,
    Numeric,
    String,
}

impl Access<'_> {
    // Preserve the left primitive while a getter or method converts the right.
    // Even identical register indices require two conversions. The caller
    // registers keep both original receivers live until the operation ends.
    #[cold]
    pub(crate) fn operands(
        &mut self,
        left: Slot,
        right: Slot,
        hint: Hint,
        state: &mut PropertyState,
    ) -> Result<Option<[Slot; 2]>, Failure> {
        let a = match (state.saved, left) {
            (Some(done), _) => done,
            (None, Value::Object(h)) => {
                let Some(value) = self.coerce_primitive(h, state, hint)? else {
                    return Ok(None);
                };
                state.conversion = Conversion::default();
                value
            }
            (None, v) => v,
        };
        // Numeric operators perform ToNumeric on the left before touching
        // the right operand. Addition and relational comparisons coerce both.
        if hint == Hint::Numeric && matches!(a, Value::Symbol(_)) {
            return Err(Failure::Thrown(Exception::TypeError));
        }
        let b = if let Value::Object(h) = right {
            state.saved = Some(a);
            let Some(value) = self.coerce_primitive(h, state, hint)? else {
                return Ok(None);
            };
            value
        } else {
            right
        };
        Ok(Some([a, b]))
    }

    pub(super) fn primitive(
        &mut self,
        receiver: Handle,
        state: &mut PropertyState,
    ) -> Result<Option<Slot>, Failure> {
        self.coerce_primitive(receiver, state, Hint::Number)
    }
    fn conversion_get(&mut self, object: Slot, key: Slot) -> Result<(), Failure> {
        let method = (self.library.ok_or(PROTOTYPE)?.reflect)(self.heap, Op::Get)?;
        *self.invoke = Some(Invoke {
            method,
            argument: Argument::Visit(Value::Undefined, [object, key, object]),
        });
        Ok(())
    }

    pub(crate) fn coerce_primitive(
        &mut self,
        receiver: Handle,
        state: &mut PropertyState,
        hint: Hint,
    ) -> Result<Option<Slot>, Failure> {
        let conversion = &mut state.conversion;
        let object = Value::Object(receiver);
        if matches!(
            conversion.phase,
            Phase::Start | Phase::SpecialGetter | Phase::SpecialResult
        ) {
            let method = match conversion.phase {
                Phase::SpecialResult => {
                    let v = state.value.take().ok_or(StorageError::Kind)?;
                    return if matches!(v, Value::Object(_)) {
                        Err(TYPE)
                    } else {
                        Ok(Some(v))
                    };
                }
                Phase::SpecialGetter => state.value.take().ok_or(StorageError::Kind)?,
                _ => {
                    if let Some(k) = self.heap.well_known(&b"toPrimitive".map(u16::from))? {
                        if self.proxy_lookup(receiver, &[], Some(k))? {
                            conversion.phase = Phase::SpecialGetter;
                            self.conversion_get(object, Value::Symbol(k))?;
                            return Ok(None);
                        }
                        match lookup_symbol(self.heap, receiver, k)? {
                            Found::Data(_, d) => d.value,
                            Found::Accessor {
                                get: Some(method), ..
                            } => {
                                conversion.phase = Phase::SpecialGetter;
                                *self.invoke = Some(Invoke {
                                    method,
                                    argument: Argument::Get(object),
                                });
                                return Ok(None);
                            }
                            _ => Value::Undefined,
                        }
                    } else {
                        Value::Undefined
                    }
                }
            };
            if !matches!(method, Value::Undefined | Value::Null) {
                let Value::Object(f) = method else {
                    return Err(TYPE);
                };
                if !self.heap.is_callable(f)? {
                    return Err(TYPE);
                }
                let key = match hint {
                    Hint::Default => "default",
                    Hint::Number | Hint::Numeric => "number",
                    Hint::String => "string",
                };
                let root = self.heap.realm().ok_or(StorageError::Kind)?.registry;
                let text = self
                    .heap
                    .own(root, &super::super::calls::word(key)?)?
                    .ok_or(StorageError::Kind)?
                    .value;
                *self.invoke = Some(Invoke {
                    method: f,
                    argument: Argument::Pass(object, text),
                });
                conversion.phase = Phase::SpecialResult;
                return Ok(None);
            }
            conversion.phase = Phase::Lookup;
        }
        loop {
            let string_first = hint == Hint::String;
            let string = string_first != conversion.second;
            let candidate = match conversion.phase {
                Phase::Lookup => {
                    let k = super::super::calls::word(if string { "toString" } else { "valueOf" })?;
                    if self.proxy_lookup(receiver, &k, None)? {
                        conversion.phase = Phase::Getter;
                        let key = Value::String(Key::Dynamic(self.heap.insert(k)?));
                        self.conversion_get(object, key)?;
                        return Ok(None);
                    }
                    // Script variables may shadow inherited conversion methods.
                    // Keep accessor dispatch on the ordinary continuation path.
                    let found = if (self.global == Some(receiver)
                        || self.heap.is_realm_global(receiver)?)
                        && let Some((owner, d)) = super::super::names::global_data(
                            self.heap,
                            self.library,
                            self.names,
                            receiver,
                            &k,
                        )? {
                        Found::Data(owner, d)
                    } else {
                        lookup(
                            self.heap,
                            self.library,
                            self.names,
                            self.global.filter(|&g| g != receiver),
                            receiver,
                            &k,
                        )?
                    };
                    match found {
                        Found::Data(_, d) => d.value,
                        Found::Restricted => return Err(TYPE),
                        Found::Accessor {
                            get: Some(method), ..
                        } => {
                            conversion.phase = Phase::Getter;
                            *self.invoke = Some(Invoke {
                                method,
                                argument: Argument::Get(object),
                            });
                            return Ok(None);
                        }
                        Found::Intrinsic if string => return Err(COERCE),
                        _ => Value::Undefined,
                    }
                }
                Phase::Getter => state.value.take().ok_or(StorageError::Kind)?,
                Phase::Result => {
                    let v = state.value.take().ok_or(StorageError::Kind)?;
                    if !matches!(v, Value::Object(_)) {
                        return Ok(Some(v));
                    }
                    Value::Undefined
                }
                _ => return Err(StorageError::Kind.into()),
            };
            if let Value::Object(method) = candidate {
                if self.heap.is_callable(method)? {
                    conversion.phase = Phase::Result;
                    *self.invoke = Some(Invoke {
                        method,
                        argument: Argument::Get(object),
                    });
                    return Ok(None);
                }
            }
            if conversion.second {
                return Err(TYPE);
            }
            conversion.second = true;
            conversion.phase = Phase::Lookup;
        }
    }
}
