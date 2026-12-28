//! Array-specific effects use the ordinary property reader for each element.
//! An elision advances length without publishing an undefined field.
use super::*;
use ruvex_heap::{LENGTH, Resize, StorageError};
const RANGE: Failure = Failure::Thrown(Exception::RangeError);

// Until materialized by the realm, a known method cannot be reported absent.
pub(super) fn method(key: &[u16]) -> bool {
    [
        "at",
        "concat",
        "copyWithin",
        "entries",
        "every",
        "fill",
        "filter",
        "find",
        "findIndex",
        "findLast",
        "findLastIndex",
        "flat",
        "flatMap",
        "forEach",
        "includes",
        "indexOf",
        "join",
        "keys",
        "lastIndexOf",
        "map",
        "pop",
        "push",
        "reduce",
        "reduceRight",
        "reverse",
        "shift",
        "slice",
        "some",
        "sort",
        "splice",
        "toReversed",
        "toSorted",
        "toSpliced",
        "unshift",
        "values",
        "with",
    ]
    .iter()
    .any(|name| spelled(key, name))
}

impl Access<'_> {
    pub(in crate::objects) fn resize(
        &mut self,
        h: Handle,
        target: u32,
        state: &mut PropertyState,
    ) -> Result<bool, Failure> {
        match self.heap.resize_step(h, target, true)? {
            Resize::More => {
                state.resize = Some(target);
                Ok(true)
            }
            Resize::Complete(ok) => {
                state.resize = None;
                Ok(ok)
            }
        }
    }
    pub(super) fn number(&self, value: Slot) -> Result<f64, Failure> {
        match value {
            Value::Object(_) => Err(COERCE),
            Value::BigInt { .. } | Value::Symbol(_) => Err(TYPE),
            _ => Ok(text::numeric(
                view(&value, self.program, self.heap),
                self.heap.available(),
            )?),
        }
    }
    pub(in crate::objects) fn array_length(
        &mut self,
        h: Handle,
        value: Slot,
        state: &mut PropertyState,
    ) -> Result<bool, Failure> {
        // Test writability on entry only. Once ToUint32 starts, a callback
        // making length read-only cannot cancel the second ToNumber.
        if matches!(state.conversion.phase, primitive::Phase::Start)
            && state.conversion.first.is_none()
            && !self.heap.length(h)?.ok_or(TYPE)?.attributes.writable
        {
            return Ok(false);
        }
        // ArraySetLength applies ToUint32 and then ToNumber to the original
        // input. A guest conversion may mutate the array or return a different
        // value on the second call. Only primitives allow us to reuse a result.
        let (target, n) = if let Value::Object(receiver) = value {
            loop {
                let Some(result) = self.primitive(receiver, state)? else {
                    return Ok(true);
                };
                let n = self.number(result)?;
                if let Some(target) = state.conversion.first {
                    break (target, n);
                }
                state.conversion = Conversion {
                    first: Some(crate::integer::unsigned(n)),
                    ..Default::default()
                };
            }
        } else {
            let n = self.number(value)?;
            (n as u32, n)
        };
        if f64::from(target) != n {
            return Err(RANGE);
        }
        self.resize(h, target, state)
    }
    pub(crate) fn append(&mut self, base: Slot, value: Option<Slot>) -> Result<(), Failure> {
        let Value::Object(h) = base else {
            return Err(TYPE);
        };
        let n = self.heap.length(h)?.ok_or(TYPE)?.value;
        let next = n.checked_add(1).ok_or(RANGE)?;
        let ok = if let Some(value) = value {
            self.heap.append_element(h, value)?
        } else {
            self.heap.resize_step(h, next, true)? == Resize::Complete(true)
        };
        if !ok {
            return Err(TYPE);
        }
        Ok(())
    }
    pub(crate) fn array_iterator(&self, mut h: Handle) -> Result<bool, Failure> {
        loop {
            if self.heap.is_arguments(h)? || self.heap.realm().is_some_and(|r| r.array == h) {
                return Ok(true);
            }
            if self.global == Some(h) {
                return Err(PROTOTYPE);
            }
            match self.heap.prototype(h)? {
                Prototype::Link(next) => h = next,
                Prototype::Intrinsic => return Ok(self.heap.length(h)?.is_some()),
                Prototype::Null => return Ok(false),
            }
        }
    }
    pub(crate) fn extend(
        &mut self,
        base: Slot,
        source: Slot,
        state: &mut PropertyState,
    ) -> Result<bool, Failure> {
        if state.native_phase != u8::MAX {
            if let Some(key) = self.heap.well_known(&b"iterator".map(u16::from))? {
                return self.protocol_extend(base, source, state, key);
            }
            // An iterator acquired before a callback installs the Symbol
            // binding retains its original method throughout this spread.
            state.native_phase = u8::MAX;
        }
        let cursor = state.cursor;
        let (value, advance) = match source {
            Value::String(_) => {
                let Value::String(s) = view(&source, self.program, self.heap) else {
                    unreachable!()
                };
                let Some(&first) = s.get(cursor) else {
                    return Ok(false);
                };
                // A string iterator yields Unicode code points. Preserve isolated surrogates.
                let n = if (0xd800..=0xdbff).contains(&first)
                    && s.get(cursor + 1)
                        .is_some_and(|v| (0xdc00..=0xdfff).contains(v))
                {
                    2
                } else {
                    1
                };
                let mut units = Vec::new();
                units
                    .try_reserve_exact(n)
                    .map_err(|_| StorageError::Allocation)?;
                units.extend_from_slice(&s[cursor..cursor + n]);
                (Value::String(Key::Dynamic(self.heap.insert(units)?)), n)
            }
            Value::Object(h) => {
                if source == base {
                    return Err(TYPE);
                }
                if cursor == 0 && state.value.is_none() && !self.array_iterator(h)? {
                    return Err(TYPE);
                }
                let v = if let Some(pending) = state.value {
                    pending
                } else {
                    let len = match self.heap.length(h)? {
                        Some(d) => d.value,
                        None => match lookup(
                            self.heap,
                            self.library,
                            self.names,
                            self.global,
                            h,
                            LENGTH,
                        )? {
                            Found::Data(_, d) => self.number(d.value)? as u32,
                            Found::Absent | Found::InvalidIndex(_) => 0,
                            Found::Restricted => return Err(TYPE),
                            _ => return Err(PROTOTYPE),
                        },
                    };
                    if cursor >= len as usize {
                        return Ok(false);
                    }
                    let v = self.read(Op::Get, source, Value::Number(cursor as f64))?;
                    if self.invoke.is_some() {
                        return Ok(true);
                    }
                    v
                };
                (v, 1)
            }
            _ => return Err(TYPE),
        };
        self.append(base, Some(value))?;
        state.value = None;
        state.cursor = cursor.checked_add(advance).ok_or(StorageError::Limit)?;
        Ok(true)
    }
}

// GetIteratorFromMethod, IteratorStep and IteratorValue use a private
// register-visible record. Snapshot next once. The iterator and the latest
// result must survive unrelated getter calls and arbitrary collections.
impl Access<'_> {
    fn protocol_extend(
        &mut self,
        base: Slot,
        source: Slot,
        state: &mut PropertyState,
        key: ruvex_heap::Symbol,
    ) -> Result<bool, Failure> {
        const METHOD: u8 = 0;
        const ITERATOR: u8 = 1;
        const NEXT: u8 = 2;
        const STEP: u8 = 3;
        const RESULT: u8 = 4;
        const DONE: u8 = 5;
        const VALUE: u8 = 6;
        let kind = Failure::Storage(StorageError::Kind);
        let read = |access: &mut Self,
                    state: &mut PropertyState,
                    receiver: Slot,
                    name: &str|
         -> Result<Option<Slot>, Failure> {
            if let Some(v) = state.value.take() {
                return Ok(Some(v));
            }
            let k = super::super::calls::word(name)?;
            let Value::Object(h) = receiver else {
                return Err(TYPE);
            };
            Ok(
                match lookup(
                    access.heap,
                    access.library,
                    access.names,
                    access.global,
                    h,
                    &k,
                )? {
                    Found::Data(_, d) => Some(d.value),
                    Found::Accessor {
                        get: Some(method), ..
                    } => {
                        *access.invoke = Some(Invoke {
                            method,
                            argument: Argument::Get(receiver),
                        });
                        None
                    }
                    Found::Restricted => return Err(TYPE),
                    _ => Some(Value::Undefined),
                },
            )
        };
        match state.native_phase {
            METHOD => {
                let method = if let Some(v) = state.value.take() {
                    v
                } else {
                    let v = self.read(Op::Get, source, Value::Symbol(key))?;
                    if self.invoke.is_some() {
                        return Ok(true);
                    }
                    v
                };
                let Value::Object(method) = method else {
                    return Err(TYPE);
                };
                if !self.heap.is_callable(method)? {
                    return Err(TYPE);
                }
                state.native_phase = ITERATOR;
                *self.invoke = Some(Invoke {
                    method,
                    argument: Argument::Get(source),
                });
            }
            ITERATOR => {
                let Some(v @ Value::Object(_)) = state.value.take() else {
                    return Err(TYPE);
                };
                state.saved = Some(v);
                state.native_phase = NEXT;
            }
            NEXT => {
                let receiver = state.saved.ok_or(kind)?;
                let Some(v) = read(self, state, receiver, "next")? else {
                    return Ok(true);
                };
                let Value::Object(method) = v else {
                    return Err(TYPE);
                };
                if !self.heap.is_callable(method)? {
                    return Err(TYPE);
                }
                let record = self.heap.array()?;
                for (i, x) in [receiver, v].into_iter().enumerate() {
                    self.heap.define_initial_key(
                        record,
                        alloc::borrow::Cow::Borrowed(&ruvex_heap::FieldName::index(i as u32)),
                        Data::ordinary(x),
                    )?;
                }
                state.keys = Some(record);
                state.saved = None;
                state.native_phase = STEP;
            }
            STEP => {
                let r = state.keys.ok_or(kind)?;
                let receiver = super::super::calls::item(self.heap, r, 0)?;
                let Value::Object(method) = super::super::calls::item(self.heap, r, 1)? else {
                    return Err(kind);
                };
                *self.invoke = Some(Invoke {
                    method,
                    argument: Argument::Get(receiver),
                });
                state.native_phase = RESULT;
            }
            RESULT => {
                let Some(v @ Value::Object(_)) = state.value.take() else {
                    return Err(TYPE);
                };
                state.saved = Some(v);
                state.native_phase = DONE;
            }
            DONE => {
                let Some(v) = read(self, state, state.saved.ok_or(kind)?, "done")? else {
                    return Ok(true);
                };
                if crate::truthy(v, self.program, self.heap) {
                    return Ok(false);
                }
                state.native_phase = VALUE;
            }
            VALUE => {
                let Some(v) = read(self, state, state.saved.ok_or(kind)?, "value")? else {
                    return Ok(true);
                };
                self.append(base, Some(v))?;
                state.saved = None;
                state.native_phase = STEP;
            }
            _ => return Err(kind),
        }
        Ok(true)
    }
}
