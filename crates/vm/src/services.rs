//! Trusted library boundary. The ordinary interpreter has no dependency
//! on the registry or algorithms. Each step borrows the paid caller window.
use super::*;
use alloc::vec::Vec;
use core::num::NonZeroU16;
use ruvex_bytecode::Decoded;
use ruvex_heap::{Data, PropertyValue};

pub struct Library {
    pub scalar_prototype: fn(&mut Heap, ruvex_heap::Scalar) -> Result<Handle, StorageError>,
    pub install: fn(&mut Heap) -> Result<(), StorageError>,
    /// Materialize a missing standard binding in an installed realm.
    pub install_global: fn(&mut Heap, &[u16]) -> Result<(), StorageError>,
    pub error: fn(&mut Heap, Exception) -> Result<Handle, StorageError>,
    pub classify: fn(&Heap, Handle) -> Option<Exception>,
    /// Only these callbacks may finish within their caller's paid word.
    pub synchronous: fn(NonZeroU16) -> bool,
    pub step: fn(&mut Invocation<'_>) -> Result<Option<PropertyValue>, Failure>,
}

use calls::{Arguments, Forward};

pub struct Invocation<'a> {
    library: &'static Library,
    pub code: NonZeroU16,
    pub construct: bool,
    enclosing: &'a calls::Calls,
    pub receiver: Slot,
    pub count: u32,
    pub cursor: usize,
    pub phase: u8,
    pub length: u64,
    pub output: Option<Handle>,
    pub saved: Option<Slot>,
    pub heap: &'a mut Heap,
    program: &'a Program,
    input: Arguments,
    registers: &'a [Slot],
    forward: Option<Forward>,
    work: &'a mut u64,
    global: Option<Handle>,
    reply: Option<Slot>,
    catch: objects::Catch,
    raising: Option<Slot>,
    pending: Option<objects::Invoke>,
    conversion: objects::Conversion,
}
const UNSUPPORTED: Failure = Failure::Unsupported(Feature::ObjectPrototype);

/// A wrapper must be able to supply indexed values independently of the
/// caller's constant pool. Share managed strings and copy literals once.
pub(super) fn box_string(heap: &mut Heap, program: &Program, key: Key) -> Result<Slot, Failure> {
    let proto = heap.realm().ok_or(UNSUPPORTED)?.string;
    let backing = match key {
        Key::Empty => None,
        Key::Dynamic(id) => Some(id),
        _ => {
            let Value::String(text) = view(Value::String(key), program, heap) else {
                unreachable!()
            };
            if text.is_empty() {
                None
            } else {
                let mut owned = heap.buffer(text.len())?;
                owned.extend_from_slice(text);
                Some(heap.insert(owned)?)
            }
        }
    };
    Ok(Value::Object(heap.string_object(backing, proto)?))
}

impl Invocation<'_> {
    pub fn string_object(&mut self, key: Key) -> Result<Slot, Failure> {
        box_string(self.heap, self.program, key)
    }
    pub fn argument(&self, i: u32) -> Result<Slot, Failure> {
        Ok(self.input.get(self.heap, self.registers, i)?)
    }

    /// Schedule a call at the next paid step, using the current actuals after
    /// the first argument. The original register window stays immutable.
    pub fn forward_rest(&mut self, target: Handle, receiver: Slot) {
        let mut args = self.input;
        if args.count != 0 {
            args.first += 1;
            args.count -= 1;
        }
        self.forward = Some(Forward {
            target,
            receiver,
            args,
        });
    }

    /// Only a freshly assembled, private dense list can serve as call input.
    pub fn forward_list(
        &mut self,
        target: Handle,
        receiver: Slot,
        list: Option<Handle>,
    ) -> Result<(), Failure> {
        let count = match list {
            None => 0,
            Some(h) => calls::list(self.heap, Value::Object(h))?.1,
        };
        self.forward = Some(Forward {
            target,
            receiver,
            args: Arguments {
                list,
                first: 0,
                count,
            },
        });
        Ok(())
    }
    /// Recognize the same intrinsic array and arguments iterators as spread.
    pub fn array_iterator(&mut self, owner: Handle) -> Result<bool, Failure> {
        self.access().array_iterator(owner)
    }
    pub fn building_text(&self, owner: Handle) -> bool {
        self.enclosing.building_text(self.heap, owner)
    }
    pub fn protected_global(&self, h: Handle) -> bool {
        self.global == Some(h)
    }
    pub fn same(&self, a: Slot, b: Slot) -> bool {
        match (a, b) {
            (Value::Object(a), Value::Object(b)) => a == b,
            (Value::Object(_), _) | (_, Value::Object(_)) => false,
            _ => view(a, self.program, self.heap).same_value(view(b, self.program, self.heap)),
        }
    }
    pub fn truthy(&self, v: Slot) -> bool {
        matches!(v, Value::Object(_)) || view(v, self.program, self.heap).truthy()
    }
    pub fn number(&self, value: Slot) -> Result<f64, Failure> {
        match value {
            Value::Object(_) => Err(Failure::Unsupported(Feature::ObjectCoercion)),
            Value::BigInt { .. } | Value::Symbol(_) => Err(Failure::Thrown(Exception::TypeError)),
            _ => Ok(text::numeric(
                view(value, self.program, self.heap),
                self.heap.available(),
            )?),
        }
    }
    pub fn string_units(&self, value: Slot) -> Option<&[u16]> {
        if let Value::String(_) = value {
            if let Value::String(s) = view(value, self.program, self.heap) {
                return Some(s);
            }
        }
        None
    }
    pub fn string_length(&self, value: Slot) -> Option<usize> {
        self.string_units(value).map(<[u16]>::len)
    }
    /// ToString as an owned UTF-16 sequence. For property names use name_step.
    pub fn key_step(&mut self, value: Slot) -> Result<Option<Vec<u16>>, Failure> {
        self.primitive_step(value, true)?
            .map(|v| self.property_key(v))
            .transpose()
    }
    /// ToString for one operand. Preserve an existing string, including a
    /// literal returned by a getter or by the selected conversion method.
    pub fn string_step(&mut self, value: Slot) -> Result<Option<Slot>, Failure> {
        let Some(primitive) = self.primitive_step(value, true)? else {
            return Ok(None);
        };
        if matches!(primitive, Value::String(_)) {
            return Ok(Some(primitive));
        }
        let units = self.property_key(primitive)?;
        Ok(Some(Value::String(Key::Dynamic(self.heap.insert(units)?))))
    }

    /// Number hint, including observable valueOf / toString getters.
    pub fn number_step(&mut self, value: Slot) -> Result<Option<f64>, Failure> {
        self.primitive_step(value, false)?
            .map(|v| self.number(v))
            .transpose()
    }
    /// Only explicit Number conversion accepts a BigInt primitive.
    pub fn explicit_number_step(&mut self, value: Slot) -> Result<Option<f64>, Failure> {
        let Some(v) = self.primitive_step(value, false)? else {
            return Ok(None);
        };
        if let Value::BigInt { negative, words } = view(v, self.program, self.heap) {
            return Ok(Some(ruvex_integer::Ref::new(negative, words).as_number()));
        }
        Ok(Some(self.number(v)?))
    }

    /// The explicit BigInt conversion accepts integral Numbers. Width
    /// operations instead use ToBigInt and must reject Number operands.
    pub fn bigint_step(
        &mut self,
        value: Slot,
        width: Option<(u64, bool)>,
    ) -> Result<Option<Slot>, Failure> {
        use ruvex_integer::{Budget, Integer};
        let Some(v) = self.primitive_step(value, false)? else {
            return Ok(None);
        };
        let mut budget = Budget::new(self.work, self.heap.available());
        let primitive = view(v, self.program, self.heap);
        let built = match primitive {
            Value::BigInt { .. } => None,
            Value::Number(n) if width.is_none() => Some(
                Integer::from_number(n, &mut budget)
                    .map_err(integer::storage)?
                    .ok_or(Failure::Thrown(Exception::RangeError))?,
            ),
            Value::Boolean(b) => {
                Integer::from_number(u8::from(b).into(), &mut budget).map_err(integer::storage)?
            }
            Value::String(s) => Some(Integer::from_text(s, &mut budget).map_err(|e| {
                if e == ruvex_integer::Error::Syntax {
                    Failure::Thrown(Exception::SyntaxError)
                } else {
                    Failure::Storage(integer::storage(e))
                }
            })?),
            _ => return Err(Failure::Thrown(Exception::TypeError)),
        };
        let narrowed = if let Some((bits, signed)) = width {
            let input = built
                .as_ref()
                .map(Integer::borrow)
                .or_else(|| integer::reference(primitive))
                .ok_or(StorageError::Kind)?;
            input
                .narrow(bits, signed, &mut budget)
                .map_err(integer::storage)?
        } else {
            None
        };
        let Some(result) = narrowed.or(built) else {
            return Ok(Some(v));
        };
        let words = if result.words.is_empty() {
            Key::Empty
        } else {
            Key::Dynamic(self.heap.insert_integer(result.words)?)
        };
        Ok(Some(Value::BigInt {
            negative: result.negative,
            words,
        }))
    }

    /// Perform ToBigInt before reducing modulo 2^64. The result can be
    /// consumed directly by binary views without a decimal conversion.
    pub fn bigint_bits_step(&mut self, value: Slot) -> Result<Option<u64>, Failure> {
        let Some(n) = self.bigint_step(value, Some((64, false)))? else {
            return Ok(None);
        };
        let Value::BigInt { words, .. } = view(n, self.program, self.heap) else {
            return Err(StorageError::Kind.into());
        };
        Ok(Some(
            u64::from(words.first().copied().unwrap_or(0))
                | (u64::from(words.get(1).copied().unwrap_or(0)) << 32),
        ))
    }

    pub fn bigint_text(&mut self, value: Slot, radix: u32) -> Result<Slot, Failure> {
        let n = integer::reference(view(value, self.program, self.heap))
            .ok_or(Failure::Thrown(Exception::TypeError))?;
        let text = n
            .radix_units(
                radix,
                &mut ruvex_integer::Budget::new(self.work, self.heap.available()),
            )
            .map_err(integer::storage)?;
        Ok(Value::String(Key::Dynamic(self.heap.insert(text)?)))
    }

    pub fn uint32_step(&mut self, value: Slot) -> Result<Option<u32>, Failure> {
        Ok(self.number_step(value)?.map(integer::unsigned))
    }

    fn primitive_step(&mut self, value: Slot, string_first: bool) -> Result<Option<Slot>, Failure> {
        let Value::Object(receiver) = value else {
            return Ok(Some(value));
        };
        let mut state = objects::PropertyState::default();
        state.value = self.reply.take();
        state.conversion = self.conversion;
        let hint = if string_first {
            objects::Hint::String
        } else {
            objects::Hint::Number
        };
        let result = self.access().coerce_primitive(receiver, &mut state, hint)?;
        self.conversion = if result.is_some() {
            Default::default()
        } else {
            state.conversion
        };
        Ok(result)
    }
    pub fn name_step(&mut self, value: Slot) -> Result<Option<ruvex_heap::PropertyKey>, Failure> {
        let Some(v) = self.primitive_step(value, true)? else {
            return Ok(None);
        };
        Ok(Some(match v {
            Value::Symbol(id) => ruvex_heap::PropertyKey::Symbol(id),
            _ => ruvex_heap::PropertyKey::Text(self.property_key(v)?),
        }))
    }
    pub fn symbol_field(
        &mut self,
        base: Handle,
        receiver: Slot,
        key: ruvex_heap::Symbol,
    ) -> Result<Option<Option<Slot>>, Failure> {
        if let Some(reply) = self.reply.take() {
            return Ok(Some(Some(reply)));
        }
        let found = objects::lookup_symbol(self.heap, self.global, base, key)?;
        self.found_field(found, receiver)
    }
    /// Return a missing field separately from an explicit undefined. The
    /// outer None means the caller must suspend for the property getter.
    pub fn descriptor_field(
        &mut self,
        receiver: Handle,
        name: &str,
    ) -> Result<Option<Option<Slot>>, Failure> {
        self.property_field(receiver, &calls::word(name)?)
    }
    /// A getter can delete or replace its own property. Consume the pending
    /// reply before looking at the current property or its prototype.
    pub fn property_field(
        &mut self,
        receiver: Handle,
        key: &[u16],
    ) -> Result<Option<Option<Slot>>, Failure> {
        self.lookup_field(receiver, Value::Object(receiver), key)
    }
    fn lookup_field(
        &mut self,
        base: Handle,
        receiver: Slot,
        key: &[u16],
    ) -> Result<Option<Option<Slot>>, Failure> {
        if let Some(reply) = self.reply.take() {
            return Ok(Some(Some(reply)));
        }
        let found = objects::lookup(self.heap, self.global, base, key)?;
        self.found_field(found, receiver)
    }
    fn found_field(
        &mut self,
        found: objects::Found,
        receiver: Slot,
    ) -> Result<Option<Option<Slot>>, Failure> {
        match found {
            objects::Found::Data(_, data) => Ok(Some(Some(data.value))),
            objects::Found::Absent | objects::Found::InvalidIndex => Ok(Some(None)),
            objects::Found::Accessor { get: None, .. } => Ok(Some(Some(Value::Undefined))),
            objects::Found::Accessor {
                get: Some(method), ..
            } => {
                self.pending = Some(objects::Invoke {
                    method,
                    argument: objects::Argument::Get(receiver),
                });
                Ok(None)
            }
            objects::Found::Restricted => Err(Failure::Thrown(Exception::TypeError)),
            objects::Found::Intrinsic => Err(UNSUPPORTED),
        }
    }
    /// Look up a conversion hook on the object or primitive prototype.
    /// The receiver and argument must remain rooted by the enclosing call.
    pub fn transform_step(
        &mut self,
        base: Handle,
        receiver: Slot,
        name: &[u16],
        argument: Slot,
    ) -> Result<Option<Slot>, Failure> {
        if self.phase == 1 {
            self.phase = 0;
            return Ok(Some(self.reply.take().ok_or(StorageError::Kind)?));
        }
        let Some(field) = self.lookup_field(base, receiver, name)? else {
            return Ok(None);
        };
        if let Some(Value::Object(method)) = field {
            if self.heap.is_callable(method)? {
                self.phase = 1;
                self.pending = Some(objects::Invoke {
                    method,
                    argument: objects::Argument::Pass(receiver, argument),
                });
                return Ok(None);
            }
        }
        Ok(Some(receiver))
    }
    /// The enclosing invocation keeps the receiver and arguments rooted
    /// until the callback has entered its own register window.
    /// Run an observable constructor in its own paid register activation.
    pub fn construct_one(&mut self, method: Handle, arg: Slot) {
        self.pending = Some(objects::Invoke {
            method,
            argument: objects::Argument::Construct(arg),
        });
    }
    pub fn call_zero(&mut self, method: Handle, receiver: Slot) {
        self.pending = Some(objects::Invoke {
            method,
            argument: objects::Argument::Get(receiver),
        });
    }
    pub fn call_one(&mut self, method: Handle, receiver: Slot, value: Slot) {
        self.pending = Some(objects::Invoke {
            method,
            argument: objects::Argument::Pass(receiver, value),
        });
    }
    pub fn call_two(&mut self, method: Handle, receiver: Slot, args: [Slot; 2]) {
        self.pending = Some(objects::Invoke {
            method,
            argument: objects::Argument::Pair(receiver, args),
        });
    }
    pub fn ordinary_instance(&mut self, value: Slot) -> Result<Option<Slot>, Failure> {
        let target = self.saved.unwrap_or(self.receiver);
        let Value::Object(h) = target else {
            return Ok(Some(Value::Boolean(false)));
        };
        if !self.heap.is_callable(h)? {
            return Ok(Some(Value::Boolean(false)));
        }
        if let ruvex_heap::CallTarget::Bound(record) = self.heap.call_target(h)? {
            self.saved = Some(calls::item(self.heap, record, 0)?);
            return Ok(None);
        }
        let reply = self.reply.take();
        let result = self.access().instance_of(value, target, reply)?;
        Ok(self.pending.is_none().then_some(result))
    }
    pub fn call_three(&mut self, method: Handle, receiver: Slot, args: [Slot; 3]) {
        self.pending = Some(objects::Invoke {
            method,
            argument: objects::Argument::Visit(receiver, args),
        });
    }
    pub fn call_fold(&mut self, method: Handle, args: [Slot; 4]) {
        self.pending = Some(objects::Invoke {
            method,
            argument: objects::Argument::Fold(args),
        });
    }
    /// Resume this invocation on a guest throw from the pending call.
    /// Host failures and budget exits always bypass this mechanism.
    pub fn catch_callback(&mut self) {
        debug_assert!(self.pending.is_some() && self.catch == objects::Catch::Off);
        self.catch = objects::Catch::Armed;
    }

    /// A multi-step conversion may yield with or without a guest call.
    pub fn catch_if_pending(&mut self) {
        if self.pending.is_some() {
            self.catch_callback();
        }
    }

    /// Keep a built-in error lazy until a guest handler actually needs it.
    pub fn callback_throw(&mut self) -> Option<Result<Slot, Exception>> {
        use objects::Catch;
        match core::mem::take(&mut self.catch) {
            Catch::Value => Some(Ok(self.reply.take().expect("thrown value"))),
            Catch::Builtin(kind) => Some(Err(kind)),
            Catch::Off => None,
            Catch::Armed => unreachable!("callback still pending"),
        }
    }

    pub fn rethrow(&mut self, value: Slot) -> Failure {
        self.raising = Some(value);
        Failure::Uncaught
    }

    pub fn callback_result(&mut self) -> Result<Slot, Failure> {
        self.reply.take().ok_or(StorageError::Kind.into())
    }

    pub fn property_key(&mut self, value: Slot) -> Result<Vec<u16>, Failure> {
        if matches!(value, Value::Object(_)) {
            return Err(Failure::Unsupported(Feature::ObjectCoercion));
        }
        if matches!(value, Value::Symbol(_)) {
            return Err(Failure::Thrown(Exception::TypeError));
        }
        Ok(text::key_units(
            view(value, self.program, self.heap),
            self.work,
            self.heap.available(),
        )?)
    }
    fn access(&mut self) -> objects::Access<'_> {
        objects::Access {
            library: Some(self.library),
            program: self.program,
            heap: self.heap,
            global: self.global,
            work: self.work,
            invoke: &mut self.pending,
        }
    }
    fn index(&mut self, i: Option<u64>) -> Result<Slot, Failure> {
        Ok(match i {
            Some(n) => Value::Number(n as f64),
            None => Value::String(Key::Dynamic(self.heap.insert(calls::word("length")?)?)),
        })
    }
    /// A missing index denotes length. A returned None schedules a getter
    /// and the next call consumes its reply instead of repeating the read.
    pub fn read(&mut self, index: Option<u64>) -> Result<Option<Slot>, Failure> {
        self.read_from(self.receiver, index)
    }
    pub fn read_from(&mut self, base: Slot, index: Option<u64>) -> Result<Option<Slot>, Failure> {
        if let Some(v) = self.reply.take() {
            return Ok(Some(v));
        }
        let key = self.index(index)?;
        let value = self.access().read(Op::Get, base, key)?;
        Ok(self.pending.is_none().then_some(value))
    }
    /// Commit the cursor when this succeeds, including when a setter is pending.
    pub fn write(&mut self, index: Option<u64>, value: Slot) -> Result<(), Failure> {
        let key = self.index(index)?;
        let base = self.receiver;
        if index.is_some()
            && matches!(base,Value::Object(h) if self.heap.is_indexed(h)?)
            && matches!(value, Value::Object(_))
        {
            // A built-in setter cannot yet resume a nested ToNumber operation.
            return Err(UNSUPPORTED);
        }
        let mut state = objects::PropertyState::default();
        self.access()
            .write(Op::StrictSet, base, key, value, &mut state)?;
        if state.resize.is_some() {
            return Err(UNSUPPORTED);
        }
        Ok(())
    }
    pub fn delete(&mut self, index: u64) -> Result<(), Failure> {
        let base = self.receiver;
        self.access()
            .read(Op::StrictDelete, base, Value::Number(index as f64))?;
        Ok(())
    }
}

impl Task<'_> {
    pub fn with_library(mut self, library: &'static Library) -> Result<Self, StorageError> {
        if self.library.is_some() || self.pc != 0 || self.result.is_some() {
            return Err(StorageError::Kind);
        }
        self.library = Some(library);
        Ok(self)
    }
    pub(super) fn immediate(
        &mut self,
        code: NonZeroU16,
        invoke: objects::Invoke,
    ) -> Result<Slot, Failure> {
        let library = self.library.ok_or(UNSUPPORTED)?;
        let registers = invoke.argument.values();
        let count = registers.len() as u32;
        let mut request = Invocation {
            library,
            code,
            construct: false,
            enclosing: &self.calls,
            receiver: invoke.argument.receiver(),
            count,
            input: Arguments {
                list: None,
                first: 0,
                count,
            },
            registers,
            forward: None,
            output: None,
            cursor: 0,
            phase: 0,
            conversion: Default::default(),
            length: 0,
            saved: None,
            heap: &mut self.strings,
            program: self.program,
            work: &mut self.integer_work,
            global: self.calls.global,
            reply: None,
            catch: objects::Catch::Off,
            raising: None,
            pending: None,
        };
        let result = (library.step)(&mut request)?.ok_or(UNSUPPORTED)?;
        if request.pending.is_some() || request.forward.is_some() {
            return Err(UNSUPPORTED);
        }
        Ok(result)
    }

    pub(super) fn service(&mut self, ins: Decoded, code: NonZeroU16) -> Result<(), Failure> {
        let library = self.library.ok_or(UNSUPPORTED)?;
        let before = *self.calls.effects();
        let (receiver, input) = if let Some(route) = self.calls.forwarded() {
            (route.receiver, route.args)
        } else {
            (
                self.frame.slots()[usize::from(ins.b) + 1],
                self.direct_arguments(ins)?,
            )
        };
        #[cfg(feature = "host-memory")]
        if self.memory.is_some() && code.get() >= memory::FIRST_CODE {
            return self.memory_call(ins, code, input);
        }
        let slots = self.frame.slots();
        let mut request = Invocation {
            library,
            code,
            enclosing: &self.calls,
            construct: self.calls.constructing(ins.op),
            receiver,
            count: input.count,
            registers: slots,
            forward: None,
            input,
            output: before.keys,
            cursor: before.cursor,
            phase: before.native_phase,
            conversion: before.conversion,
            length: before.native_length,
            saved: before.saved,
            heap: &mut self.strings,
            program: self.program,
            work: &mut self.integer_work,
            global: self.calls.global,
            reply: before.value,
            catch: before.catch,
            raising: None,
            pending: None,
        };
        let step = (library.step)(&mut request);
        if matches!(step, Err(Failure::Uncaught)) {
            self.calls.thrown = Some(request.raising.ok_or(StorageError::Kind)?);
            return Err(Failure::Uncaught);
        }
        if let Some(result) = step? {
            if request.pending.is_some() || request.forward.is_some() {
                return Err(StorageError::Kind.into());
            }
            if let Some((service, reply)) = self.calls.finish_route() {
                self.complete_call(ins.op, ins.a, service, reply, result);
            } else {
                slots[usize::from(ins.a)] = result;
            }
            return Ok(());
        }
        if let Some(next) = request.forward {
            if request.pending.is_some() || request.construct {
                return Err(StorageError::Kind.into());
            }
            self.calls.redirect(next)?;
            *self.calls.effects() = Default::default();
            self.pc -= 1;
            return Ok(());
        }
        let mut state = before;
        state.keys = request.output;
        state.value = request.reply;
        state.catch = request.catch;
        state.native_phase = request.phase;
        state.conversion = request.conversion;
        state.native_length = request.length;
        state.saved = request.saved;
        state.cursor = request.cursor;
        let pending = request.pending;
        *self.calls.effects() = state;
        if let Some(invoke) = pending {
            if let Err(e) = self.callback(ins, invoke) {
                if state.catch != objects::Catch::Armed
                    || !matches!(e, Failure::Thrown(_) | Failure::Uncaught)
                {
                    *self.calls.effects() = before;
                }
                return Err(e);
            }
        } else {
            self.pc -= 1;
        }
        Ok(())
    }
    pub(super) fn global_binding(&mut self, ins: Decoded) -> Result<(), Failure> {
        let library = self.library.ok_or(UNSUPPORTED)?;
        if self.strings.realm().is_none() {
            (library.install)(&mut self.strings)?;
        }
        let global = self.strings.realm().ok_or(UNSUPPORTED)?.bindings;
        let name = self.program.text(ins.bc()).ok_or(StorageError::Kind)?;
        let d = match self.strings.own(global, name)? {
            Some(d) => d,
            None => {
                (library.install_global)(&mut self.strings, name)?;
                self.strings.own(global, name)?.ok_or(UNSUPPORTED)?
            }
        };
        let slot = &mut self.frame.slots()[usize::from(ins.a)];
        if ins.op == Op::LoadGlobal {
            *slot = d.value;
        } else {
            let mut key = Vec::new();
            key.try_reserve_exact(name.len())
                .map_err(|_| StorageError::Allocation)?;
            key.extend_from_slice(name);
            if !self
                .strings
                .define(global, key, Data { value: *slot, ..d }, |_, _| false)?
            {
                return Err(UNSUPPORTED);
            }
        }
        Ok(())
    }
}
