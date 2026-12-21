//! Trusted library boundary. The ordinary interpreter has no dependency
//! on the registry or algorithms. Each step borrows the paid caller window.
use super::*;
mod keys;
use alloc::vec::Vec;
use core::num::NonZeroU16;
use ruvex_bytecode::Decoded;
use ruvex_heap::{Data, PropertyValue};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Resume {
    Next = 0,
    Return = 1,
    Throw = 2,
}
pub type GeneratorFamily = fn(&mut Heap, bool) -> Result<(Handle, Handle), StorageError>;
pub struct Library {
    pub async_entry: NonZeroU16,
    pub module_await: fn(&mut Heap) -> Result<Handle, StorageError>,
    pub job: fn(&mut Heap) -> Result<Handle, StorageError>,
    /// Hidden entry points for exotic object operations. These must not
    /// depend on the current values of guest-visible global properties.
    pub reflect: fn(&mut Heap, Op) -> Result<Handle, StorageError>,
    /// Strict collection effects validate a trap result before resuming.
    pub collection_effect: fn(&mut Heap, bool) -> Result<Handle, StorageError>,
    pub async_prototype: fn(&mut Heap) -> Result<Handle, StorageError>,
    pub generator_family: GeneratorFamily,
    pub scalar_prototype: fn(&mut Heap, ruvex_heap::Scalar) -> Result<Handle, StorageError>,
    pub install: fn(&mut Heap) -> Result<(), StorageError>,
    /// Certify intrinsic array iteration with an unobservable early close.
    /// This read-only check must never call user code or install a realm.
    pub array_iteration: fn(&Heap, Handle) -> Result<bool, StorageError>,
    /// Resolve the intrinsic independently of any guest-visible binding.
    pub pending_module: fn(&mut Heap) -> Result<Handle, StorageError>,
    pub namespace: fn(&mut Heap) -> Result<Handle, StorageError>,
    pub register_resource: fn(&mut Heap) -> Result<Handle, StorageError>,
    pub module_join: fn(&mut Heap) -> Result<Handle, StorageError>,
    pub import_function: fn(&mut Heap) -> Result<Handle, StorageError>,
    pub sync_continuation: fn(&mut Heap) -> Result<ruvex_heap::Handle, StorageError>,
    pub iterator_key: fn(&mut Heap, bool) -> Result<ruvex_heap::Symbol, StorageError>,
    /// Materialize a missing standard binding in an installed realm.
    pub unavailable_intrinsic: fn(&[u16]) -> bool,
    pub install_global: fn(&mut Heap, &[u16]) -> Result<(), StorageError>,
    pub error: fn(&mut Heap, Exception) -> Result<Handle, StorageError>,
    pub classify: fn(&Heap, Handle) -> Option<Exception>,
    /// Only these callbacks may finish within their caller's paid word.
    pub constructor: fn(NonZeroU16) -> bool,
    pub synchronous: fn(NonZeroU16) -> bool,
    pub step: fn(&mut Invocation<'_>) -> Result<Option<PropertyValue>, Failure>,
}

use calls::{Arguments, Forward};

pub struct Invocation<'a> {
    library: &'static Library,
    pub code: NonZeroU16,
    pub callee: Handle,
    pub construct: bool,
    pub derived: bool,
    /// An explicit constructor distinct from the active built-in.
    pub alternate_target: Option<Handle>,
    /// Root for an explicit constructor prototype. Non-constructor
    /// continuations may instead retain a proxy record or lookup cursor.
    pub prototype: Option<Handle>,
    enclosing: &'a calls::Calls,
    pub receiver: Slot,
    pub count: u32,
    pub cursor: usize,
    pub phase: u8,
    pub length: u64,
    pub output: Option<Handle>,
    pub saved: Option<Slot>,
    pub wall_clock: Option<fn() -> i64>,
    pub imports: Option<&'a [DataModule<'a>]>,
    pub heap: &'a mut Heap,
    program: &'a crate::Code<'a>,
    compiled: Vec<Program>,
    eval_site: Option<usize>,
    input: Arguments,
    registers: &'a [Slot],
    forward: Option<Forward>,
    async_body: bool,
    resume: Option<(Handle, Resume, Slot)>,
    literal_state: &'a mut LiteralState,
    work: &'a mut u64,
    global: Option<Handle>,
    reply: Option<Slot>,
    checking_presence: bool,
    catch: objects::Catch,
    raising: Option<Slot>,
    pending: Option<objects::Invoke>,
    conversion: objects::Conversion,
}
const UNSUPPORTED: Failure = Failure::Unsupported(Feature::ObjectPrototype);

/// A wrapper must be able to supply indexed values independently of the
/// caller's constant pool. Share managed strings and copy literals once.
pub(super) fn box_string(
    heap: &mut Heap,
    program: &crate::Code<'_>,
    key: Key,
) -> Result<Slot, Failure> {
    let proto = heap.realm().ok_or(UNSUPPORTED)?.string;
    let backing = match key {
        Key::Empty => None,
        Key::Dynamic(id) => Some(id),
        _ => {
            let text = text::string(key, program, heap);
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
    pub fn start_async_body(&mut self) {
        self.async_body = true;
        self.catch = objects::Catch::Armed;
    }
    pub fn strict_global_eval(&self) -> bool {
        self.eval_site
            .and_then(|pc| self.program.at(pc))
            .is_some_and(|ins| matches!(ins.op, Op::StrictEvalCall | Op::StrictEvalList))
    }
    pub fn direct_eval(&self) -> bool {
        self.eval_site
            .and_then(|pc| self.program.at(pc))
            .is_some_and(|ins| matches!(ins.op, Op::EvalCall | Op::EvalList))
    }
    /// Execute a verified Script entry through the ordinary register call path.
    pub fn eval_shadowed(&self, depth: u16, key: &[u16]) -> Result<bool, Failure> {
        Ok(self
            .heap
            .variable_before(
                self.enclosing.eval_environment(),
                key,
                false,
                usize::from(depth),
            )?
            .is_some())
    }
    pub fn eval_scope(&self) -> Option<&[u16]> {
        let ins = self.program.at(self.eval_site?.checked_sub(1)?)?;
        if ins.op != Op::EvalScope {
            return None;
        }
        self.program.text(ins.bc())
    }
    pub fn execute_eval(
        &mut self,
        program: Program,
        aliases: &[(u8, u8, bool)],
    ) -> Result<(), Failure> {
        if program.entry().slots < 2 || !self.compiled.is_empty() {
            return Err(UNSUPPORTED);
        }
        let index = self.program.next_function()? - 1;
        let environment = if self.direct_eval()
            && let Some(caller) = self.enclosing.eval_environment()
        {
            let scope = self.heap.environment(Some(caller), program.entry().cells)?;
            for (i, &(depth, key, readonly)) in aliases.iter().enumerate() {
                self.heap.link_eval_slot(
                    scope,
                    u8::try_from(i).map_err(|_| StorageError::Limit)?,
                    caller,
                    depth,
                    key,
                    readonly,
                )?;
            }
            Some(scope)
        } else if aliases.is_empty() {
            None
        } else {
            return Err(UNSUPPORTED);
        };
        let entry = self
            .heap
            .closure(ruvex_heap::Callable { index, environment })?;
        self.compiled
            .try_reserve_exact(1)
            .map_err(|_| StorageError::Allocation)?;
        self.compiled.push(program);
        self.forward_list(entry, Value::Undefined, None)
    }
    pub fn compilation_budget(&self) -> usize {
        self.program.remaining
    }
    pub fn charge_compilation(&mut self, units: u64) -> Result<(), Failure> {
        *self.work = self.work.checked_sub(units).ok_or(StorageError::Work)?;
        Ok(())
    }
    /// Publish only after the native step has returned successfully. No
    /// caller environment is captured by a dynamic function.
    pub fn dynamic_function(&mut self, program: Program) -> Result<Slot, Failure> {
        let f = program.functions().get(1).ok_or(StorageError::Kind)?;
        if (!f.constructible && !f.suspends())
            || f.parent != 0
            || program.entry().cells != 0
            || !self.compiled.is_empty()
        {
            return Err(UNSUPPORTED);
        }
        let id = self.program.next_function()?;
        let mut name = self.heap.buffer(9)?;
        name.extend("anonymous".encode_utf16());
        let key = Key::Dynamic(self.heap.insert(name)?);
        let function = ruvex_heap::Callable {
            index: id,
            environment: None,
        };
        let fun = if f.generator {
            calls::create_generator(
                self.heap,
                self.library.generator_family,
                function,
                key,
                f.length,
                f.asynchronous,
            )?
        } else {
            let h = self
                .heap
                .guest_function(function, key, f.length, f.constructible)?;
            if f.asynchronous {
                let parent = (self.library.async_prototype)(self.heap)?;
                self.heap
                    .set_prototype(h, ruvex_heap::Prototype::Link(parent))?;
            }
            h
        };
        self.compiled
            .try_reserve_exact(1)
            .map_err(|_| StorageError::Allocation)?;
        self.compiled.push(program);
        Ok(Value::Object(fun))
    }
    pub fn function_source(&self, index: u16) -> Option<&str> {
        self.program.function_source(index)
    }

    pub fn string_object(&mut self, key: Key) -> Result<Slot, Failure> {
        box_string(self.heap, self.program, key)
    }
    pub fn argument(&self, i: u32) -> Result<Slot, Failure> {
        Ok(self.input.get(self.heap, self.registers, i)?)
    }

    /// Schedule resumption of a suspended generator in its own register window.
    pub fn resume_generator(&mut self, h: Handle, kind: Resume, value: Slot) {
        self.resume = Some((h, kind, value));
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
            new_target: None,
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
            new_target: None,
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
    /// Redirect a paid call to a construction using a traced private list.
    pub fn construct_list(
        &mut self,
        target: Handle,
        new_target: Handle,
        list: Option<Handle>,
    ) -> Result<(), Failure> {
        self.forward_list(target, Value::Undefined, list)?;
        self.forward.as_mut().ok_or(StorageError::Kind)?.new_target = Some(new_target);
        Ok(())
    }

    /// Recognize the same intrinsic array and arguments iterators as spread.
    pub fn array_iterator(&mut self, owner: Handle) -> Result<bool, Failure> {
        self.access().array_iterator(owner)
    }
    pub fn building_text(&self, owner: Handle) -> bool {
        self.enclosing.building_text(self.heap, owner)
    }
    pub fn global_own(&mut self, name: &[u16]) -> Result<Option<Data<Slot>>, Failure> {
        let global = self.global.ok_or(UNSUPPORTED)?;
        Ok(super::names::global_data(
            self.heap,
            Some(self.library),
            self.enclosing.names,
            global,
            name,
        )?
        .map(|(_, data)| data))
    }
    pub fn protected_global(&self, h: Handle) -> bool {
        self.global == Some(h)
    }
    pub fn same(&self, a: Slot, b: Slot) -> bool {
        match (a, b) {
            (Value::Object(a), Value::Object(b)) => a == b,
            (Value::Object(_), _) | (_, Value::Object(_)) => false,
            _ => view(&a, self.program, self.heap).same_value(view(&b, self.program, self.heap)),
        }
    }
    pub fn truthy(&self, v: Slot) -> bool {
        matches!(v, Value::Object(_)) || view(&v, self.program, self.heap).truthy()
    }
    pub fn number(&self, value: Slot) -> Result<f64, Failure> {
        match value {
            Value::Object(_) => Err(Failure::Unsupported(Feature::ObjectCoercion)),
            Value::BigInt { .. } | Value::Symbol(_) => Err(Failure::Thrown(Exception::TypeError)),
            _ => Ok(text::numeric(
                view(&value, self.program, self.heap),
                self.heap.available(),
            )?),
        }
    }
    pub fn literal_units(&self, index: u16) -> Result<&[u16], Failure> {
        self.program.text(index).ok_or(StorageError::Kind.into())
    }
    pub fn with_string_work<T>(
        &mut self,
        input: Slot,
        source: Slot,
        apply: impl FnOnce(&[u16], &[u16], &mut u64) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let (Value::String(a), Value::String(b)) = (input, source) else {
            return Err(StorageError::Kind.into());
        };
        apply(
            text::string(a, self.program, self.heap),
            text::string(b, self.program, self.heap),
            self.work,
        )
    }
    pub fn with_literal_work<T, S: Default + Send + Sync + 'static>(
        &mut self,
        source: Key,
        input: Slot,
        apply: impl FnOnce(&[u16], &[u16], &mut u64, &mut S) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let Value::String(key) = input else {
            return Err(StorageError::Kind.into());
        };
        apply(
            text::string(source, self.program, self.heap),
            text::string(key, self.program, self.heap),
            self.work,
            self.literal_state.get()?,
        )
    }
    pub fn string_units(&self, value: Slot) -> Option<&[u16]> {
        if let Value::String(key) = value {
            Some(text::string(key, self.program, self.heap))
        } else {
            None
        }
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
        if let Value::BigInt { negative, words } = view(&v, self.program, self.heap) {
            return Ok(Some(ruvex_integer::Ref::new(negative, words).as_number()));
        }
        Ok(Some(self.number(v)?))
    }

    /// The explicit BigInt conversion accepts integral Numbers. Width
    /// operations instead use ToBigInt and must reject Number operands.
    /// Inspect the full magnitude without modular narrowing.
    pub fn bigint_parts<'a>(&'a self, value: &'a Slot) -> Option<(bool, &'a [u32])> {
        match view(value, self.program, self.heap) {
            Value::BigInt { negative, words } => Some((negative, words)),
            _ => None,
        }
    }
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
        let primitive = view(&v, self.program, self.heap);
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
        let Some(v) = self.primitive_step(value, false)? else {
            return Ok(None);
        };
        Ok(Some(integer::bits64(
            view(&v, self.program, self.heap),
            self.work,
            self.heap.available(),
        )?))
    }

    pub fn element_step(
        &mut self,
        kind: ruvex_heap::Element,
        value: Slot,
    ) -> Result<Option<Slot>, Failure> {
        if kind.bigint() {
            Ok(self.bigint_bits_step(value)?.map(|bits| kind.decode(bits)))
        } else {
            Ok(self.number_step(value)?.map(Value::Number))
        }
    }

    pub fn bigint_text(&mut self, value: Slot, radix: u32) -> Result<Slot, Failure> {
        let n = integer::reference(view(&value, self.program, self.heap))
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

    pub fn primitive_step(
        &mut self,
        value: Slot,
        string_first: bool,
    ) -> Result<Option<Slot>, Failure> {
        self.primitive_with_hint(
            value,
            if string_first {
                objects::Hint::String
            } else {
                objects::Hint::Number
            },
        )
    }
    pub fn default_primitive_step(&mut self, value: Slot) -> Result<Option<Slot>, Failure> {
        self.primitive_with_hint(value, objects::Hint::Default)
    }
    fn primitive_with_hint(
        &mut self,
        value: Slot,
        hint: objects::Hint,
    ) -> Result<Option<Slot>, Failure> {
        let Value::Object(receiver) = value else {
            return Ok(Some(value));
        };
        let mut state = objects::PropertyState::default();
        state.value = self.reply.take();
        state.conversion = self.conversion;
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
        if self.heap.has_proxies() && self.access().proxy_lookup(base, &[], Some(key))? {
            let method = (self.library.reflect)(self.heap, Op::Get)?;
            self.call_three(
                method,
                Value::Undefined,
                [Value::Object(base), Value::Symbol(key), receiver],
            );
            return Ok(None);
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
    /// Retain the original receiver when a primitive lookup starts at a prototype.
    pub fn receiver_field(
        &mut self,
        base: Handle,
        receiver: Slot,
        name: &str,
    ) -> Result<Option<Option<Slot>>, Failure> {
        self.lookup_field(base, receiver, &calls::word(name)?)
    }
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
        if self.heap.has_proxies() && self.access().proxy_lookup(base, key, None)? {
            let method = (self.library.reflect)(self.heap, Op::Get)?;
            let mut text = self.heap.buffer(key.len())?;
            text.extend_from_slice(key);
            let name = Value::String(Key::Dynamic(self.heap.insert(text)?));
            self.call_three(
                method,
                Value::Undefined,
                [Value::Object(base), name, receiver],
            );
            return Ok(None);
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
    /// Check constructor capability without reading the public prototype.
    pub fn is_constructor(&self, method: Handle) -> Result<bool, Failure> {
        calls::is_constructor(self.heap, self.program, Some(self.library), method)
    }

    /// Preserve the observable difference between no argument and undefined.
    pub fn construct_zero(&mut self, method: Handle) {
        self.pending = Some(objects::Invoke {
            method,
            argument: objects::Argument::Construct([Value::Undefined; 3], 0),
        });
    }
    /// Run an observable constructor in its own paid register activation.
    pub fn construct_one(&mut self, method: Handle, arg: Slot) {
        self.pending = Some(objects::Invoke {
            method,
            argument: objects::Argument::Construct([arg, Value::Undefined, Value::Undefined], 1),
        });
    }
    pub fn construct_view(
        &mut self,
        method: Handle,
        buffer: Handle,
        offset: usize,
        length: Option<usize>,
    ) {
        let args = [
            Value::Object(buffer),
            Value::Number(offset as f64),
            length.map_or(Value::Undefined, |n| Value::Number(n as f64)),
        ];
        self.pending = Some(objects::Invoke {
            method,
            argument: objects::Argument::Construct(args, if length.is_some() { 3 } else { 2 }),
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
        if self.heap.has_proxies() {
            let Value::Object(start) = value else {
                return Ok(Some(Value::Boolean(false)));
            };
            if self.output.is_none() {
                let Some(proto) = self.property_field(h, &b"prototype".map(u16::from))? else {
                    return Ok(None);
                };
                let Some(Value::Object(p)) = proto else {
                    return Err(Failure::Thrown(Exception::TypeError));
                };
                self.output = Some(start);
                self.prototype = Some(p);
            }
            return self.prototype_step();
        }
        let reply = self.reply.take();
        let result = self.access().instance_of(value, target, reply)?;
        Ok(self.pending.is_none().then_some(result))
    }
    pub fn prototype_step(&mut self) -> Result<Option<Slot>, Failure> {
        let cursor = self.output.ok_or(StorageError::Kind)?;
        let parent = if let Some(v) = self.reply.take() {
            v
        } else if self.heap.is_proxy(cursor)? {
            let f = (self.library.reflect)(self.heap, Op::HomePrototype)?;
            self.call_one(f, Value::Undefined, Value::Object(cursor));
            return Ok(None);
        } else {
            match self.heap.prototype(cursor)? {
                ruvex_heap::Prototype::Link(h) => Value::Object(h),
                ruvex_heap::Prototype::Null => Value::Null,
                _ => return Err(UNSUPPORTED),
            }
        };
        let Value::Object(next) = parent else {
            return Ok(Some(Value::Boolean(false)));
        };
        if Some(next) == self.prototype {
            return Ok(Some(Value::Boolean(true)));
        }
        self.output = Some(next);
        Ok(None)
    }
    pub fn call_three(&mut self, method: Handle, receiver: Slot, args: [Slot; 3]) {
        self.pending = Some(objects::Invoke {
            method,
            argument: objects::Argument::Visit(receiver, args),
        });
    }
    pub fn call_four(&mut self, method: Handle, receiver: Slot, args: [Slot; 4]) {
        self.pending = Some(objects::Invoke {
            method,
            argument: objects::Argument::Four(receiver, args),
        });
    }
    pub fn forward_input(&mut self, target: Handle, new_target: Option<Handle>) {
        self.forward = Some(Forward {
            target,
            receiver: self.receiver,
            args: self.input,
            new_target,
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

    /// Strict assignment ignores the return value of an optional setter.
    /// Drop it before any following read can mistake it for a getter reply.
    pub fn discard_setter_result(&mut self) {
        self.reply = None;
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
            view(&value, self.program, self.heap),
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
            names: self.enclosing.names,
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
    /// HasProperty followed by Get. A proxy can report a hole even if
    /// Get would return a value. Neither trap may be replayed on resume.
    pub fn present_field(&mut self, h: Handle, n: u64) -> Result<Option<Option<Slot>>, Failure> {
        if self.heap.has_proxies() {
            let key = Value::Number(n as f64);
            if self.checking_presence {
                self.checking_presence = false;
                if self.callback_result()? != Value::Boolean(true) {
                    return Ok(Some(None));
                }
            } else if self.reply.is_none() && self.access().proxy_path(h, key, false)? {
                return self.ask_presence(h, key);
            }
        }
        self.element_field(h, n)
    }

    fn ask_presence(&mut self, h: Handle, key: Slot) -> Result<Option<Option<Slot>>, Failure> {
        let method = (self.library.reflect)(self.heap, Op::Has)?;
        self.checking_presence = true;
        self.call_two(method, Value::Undefined, [Value::Object(h), key]);
        Ok(None)
    }

    /// ToPropertyDescriptor must test presence before reading an attribute.
    /// Keep this state separate from the enclosing proxy's revocation record.
    pub fn attribute_field(
        &mut self,
        h: Handle,
        name: &str,
    ) -> Result<Option<Option<Slot>>, Failure> {
        let key = calls::word(name)?;
        if self.checking_presence {
            self.checking_presence = false;
            if self.callback_result()? != Value::Boolean(true) {
                return Ok(Some(None));
            }
        } else if self.reply.is_none()
            && self.heap.has_proxies()
            && self.access().proxy_lookup(h, &key, None)?
        {
            let name = Value::String(Key::Dynamic(self.heap.insert(key)?));
            return self.ask_presence(h, name);
        }
        self.property_field(h, &key)
    }
    /// Get an integer field. Ordinary holes return an absent field.
    /// Consume any getter reply before consulting a possibly changed object.
    pub fn element_field(&mut self, h: Handle, n: u64) -> Result<Option<Option<Slot>>, Failure> {
        if let Some(reply) = self.reply.take() {
            return Ok(Some(Some(reply)));
        }
        if let Ok(i) = u32::try_from(n) {
            if self.global != Some(h)
                && let Some(v) = self.heap.direct_index(h, i)?
            {
                return Ok(Some(Some(v)));
            }
            return self.property_field(h, &calls::argument_key(i)?);
        }
        let key = self.property_key(Value::Number(n as f64))?;
        self.property_field(h, &key)
    }
    pub fn read_from(&mut self, base: Slot, index: Option<u64>) -> Result<Option<Slot>, Failure> {
        if let Some(v) = self.reply.take() {
            return Ok(Some(v));
        }
        if let Value::Object(h) = base {
            let value = if let Some(i) = index {
                self.element_field(h, i)?
            } else {
                self.property_field(h, ruvex_heap::LENGTH)?
            };
            return Ok(value.map(|field| field.unwrap_or(Value::Undefined)));
        }
        let key = self.index(index)?;
        let value = self.access().read(Op::Get, base, key)?;
        Ok(self.pending.is_none().then_some(value))
    }
    /// Strict length assignment to a collection created by an arbitrary
    /// constructor. Re-enter only for a pending array truncation. A setter
    /// already scheduled on this step must never be called a second time.
    pub fn finish_length(&mut self, target: Handle, length: u64) -> Result<bool, Failure> {
        let key = self.index(None)?;
        if self.heap.is_proxy(target)? {
            let f = (self.library.collection_effect)(self.heap, false)?;
            self.call_three(
                f,
                Value::Undefined,
                [Value::Object(target), key, Value::Number(length as f64)],
            );
            return Ok(true);
        }
        let mut state = objects::PropertyState::default();
        self.access().write(
            Op::StrictSet,
            Value::Object(target),
            key,
            Value::Number(length as f64),
            &mut state,
        )?;
        Ok(state.resize.is_none())
    }

    /// Commit the cursor when this succeeds, including when a setter is pending.
    pub fn write(&mut self, index: Option<u64>, value: Slot) -> Result<(), Failure> {
        let key = self.index(index)?;
        self.write_key(key, value, index.is_some())
    }
    pub fn write_named(&mut self, name: &str, value: Slot) -> Result<(), Failure> {
        let key = Value::String(Key::Dynamic(self.heap.insert(calls::word(name)?)?));
        self.write_key(key, value, false)
    }
    fn write_key(&mut self, key: Slot, value: Slot, indexed: bool) -> Result<(), Failure> {
        self.write_target(self.receiver, key, value, indexed)
    }
    pub fn write_named_to(
        &mut self,
        target: Handle,
        name: &str,
        value: Slot,
    ) -> Result<(), Failure> {
        let key = Value::String(Key::Dynamic(self.heap.insert(calls::word(name)?)?));
        self.write_target(Value::Object(target), key, value, false)
    }
    fn write_target(
        &mut self,
        base: Slot,
        key: Slot,
        value: Slot,
        indexed: bool,
    ) -> Result<(), Failure> {
        if let Value::Object(h) = base
            && self.heap.is_proxy(h)?
        {
            let f = (self.library.collection_effect)(self.heap, false)?;
            self.call_three(f, Value::Undefined, [base, key, value]);
            return Ok(());
        }
        if indexed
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
        if let Value::Object(h) = base
            && self.heap.is_proxy(h)?
        {
            let f = (self.library.collection_effect)(self.heap, true)?;
            self.call_two(f, Value::Undefined, [base, Value::Number(index as f64)]);
            return Ok(());
        }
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
            eval_site: None,
            compiled: Vec::new(),
            wall_clock: self.wall_clock,
            imports: self.imports,
            library,
            code,
            callee: invoke.method,
            construct: false,
            derived: false,
            alternate_target: None,
            prototype: None,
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
            async_body: false,
            resume: None,
            output: None,
            cursor: 0,
            phase: 0,
            conversion: Default::default(),
            length: 0,
            saved: None,
            heap: &mut self.strings,
            program: &self.program,
            literal_state: &mut self.literal_state,
            work: &mut self.integer_work,
            global: self.calls.global,
            reply: None,
            checking_presence: false,
            catch: objects::Catch::Off,
            raising: None,
            pending: None,
        };
        let result = (library.step)(&mut request)?.ok_or(UNSUPPORTED)?;
        if request.pending.is_some() || request.forward.is_some() || request.resume.is_some() {
            return Err(UNSUPPORTED);
        }
        if let Some(program) = request.compiled.pop() {
            self.program.install(program)?;
        }
        Ok(result)
    }

    pub(super) fn async_entry(&mut self, ins: Decoded) -> Result<(), Failure> {
        if self.calls.constructing(ins.op) {
            return Err(Failure::Thrown(Exception::TypeError));
        }
        self.service(ins, self.library.ok_or(UNSUPPORTED)?.async_entry)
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
        let alternate_target = self.explicit_target(ins)?;
        let slots = self.frame.slots();
        let callee = match self.calls.forwarded() {
            Some(r) => r.target,
            None => match slots[usize::from(ins.b)] {
                Value::Object(h) => h,
                _ => return Err(StorageError::Kind.into()),
            },
        };
        let mut request = Invocation {
            eval_site: if self.calls.forwarded().is_none() && !self.calls.in_callback() {
                self.pc.checked_sub(1)
            } else {
                None
            },
            compiled: Vec::new(),
            wall_clock: self.wall_clock,
            imports: self.imports,
            callee,
            library,
            code,
            enclosing: &self.calls,
            construct: self.calls.constructing(ins.op),
            derived: alternate_target.is_some(),
            alternate_target,
            prototype: before.prototype,
            receiver,
            count: input.count,
            async_body: false,
            registers: slots,
            forward: None,
            resume: None,
            input,
            output: before.keys,
            cursor: before.cursor,
            phase: before.native_phase,
            conversion: before.conversion,
            length: before.native_length,
            saved: before.saved,
            heap: &mut self.strings,
            program: &self.program,
            literal_state: &mut self.literal_state,
            work: &mut self.integer_work,
            global: self.calls.global,
            reply: before.value,
            checking_presence: before.checking_presence,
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
            if request.pending.is_some() || request.forward.is_some() || request.resume.is_some() {
                return Err(StorageError::Kind.into());
            }
            if let Some(program) = request.compiled.pop() {
                self.program.install(program)?;
            }
            if let Some((service, reply)) = self.calls.finish_route() {
                self.complete_call(ins.op, ins.a, service, reply, result);
            } else if ins.op == Op::Return && self.calls.depth() == 0 {
                // Preserve the original script completion register.
                if !self.strings.finish_job() {
                    return Err(StorageError::Kind.into());
                }
                self.pc -= 1;
            } else {
                slots[usize::from(ins.a)] = result;
            }
            return Ok(());
        }
        if let Some((h, kind, value)) = request.resume {
            if request.forward.is_some() || request.pending.is_some() || request.construct {
                return Err(StorageError::Kind.into());
            }
            return self.resume_generator(ins, h, kind, value);
        }
        if let Some(next) = request.forward {
            if request.pending.is_some() || (request.construct && next.new_target.is_none()) {
                return Err(StorageError::Kind.into());
            }
            if let Some(program) = request.compiled.pop() {
                self.program.install(program)?;
            }
            self.calls.redirect(next)?;
            *self.calls.effects() = Default::default();
            self.pc -= 1;
            return Ok(());
        }
        let mut state = before;
        state.prototype = request.prototype;
        state.keys = request.output;
        state.value = request.reply;
        state.checking_presence = request.checking_presence;
        state.catch = request.catch;
        state.native_phase = request.phase;
        state.conversion = request.conversion;
        state.native_length = request.length;
        state.saved = request.saved;
        state.cursor = request.cursor;
        let pending = request.pending;
        let start_body = request.async_body;
        if let Some(program) = request.compiled.pop() {
            self.program.install(program)?;
        }
        *self.calls.effects() = state;
        if start_body {
            if code != library.async_entry {
                return Err(StorageError::Kind.into());
            }
            return self.route_async_body(Forward {
                target: callee,
                new_target: None,
                receiver,
                args: input,
            });
        }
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
                if name == b"globalThis".map(u16::from) {
                    let h = match self.calls.global {
                        Some(h) => h,
                        None => {
                            let h = self.strings.object()?;
                            self.calls.global = Some(h);
                            h
                        }
                    };
                    let mut key = self.strings.buffer(name.len())?;
                    key.extend_from_slice(name);
                    self.strings.define_initial(
                        global,
                        key,
                        Data {
                            value: Value::Object(h),
                            attributes: ruvex_heap::Attributes {
                                writable: true,
                                configurable: true,
                                enumerable: false,
                            },
                        },
                    )?;
                } else {
                    (library.install_global)(&mut self.strings, name)?;
                }
                self.strings.own(global, name)?.ok_or(UNSUPPORTED)?
            }
        };
        let slot = &mut self.frame.slots()[usize::from(ins.a)];
        if d.attributes == super::names::DELETED {
            let h = self.calls.global.ok_or(StorageError::Kind)?;
            let own = self.strings.own(h, name)?;
            match ins.op {
                Op::MissingGlobal => *slot = Value::Boolean(own.is_none()),
                Op::ProbeGlobal => *slot = own.map_or(Value::Undefined, |d| d.value),
                Op::LoadGlobal | Op::StrictStoreGlobal if own.is_none() => {
                    return Err(Failure::Thrown(Exception::ReferenceError));
                }
                Op::LoadGlobal => *slot = own.ok_or(StorageError::Kind)?.value,
                _ => {
                    if !self
                        .strings
                        .create_data_property(h, objects::copy_key(name)?, *slot)?
                        && ins.op == Op::StrictStoreGlobal
                    {
                        return Err(Failure::Thrown(Exception::TypeError));
                    }
                }
            }
            return Ok(());
        }
        if ins.op == Op::MissingGlobal {
            *slot = Value::Boolean(false);
        } else if matches!(ins.op, Op::LoadGlobal | Op::ProbeGlobal) {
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

// The VM knows neither the compiled format nor the algorithms in the library.
// State belongs to one immutable Program and may never retain guest handles.
#[derive(Default)]
pub(super) struct LiteralState(Option<alloc::boxed::Box<dyn core::any::Any + Send + Sync>>);

impl LiteralState {
    fn get<S: Default + Send + Sync + 'static>(&mut self) -> Result<&mut S, StorageError> {
        if self.0.is_none() {
            // Stable Rust has fallible Vec allocation. A one-element array
            // preserves alignment and lets the erased allocation own its drop.
            let mut one = Vec::new();
            one.try_reserve_exact(1)?;
            one.push(S::default());
            let value: alloc::boxed::Box<[S; 1]> = one
                .into_boxed_slice()
                .try_into()
                .map_err(|_| StorageError::Kind)?;
            self.0 = Some(value);
        }
        self.0
            .as_deref_mut()
            .and_then(|v| v.downcast_mut::<[S; 1]>())
            .map(|v| &mut v[0])
            .ok_or(StorageError::Kind)
    }
}
