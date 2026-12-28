//! Trusted library boundary. The ordinary interpreter has no dependency
//! on the registry or algorithms. Each step borrows the paid caller window.
use super::*;
mod keys;
use alloc::vec::Vec;
use core::num::NonZeroU16;
use ruvex_bytecode::Decoded;
use ruvex_heap::{Data, PropertyValue};

#[derive(Clone, Copy)]
enum NumericInput {
    Item,
    Index,
    Fixed(f64),
}

impl NumericInput {
    fn read(self, item: f64, index: u32) -> f64 {
        match self {
            Self::Item => item,
            Self::Index => f64::from(index),
            Self::Fixed(n) => n,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Resume {
    Next = 0,
    Return = 1,
    Throw = 2,
}
pub type GeneratorFamily = fn(&mut Heap, bool) -> Result<(Handle, Handle), StorageError>;
fn convert_bigint(
    v: Slot,
    width: Option<(u64, bool)>,
    program: &crate::Code<'_>,
    heap: &mut Heap,
    work: &mut u64,
) -> Result<Slot, Failure> {
    use ruvex_integer::{Budget, Integer};
    let mut budget = Budget::new(work, heap.available());
    let primitive = view(&v, program, heap);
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
        return Ok(v);
    };
    let words = if result.words.is_empty() {
        Key::Empty
    } else {
        Key::Dynamic(heap.insert_integer(result.words)?)
    };
    Ok(Value::BigInt {
        negative: result.negative,
        words,
    })
}

pub struct Library {
    pub resource_namespace:
        fn(&mut Heap, usize, &ResourceModule<'_>, bool) -> Result<Slot, Failure>,
    pub generator_next: NonZeroU16,
    pub array_next: NonZeroU16,
    pub array_pop: NonZeroU16,
    pub array_push: NonZeroU16,
    pub number_conversion: NonZeroU16,
    pub bigint_conversion: NonZeroU16,
    pub script_entry: NonZeroU16,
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
    /// Identify lazy Script globals without installing the realm for ordinary names.
    pub realm_global: fn(&[u16]) -> bool,
    pub unavailable_intrinsic: fn(&[u16]) -> bool,
    pub install_global: fn(&mut Heap, &[u16]) -> Result<(), StorageError>,
    pub error: fn(&mut Heap, Exception) -> Result<Handle, StorageError>,
    pub classify: fn(&Heap, Handle) -> Option<Exception>,
    /// Only these callbacks may finish within their caller's paid word.
    pub constructor: fn(NonZeroU16) -> bool,
    pub synchronous: fn(NonZeroU16) -> bool,
    /// Pure one-step operations on a direct numeric argument.
    pub unary_number: fn(NonZeroU16, f64, Option<&[u16]>) -> Option<Slot>,
    /// Optional result for a resolved, effect-free native getter.
    pub read_native: fn(&Heap, NonZeroU16, Slot) -> Option<Result<Slot, Failure>>,
    pub step: fn(&mut Invocation<'_>) -> Result<Option<PropertyValue>, Failure>,
}

use calls::{Arguments, Forward};

// A paid service step can request only one transfer. Keep callback storage
// addressable by property operations and reject conflicting transfers.
enum Transfer {
    Call(Option<objects::Invoke>),
    Forward(Forward),
    Generator(Handle, Resume, Slot),
    Conflict(Option<objects::Invoke>),
}

impl Transfer {
    fn callback(&mut self) -> &mut Option<objects::Invoke> {
        if !matches!(self, Self::Call(_)) {
            *self = Self::Conflict(None);
        }
        match self {
            Self::Call(slot) | Self::Conflict(slot) => slot,
            _ => unreachable!(),
        }
    }

    fn schedule(&mut self, next: Self) {
        *self = if matches!(self, Self::Call(None)) {
            next
        } else {
            Self::Conflict(None)
        };
    }

    fn has_callback(&self) -> bool {
        matches!(self, Self::Call(Some(_)))
    }
}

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
    #[cfg(all(
        feature = "host-memory",
        target_has_atomic = "64",
        target_has_atomic = "ptr"
    ))]
    pub agent: Option<&'a dyn crate::memory::AgentHost>,
    pub wall_clock: Option<fn() -> i64>,
    pub imports: Option<&'a [DataModule<'a>]>,
    #[cfg(feature = "temporal-provider")]
    pub temporal_provider: Option<&'a dyn TemporalProvider>,
    #[cfg(feature = "intl")]
    pub locale_provider: Option<&'a dyn LocaleProvider>,
    pub resources: &'a [ResourceModule<'a>],
    pub heap: &'a mut Heap,
    program: &'a crate::Code<'a>,
    compiled: Vec<(Program, Option<code::EvalKey>)>,
    eval_site: Option<usize>,
    input: Arguments,
    registers: &'a [Slot],
    transfer: Transfer,
    async_body: bool,
    resume_forward: bool,
    service_state: &'a mut ServiceState,
    work: &'a mut u64,
    native_steps: &'a mut u16,
    global: Option<Handle>,
    reply: Option<Slot>,
    checking_presence: bool,
    catch: objects::Catch,
    raising: Option<Slot>,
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
    // The diagnostic copy keeps aliases independent in the heap budget.
    let backing = match key.kind() {
        ruvex_heap::PayloadKind::Empty => None,
        ruvex_heap::PayloadKind::Dynamic(id) if !cfg!(feature = "disable-wrapper-sharing") => {
            Some(id)
        }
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
    pub fn function_target(&self, h: Handle) -> Result<Handle, Failure> {
        calls::function_target(self.heap, h)
    }
    pub fn indirect_eval(&mut self) {
        self.eval_site = None;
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
    /// Binding metadata for the active direct evaluation site.
    pub fn eval_scope(&self) -> Option<&[u16]> {
        let ins = self.program.at(self.eval_site?.checked_sub(1)?)?;
        if ins.op != Op::EvalScope {
            return None;
        }
        self.program.text(ins.bc())
    }
    // REVIEW: publishing these literals permanently debits the code grant.
    /// A verified text-backed literal can outlive its evaluation without
    /// retaining a whole code unit. Never publish an index into a temporary pool.
    pub fn detached_eval_literal(&mut self, program: &Program) -> Result<Option<Slot>, Failure> {
        if program.words().len() != 2 {
            return Ok(None);
        }
        let load = program.at(0).ok_or(StorageError::Kind)?;
        let ret = program.at(1).ok_or(StorageError::Kind)?;
        if ret.op != Op::Return
            || ret.a != load.a
            || !matches!(load.op, Op::Text | Op::RegExpLiteral)
        {
            return Ok(None);
        }
        self.program.check_transient(program)?;
        let data = program.text(load.bc()).ok_or(StorageError::Kind)?;
        let mut units = self.heap.buffer(data.len())?;
        units.extend_from_slice(data);
        if load.op == Op::Text {
            return Ok(Some(Value::String(Key::Dynamic(self.heap.insert(units)?))));
        }
        if self.heap.realm().is_none() {
            (self.library.install)(self.heap)?;
        }
        (self.library.install_global)(self.heap, &b"RegExp".map(u16::from))?;
        let key = calls::word("lastIndex")?;
        let raw = self.heap.insert(units)?;
        Ok(Some(Value::Object(self.heap.regexp_dynamic(raw, key)?)))
    }

    // REVIEW: reinstalling the same unit exhausts existing dynamic code grants.
    /// Reuse verified code at its immutable direct-eval site. Each activation
    /// links fresh aliases that resolve dynamic shadowing at access time.
    pub fn reuse_eval(&mut self, input: Slot) -> Result<bool, Failure> {
        let Some(site) = self.eval_site.filter(|_| self.direct_eval()) else {
            return Ok(false);
        };
        let Some((index, key)) = self
            .program
            .cached_eval(site, self.string_units(input).ok_or(UNSUPPORTED)?)
        else {
            return Ok(false);
        };
        let encoded_len = key.encoded_len;
        // A hit avoids decoding but must pay the same source work and
        // respect a tighter grant applied between resumptions.
        if encoded_len >= self.compilation_budget() {
            return Err(StorageError::Limit.into());
        }
        self.charge_compilation(encoded_len as u64 + 1)?;
        let cells = self.program.functions()[usize::from(index)].cells;
        self.enter_eval(index, cells, &key.aliases)?;
        Ok(true)
    }
    pub fn execute_eval(
        &mut self,
        program: Program,
        aliases: alloc::vec::Vec<(u8, u8, bool)>,
        input: Option<(Slot, usize)>,
    ) -> Result<(), Failure> {
        if program.entry().slots < 2 || !self.compiled.is_empty() {
            return Err(UNSUPPORTED);
        }
        let index = self.program.next_function()? - 1;
        self.compiled
            .try_reserve_exact(1)
            .map_err(|_| StorageError::Allocation)?;
        self.enter_eval(index, program.entry().cells, &aliases)?;
        let key = input.and_then(|(s, len)| {
            code::EvalKey::new(
                self.eval_site?,
                self.string_units(s)?,
                len,
                aliases,
                &program,
            )
        });

        self.compiled.push((program, key));
        Ok(())
    }
    fn enter_eval(
        &mut self,
        index: u16,
        cells: u16,
        aliases: &[(u8, u8, bool)],
    ) -> Result<(), Failure> {
        let environment = if self.direct_eval()
            && let Some(caller) = self.enclosing.eval_environment()
        {
            let scope = self.heap.environment(Some(caller), cells)?;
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
        self.compiled.push((program, None));
        Ok(Value::Object(fun))
    }
    pub fn function_units(
        &self,
        index: u16,
    ) -> Option<impl Iterator<Item = u16> + Clone + use<'_>> {
        self.program.function_units(index)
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

    /// Borrow list-backed arguments without retaining a pointer across guest code.
    #[inline]
    pub fn dense_argument_numbers(&self) -> Option<impl Iterator<Item = Option<f64>> + Clone> {
        if self.count != self.input.count {
            return None;
        }
        let start = self.input.first as usize;
        let end = start.checked_add(self.input.count as usize)?;
        self.input.numbers(self.heap, start..end)
    }

    /// Schedule resumption of a suspended generator in its own register window.
    pub fn resume_generator(&mut self, h: Handle, kind: Resume, value: Slot) {
        self.transfer.schedule(Transfer::Generator(h, kind, value));
    }
    /// Schedule a call at the next paid step, using the current actuals after
    /// the first argument. The original register window stays immutable.
    pub fn forward_rest(&mut self, target: Handle, receiver: Slot) {
        let mut args = self.input;
        if args.count != 0 {
            args.first += 1;
            args.count -= 1;
        }
        self.transfer.schedule(Transfer::Forward(Forward {
            new_target: None,
            target,
            receiver,
            args,
        }));
    }

    /// Invoke a callback using the existing traced arguments after the first.
    /// Unlike tail forwarding, resume this service with the callback result.
    pub fn call_rest(&mut self, target: Handle, receiver: Slot) {
        self.forward_rest(target, receiver);
        self.resume_forward = true;
    }

    /// Copy starts on a paid range step. Reverse starts after a complete
    /// pair and borrows six further steps per pair, including both reads.
    pub fn move_array_prefix<const SWAP: bool>(
        &mut self,
        target: Handle,
        from: u64,
        to: u64,
        count: u64,
        backward: bool,
    ) -> u64 {
        if cfg!(feature = "disable-movement-prefix")
            || from >= u64::from(u32::MAX)
            || to >= u64::from(u32::MAX)
            || self.protected_global(target)
            || self.heap.has_proxies()
            || self.reply.is_some()
            || self.checking_presence
        {
            return 0;
        }
        let allowance = if SWAP {
            u32::from(*self.native_steps) / 6
        } else {
            1 + u32::from(*self.native_steps)
        };
        let limit = count.min(u64::from(allowance)) as u32;
        let done =
            self.heap
                .move_array_prefix::<SWAP>(target, from as u32, to as u32, limit, backward);
        *self.native_steps -= if SWAP {
            (done * 6) as u16
        } else {
            done.saturating_sub(1) as u16
        };
        u64::from(done)
    }

    /// Additional non-observable steps available before the next yield.
    pub fn private_allowance(&self) -> usize {
        if self.heap.collection_due() {
            0
        } else {
            usize::from(*self.native_steps)
        }
    }

    /// Execute one additional native step that cannot invoke guest code.
    /// On a heap limit, publish earlier progress before the VM retries the
    /// uncharged step. The closure must leave its cursor unchanged on limit.
    #[inline]
    pub fn private_step<T>(
        &mut self,
        step: impl FnOnce(&mut Self) -> Result<T, Failure>,
    ) -> Result<Option<T>, Failure> {
        if self.private_allowance() == 0 {
            return Ok(None);
        }
        *self.native_steps -= 1;
        match step(self) {
            Err(Failure::Storage(StorageError::Limit)) => {
                *self.native_steps += 1;
                Ok(None)
            }
            result => result.map(Some),
        }
    }

    /// Charge additional elements only after output publication succeeds.
    /// A failed reservation can retry without spending the same fuel twice.
    pub fn append_private_batch(
        &mut self,
        units: &[u16],
        additional: usize,
    ) -> Result<(), Failure> {
        if additional > self.private_allowance() {
            return Err(StorageError::Kind.into());
        }
        self.heap
            .push_fragments(self.output.ok_or(StorageError::Kind)?, &[units])?;
        *self.native_steps -= additional as u16;
        Ok(())
    }

    /// Pay for additional native steps that cannot call guest code.
    /// The caller has already paid for the first chunk. Stop before a GC.
    pub fn debit_private_chunks(&mut self, additional: usize) -> usize {
        if self.heap.collection_due() {
            return 0;
        }
        let paid = additional.min(usize::from(*self.native_steps));
        *self.native_steps -= paid as u16;
        paid
    }

    /// The current step already covers the first assignment.
    pub fn fill_array_prefix(
        &mut self,
        target: Handle,
        start: u64,
        count: u64,
        value: Slot,
    ) -> u64 {
        if cfg!(feature = "disable-movement-prefix")
            || start >= u64::from(u32::MAX)
            || self.protected_global(target)
            || self.heap.has_proxies()
        {
            return 0;
        }
        let limit = count.min(1 + u64::from(*self.native_steps)) as u32;
        let done = self
            .heap
            .fill_array_prefix(target, start as u32, limit, value);
        *self.native_steps -= done.saturating_sub(1) as u16;
        u64::from(done)
    }

    /// Only consume additional paid arguments after the current conversion
    /// completed. The first non-number still needs ordinary ToNumber.
    pub fn consume_numbers(&mut self, mut consume: impl FnMut(f64)) {
        if *self.native_steps == 0 || self.count != self.input.count || self.heap.collection_due() {
            return;
        }
        let Some(start) = (self.input.first as usize).checked_add(self.cursor) else {
            return;
        };
        let n = (self.count as usize)
            .saturating_sub(self.cursor)
            .min(usize::from(*self.native_steps));
        let Some(end) = start.checked_add(n) else {
            return;
        };
        if let Some(values) = self.input.numbers(self.heap, start..end) {
            let mut consumed = 0;
            for value in values {
                let Some(x) = value else { break };
                consume(x);
                consumed += 1;
            }
            self.cursor += consumed;
            *self.native_steps -= consumed as u16;
        }
    }

    /// Continue a native array push after reading its own writable length.
    /// Charge only committed writes. A missed guard or allocation leaves the
    /// cursor at the first unpaid argument for ordinary strict assignment.
    pub fn push_array_prefix(&mut self, target: Handle, first: Slot) -> bool {
        if self.count > 1
            && self.cursor == 0
            && self.input.list.is_none()
            && self.count == self.input.count
            && self.length < u64::from(u32::MAX)
        {
            let count = self.count.min(u32::from(*self.native_steps)) as usize;
            let start = self.input.first as usize;
            let Some(values) = self.registers.get(start..).and_then(|r| r.get(..count)) else {
                return false;
            };
            let done = self
                .heap
                .append_registers(target, self.length as u32, values);
            self.cursor = done;
            self.length += done as u64;
            *self.native_steps -= done as u16;
            if done < self.count as usize {
                return false;
            }
        }
        while self.cursor < self.count as usize {
            if *self.native_steps == 0
                || self.heap.collection_due()
                || self.length >= u64::from(u32::MAX)
            {
                return false;
            }
            let value = if self.cursor == 0 {
                first
            } else if let Ok(value) = self.argument(self.cursor as u32) {
                value
            } else {
                return false;
            };
            if !matches!(
                self.heap
                    .try_append_assignment(target, self.length as u32, value),
                Ok(true)
            ) {
                return false;
            }
            self.length += 1;
            self.cursor += 1;
            *self.native_steps -= 1;
        }
        // The length write and completion are separate observable fuel cuts.
        if *self.native_steps < 2 || self.heap.collection_due() {
            return false;
        }
        *self.native_steps -= 2;
        true
    }

    /// Advance the paid prefix of a dense list for a non-reentrant numeric
    /// intrinsic. The original list stays rooted in the continuation. If a
    /// non-number or accessor is reached, snapshot the prefix before the
    /// ordinary read can run guest code. Never charge a failed probe.
    pub fn scan_numeric_arguments(&mut self, input: Handle) -> Result<bool, Failure> {
        let start = self.cursor;
        if self.output != Some(input)
            || start as u64 >= self.length
            || self.length > u64::from(u32::MAX)
        {
            return Err(StorageError::Kind.into());
        }
        let end = if cfg!(feature = "disable-numeric-scan") {
            start + 1
        } else {
            (self.length as usize).min(start.saturating_add(1 + usize::from(*self.native_steps)))
        };
        if !cfg!(feature = "disable-numeric-scan")
            && let Some(values) = self.heap.dense_numbers(input, start..end)
        {
            let n = values.take_while(Option::is_some).count();
            if n != 0 {
                self.cursor += n;
                *self.native_steps -= (n - 1) as u16;
                return Ok(true);
            }
        }
        while self.cursor < end {
            if !matches!(
                self.heap.direct_index(input, self.cursor as u32)?,
                Some(Value::Number(_))
            ) {
                if self.cursor > start {
                    break;
                }
                let output = self.heap.array()?;
                for i in 0..start {
                    let value = calls::item(self.heap, input, i as u32)?;
                    if !self.heap.append_element(output, value)? {
                        return Err(StorageError::Kind.into());
                    }
                }
                self.output = Some(output);
                return Ok(false);
            }
            self.cursor += 1;
        }
        *self.native_steps -= (self.cursor - start - 1) as u16;
        Ok(true)
    }

    /// Continue a private argument snapshot only while every next element
    /// is own data. Stop before an observable read, a collection or a retry.
    pub fn extend_argument_list(&mut self, source: Slot) -> Result<(), Failure> {
        let (Value::Object(input), Some(output)) = (source, self.output) else {
            return Ok(());
        };
        if self.global == Some(input) || self.reply.is_some() || self.transfer.has_callback() {
            return Ok(());
        }
        let end = self.length.min(u64::from(u32::MAX));
        while *self.native_steps != 0 && (self.cursor as u64) < end && !self.heap.collection_due() {
            let Ok(Some(value)) = self.heap.direct_index(input, self.cursor as u32) else {
                break;
            };
            match self.heap.append_element(output, value) {
                Ok(true) => {}
                // Re-enter the normal collector with the committed prefix.
                Err(StorageError::Limit) => break,
                failure => {
                    *self.native_steps -= 1;
                    return Err(failure.err().unwrap_or(StorageError::Kind).into());
                }
            }
            self.cursor += 1;
            *self.native_steps -= 1;
        }
        Ok(())
    }

    /// Forward a private snapshot or an own numeric list validated for a
    /// trusted intrinsic that cannot re-enter guest code while reading it.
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
        self.transfer.schedule(Transfer::Forward(Forward {
            new_target: None,
            target,
            receiver,
            args: Arguments {
                list: list.map(crate::calls::ArgumentList::Array),
                first: 0,
                count,
            },
        }));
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
        let Transfer::Forward(ref mut route) = self.transfer else {
            return Err(StorageError::Kind.into());
        };
        route.new_target = Some(new_target);
        Ok(())
    }

    /// Recognize the same intrinsic array and arguments iterators as spread.
    pub fn array_iterator(&mut self, owner: Handle) -> Result<bool, Failure> {
        self.access().array_iterator(owner)
    }
    pub fn building_text(&self, owner: Handle) -> bool {
        self.enclosing.building_text(self.heap, owner)
    }
    fn global_names(&self, global: Handle) -> Result<Option<Handle>, Failure> {
        if self.global == Some(global) {
            Ok(self.enclosing.names)
        } else {
            Ok(self.heap.parked_names_of(global)?)
        }
    }

    fn global_entry(
        &mut self,
        global: Handle,
        key: &[u16],
    ) -> Result<Option<(Handle, Data<Slot>)>, Failure> {
        let names = self.global_names(global)?;
        // A borrowed intrinsic may execute outside the active script's realm.
        if self.heap.is_realm_global(global)? && !self.heap.shares_current_bindings(global)? {
            let previous = self.heap.enter_realm_of(global)?;
            let result =
                super::names::global_data(self.heap, Some(self.library), names, global, key);
            self.heap.enter_realm_of(previous)?;
            return result;
        }
        super::names::global_data(self.heap, Some(self.library), names, global, key)
    }

    pub fn global_own(
        &mut self,
        global: Handle,
        name: &[u16],
    ) -> Result<Option<Data<Slot>>, Failure> {
        Ok(self.global_entry(global, name)?.map(|(_, data)| data))
    }
    pub fn materialize_global(&mut self, global: Handle, key: &[u16]) -> Result<(), Failure> {
        let (owner, data) = self.global_entry(global, key)?.ok_or(StorageError::Kind)?;
        if owner == global || !data.attributes.configurable {
            return Err(StorageError::Kind.into());
        }
        let name = objects::copy_key(key)?;
        let script = self.global_names(global)? == Some(owner);
        let tombstone = if script {
            None
        } else {
            Some(objects::copy_key(key)?)
        };
        self.heap.materialize_global(global, name, data)?;
        let done = if let Some(name) = tombstone {
            self.heap.define(
                owner,
                name,
                Data {
                    value: Value::Boolean(true),
                    attributes: super::names::DELETED,
                },
                |_, _| false,
            )?
        } else {
            self.heap.delete(owner, key)?
        };
        if !done {
            return Err(StorageError::Kind.into());
        }
        Ok(())
    }

    /// A non-configurable data property may become read-only once. Commit
    /// the new value and attributes together in the original binding table.
    pub fn lock_global_data(
        &mut self,
        global: Handle,
        key: &[u16],
        value: Option<Slot>,
    ) -> Result<bool, Failure> {
        let Some((owner, mut data)) = self.global_entry(global, key)? else {
            return Ok(false);
        };
        if owner == global || data.attributes.configurable || !data.attributes.writable {
            return Ok(false);
        }
        if let Some(v) = value {
            data.value = v;
        }
        data.attributes.writable = false;
        Ok(self
            .heap
            .define(owner, objects::copy_key(key)?, data, |_, _| false)?)
    }

    /// Update a virtual global data property without exposing its backing table.
    /// A missing or physical property continues through ordinary reflection.
    pub fn update_global_data(
        &mut self,
        global: Handle,
        key: &[u16],
        value: Option<Slot>,
    ) -> Result<Option<bool>, Failure> {
        let Some((owner, mut data)) = self.global_entry(global, key)? else {
            return Ok(None);
        };
        if owner == global {
            return Ok(None);
        }
        if let Some(value) = value {
            if !data.attributes.writable {
                return Ok(Some(false));
            }
            return Ok(Some(self.heap.replace_hint(owner, key, value, &mut 0)?));
        } else {
            if !data.attributes.configurable {
                return Ok(Some(false));
            }
            if Some(owner) == self.global_names(global)? {
                return Ok(Some(self.heap.delete(owner, key)?));
            }
            data = Data {
                value: Value::Undefined,
                attributes: super::names::DELETED,
            };
        }
        Ok(Some(self.heap.define(
            owner,
            objects::copy_key(key)?,
            data,
            |_, _| false,
        )?))
    }

    pub fn script_property(&self, global: Handle, key: &[u16]) -> Result<Option<Slot>, Failure> {
        let Some(names) = self.global_names(global)? else {
            return Ok(None);
        };
        Ok(self
            .heap
            .own(names, key)?
            .filter(|d| d.attributes.enumerable)
            .map(|d| d.value))
    }

    /// Copy one object-backed Script binding into a private key snapshot.
    /// Hidden entries are lexical bindings and never become object keys.
    pub fn copy_script_key(
        &mut self,
        global: Handle,
        out: Handle,
        index: usize,
    ) -> Result<bool, Failure> {
        let Some(names) = self.global_names(global)? else {
            return Ok(false);
        };
        let Some((key, data)) = self.heap.field(names, index)? else {
            return Ok(false);
        };
        if data.attributes.enumerable {
            let key = objects::copy_key(&key)?;
            self.heap
                .define(out, key, Data::ordinary(Value::Undefined), |_, _| false)?;
        }
        Ok(true)
    }

    /// Check a lazy name without allocating its constructor or namespace.
    pub fn realm_name_deleted(&self, global: Handle, key: &[u16]) -> Result<bool, Failure> {
        let bindings = self
            .heap
            .realm_of(global)?
            .ok_or(StorageError::Kind)?
            .bindings;
        Ok(self.heap.own(bindings, key)?.is_some_and(|d| {
            d.attributes == super::names::DELETED && matches!(d.value, Value::Undefined)
        }))
    }

    pub fn protected_global(&self, h: Handle) -> bool {
        self.global == Some(h) || self.heap.is_realm_global(h).unwrap_or(false)
    }
    pub fn same(&self, a: Slot, b: Slot) -> bool {
        match (a, b) {
            (Value::Object(a), Value::Object(b)) => a == b,
            (Value::Object(_), _) | (_, Value::Object(_)) => false,
            _ => view(&a, self.program, self.heap).same_value(view(&b, self.program, self.heap)),
        }
    }
    pub fn truthy(&self, v: Slot) -> bool {
        crate::truthy(v, self.program, self.heap)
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
    pub fn observed_literal(
        &mut self,
        target: Handle,
        index: u16,
    ) -> Result<Option<ruvex_heap::Data<ruvex_heap::Member>>, Failure> {
        let name = self.program.text(index).ok_or(StorageError::Kind)?;
        Ok(self.heap.observed_member(target, name)?)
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
    pub fn metered_literal_hits(&self) -> bool {
        self.service_state.metered_hits
    }
    /// Reuse per-program scratch after consuming a literal operation's output.
    /// The state must not retain guest handles or references into the heap.
    pub fn literal_cache<S: Default + Send + Sync + 'static>(
        &mut self,
    ) -> Result<&mut S, StorageError> {
        self.service_state.get()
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
            self.service_state.get()?,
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
    /// Commit a segment only after all observable coercion has completed.
    pub fn append_string_step(&mut self, output: Handle, value: Slot) -> Result<bool, Failure> {
        let Some(primitive) = self.primitive_step(value, true)? else {
            return Ok(false);
        };
        if matches!(primitive, Value::Symbol(_)) {
            return Err(Failure::Thrown(Exception::TypeError));
        }
        text::append_primitive(output, primitive, self.program, self.heap, self.work)?;
        Ok(true)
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
        let Some(v) = self.primitive_step(value, false)? else {
            return Ok(None);
        };
        convert_bigint(v, width, self.program, self.heap, self.work).map(Some)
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
        if (cfg!(feature = "disable-proxy-skip") || self.heap.has_proxies())
            && self.access().proxy_lookup(base, &[], Some(key))?
        {
            let method = (self.library.reflect)(self.heap, Op::Get)?;
            self.call_three(
                method,
                Value::Undefined,
                [Value::Object(base), Value::Symbol(key), receiver],
            );
            return Ok(None);
        }
        let found = objects::lookup_symbol(self.heap, base, key)?;
        self.found_field(found, receiver)
    }
    /// Return a missing field separately from an explicit undefined. The
    /// outer None means the caller must suspend for the property getter.
    pub fn descriptor_field(
        &mut self,
        receiver: Handle,
        name: &str,
    ) -> Result<Option<Option<Slot>>, Failure> {
        self.receiver_field(receiver, Value::Object(receiver), name)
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
        // Short intrinsic names are borrowed only for the synchronous lookup.
        // Pending proxy calls copy their arguments into managed storage.
        let mut units = [0u16; 32];
        if name.len() <= units.len() && name.is_ascii() {
            for (unit, byte) in units.iter_mut().zip(name.bytes()) {
                *unit = u16::from(byte);
            }
            return self.lookup_field(base, receiver, &units[..name.len()]);
        }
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
        // Resolve a descriptor and detect an interposed proxy in the same
        // walk. Reflect still receives the original base and receiver.
        let intercept = cfg!(feature = "disable-proxy-skip") || self.heap.has_proxies();
        if !(intercept && self.heap.is_proxy(base)?) {
            if self.protected_global(base)
                && let Some(data) = self.global_own(base, key)?
            {
                return Ok(Some(Some(data.value)));
            }
            if let Some(found) = objects::walk(
                self.heap,
                Some(self.library),
                self.enclosing.names,
                self.global.filter(|&g| g != base),
                base,
                key,
                intercept,
            )? {
                return self.found_field(found, receiver);
            }
        }
        let method = (self.library.reflect)(self.heap, Op::Get)?;
        let mut text = self.heap.buffer(key.len())?;
        text.extend_from_slice(key);
        let name = Value::String(Key::Dynamic(self.heap.insert(text)?));
        self.call_three(
            method,
            Value::Undefined,
            [Value::Object(base), name, receiver],
        );
        Ok(None)
    }
    fn found_field(
        &mut self,
        found: objects::Found,
        receiver: Slot,
    ) -> Result<Option<Option<Slot>>, Failure> {
        match found {
            objects::Found::Data(_, data) => Ok(Some(Some(data.value))),
            objects::Found::Absent | objects::Found::InvalidIndex(_) => Ok(Some(None)),
            objects::Found::Accessor { get: None, .. } => Ok(Some(Some(Value::Undefined))),
            objects::Found::Accessor {
                get: Some(method), ..
            } => {
                *self.transfer.callback() = Some(objects::Invoke {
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
        self.transform_step_with(base, receiver, name, |_| Ok(argument))
    }

    /// Materialize the argument only when a callable hook will observe it.
    /// The callback must root any new guest value before returning it.
    pub fn transform_step_with(
        &mut self,
        base: Handle,
        receiver: Slot,
        name: &[u16],
        argument: impl FnOnce(&mut Self) -> Result<Slot, Failure>,
    ) -> Result<Option<Slot>, Failure> {
        if self.phase == 1 {
            self.phase = 0;
            return Ok(Some(self.reply.take().ok_or(StorageError::Kind)?));
        }
        let Some(field) = self.lookup_field(base, receiver, name)? else {
            return Ok(None);
        };
        if let Some(Value::Object(method)) = field
            && self.heap.is_callable(method)?
        {
            let argument = argument(self)?;
            self.phase = 1;
            *self.transfer.callback() = Some(objects::Invoke {
                method,
                argument: objects::Argument::Pass(receiver, argument),
            });
            return Ok(None);
        }
        Ok(Some(receiver))
    }
    /// Check constructor capability without reading the public prototype.
    pub fn is_constructor(&self, method: Handle) -> Result<bool, Failure> {
        calls::is_constructor(self.heap, self.program, Some(self.library), method)
    }

    /// Preserve the observable difference between no argument and undefined.
    pub fn construct_zero(&mut self, method: Handle) {
        *self.transfer.callback() = Some(objects::Invoke {
            method,
            argument: objects::Argument::Construct([Value::Undefined; 3], 0),
        });
    }
    /// Run an observable constructor in its own paid register activation.
    pub fn construct_one(&mut self, method: Handle, arg: Slot) {
        *self.transfer.callback() = Some(objects::Invoke {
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
        *self.transfer.callback() = Some(objects::Invoke {
            method,
            argument: objects::Argument::Construct(args, if length.is_some() { 3 } else { 2 }),
        });
    }

    pub fn call_zero(&mut self, method: Handle, receiver: Slot) {
        *self.transfer.callback() = Some(objects::Invoke {
            method,
            argument: objects::Argument::Get(receiver),
        });
    }
    pub fn call_one(&mut self, method: Handle, receiver: Slot, value: Slot) {
        *self.transfer.callback() = Some(objects::Invoke {
            method,
            argument: objects::Argument::Pass(receiver, value),
        });
    }
    fn binary_result(&self, pc: usize) -> Option<ruvex_bytecode::Decoded> {
        if let Some(op) = self.program.at(pc)
            && matches!(
                op.op,
                Op::Plus | Op::Minus | Op::Times | Op::Quotient | Op::Rem
            )
            && matches!((op.b, op.c), (2, 3) | (3, 2))
            && let Some(ret) = self.program.at(pc + 1)
            && ret.op == Op::Return
            && ret.a == op.a
        {
            Some(op)
        } else {
            None
        }
    }

    // An absent binding declines the scan. An ordinary first instruction
    // needs no captured slot. Never retain a value beyond a private batch.
    fn leading_capture(
        &self,
        pc: usize,
        environment: Option<Handle>,
    ) -> Option<Option<(Decoded, Slot)>> {
        let word = self.program.at(pc)?;
        if word.op != Op::LoadCell {
            return Some(None);
        }
        let value = self.heap.cell(environment?, word.b, word.c).ok()??;
        Some(Some((word, value)))
    }

    /// Borrow the heap and a pure two-number callback for a private batch.
    /// Each success covers the call, arithmetic, return and reply. The
    /// current service instruction is already paid for the first pair.
    pub fn numeric_pairs(
        &mut self,
        method: Handle,
    ) -> Option<(&mut Heap, impl FnMut(f64, f64) -> Option<f64> + use<'_>)> {
        if *self.native_steps < 3
            || self.reply.is_some()
            || self.checking_presence
            || self.heap.has_proxies()
        {
            return None;
        }
        let (pc, count, environment) = self.enclosing.scalar_callback_body(
            self.heap,
            self.program,
            method,
            core::mem::size_of_val(self.registers),
        )?;
        if count < 2 {
            return None;
        }
        let op = self.binary_result(pc);
        let capture = if op.is_none() {
            match self.leading_capture(pc, environment)? {
                Some((word, Value::Number(n))) => Some((word, n)),
                Some(_) => return None,
                None => None,
            }
        } else {
            None
        };
        let prefix = u16::from(capture.is_some());
        let pc = pc + usize::from(prefix);
        let program = self.program;
        let steps = &mut *self.native_steps;
        let mut overhead = 1;
        Some((self.heap, move |a, b| {
            let (value, words) = if let Some(op) = op {
                let (x, y) = if op.b == 2 { (a, b) } else { (b, a) };
                (super::scalar::arithmetic(op.op, x, y), 2)
            } else {
                let fuel = steps.checked_sub(overhead + prefix)?.min(32 - prefix);
                super::scalar::pair(program, pc, a, b, None, capture, fuel)?
            };
            *steps = steps.checked_sub(words + overhead + prefix)?;
            overhead = 2;
            Some(value)
        }))
    }

    pub fn call_two(&mut self, method: Handle, receiver: Slot, args: [Slot; 2]) {
        *self.transfer.callback() = Some(objects::Invoke {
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
        Ok((!self.transfer.has_callback()).then_some(result))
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
        *self.transfer.callback() = Some(objects::Invoke {
            method,
            argument: objects::Argument::Visit(receiver, args),
        });
    }
    pub fn call_four(&mut self, method: Handle, receiver: Slot, args: [Slot; 4]) {
        *self.transfer.callback() = Some(objects::Invoke {
            method,
            argument: objects::Argument::Four(receiver, args),
        });
    }
    pub fn forward_input(&mut self, target: Handle, new_target: Option<Handle>) {
        self.transfer.schedule(Transfer::Forward(Forward {
            target,
            receiver: self.receiver,
            args: self.input,
            new_target,
        }));
    }
    /// Consume a run of own numeric elements. The first read was paid by
    /// the caller. Each further read, guest word and receive step is paid
    /// before advancing the cursor. Leave the final completion to the caller.
    pub fn fold_numbers(&mut self, method: Handle, base: Handle, reverse: bool) -> bool {
        let start = self.cursor;
        self.scan_numbers::<true>(method, base, reverse, Value::Undefined, false);
        self.cursor != start
    }

    /// Stop at the requested truth value. A miss may still consume a prefix.
    /// The caller resumes ordinary lookup at the first unconsumed position.
    pub fn search_numbers(
        &mut self,
        method: Handle,
        base: Handle,
        reverse: bool,
        receiver: Slot,
        stop: bool,
    ) -> Option<(u32, Slot)> {
        self.scan_numbers::<false>(method, base, reverse, receiver, stop)
    }

    // Resolve operands once for a comparison immediately returned by
    // the callback. A leading load shadows its destination parameter.
    fn numeric_test(
        &self,
        pc: usize,
        count: usize,
        capture: Option<(usize, Slot)>,
    ) -> Option<(Op, NumericInput, NumericInput, u16)> {
        let first = self.program.at(pc)?;
        let literal = first.op == Op::Constant;
        let fixed = if literal {
            Some((usize::from(first.a), self.program.constant(first.bc())?))
        } else if let Some((dst, Value::Number(n))) = capture {
            Some((dst, n))
        } else if capture.is_some() {
            return None;
        } else {
            None
        };
        if literal && capture.is_some() {
            return None;
        }
        let at = pc + usize::from(literal);
        let op = self.program.at(at)?;
        let ret = self.program.at(at + 1)?;
        if ret.op != Op::Return || ret.a != op.a {
            return None;
        }
        use Op::*;
        if !matches!(
            op.op,
            StrictEq | StrictNe | Equal | NotEqual | Less | AtMost | Greater | AtLeast
        ) {
            return None;
        }
        let source = |r: u8| match fixed {
            Some((dst, n)) if dst == usize::from(r) => Some(NumericInput::Fixed(n)),
            _ if r == 2 && count >= 1 => Some(NumericInput::Item),
            _ if r == 3 && count >= 2 => Some(NumericInput::Index),
            _ => None,
        };
        Some((op.op, source(op.b)?, source(op.c)?, 2 + u16::from(literal)))
    }

    fn scan_numbers<const FOLD: bool>(
        &mut self,
        method: Handle,
        base: Handle,
        reverse: bool,
        receiver: Slot,
        stop: bool,
    ) -> Option<(u32, Slot)> {
        if *self.native_steps < 2
            || self.reply.is_some()
            || self.checking_presence
            || self.heap.has_proxies()
            || self.global == Some(base)
            || self.length > u64::from(u32::MAX)
            || self.cursor as u64 >= self.length
            || (FOLD && !matches!(self.saved, Some(Value::Number(_))))
        {
            return None;
        }
        let (pc, count, environment) = self.enclosing.scalar_callback_body(
            self.heap,
            self.program,
            method,
            core::mem::size_of_val(self.registers),
        )?;
        // This scan cannot execute guest effects, mutate bindings or collect.
        // Reuse a leading capture only until the scan yields to the caller.
        let capture = self.leading_capture(pc, environment)?;
        // A binary operation returning its result needs no callback frame.
        // Keep both guest instructions visible to the step budget.
        let binary = if FOLD && count >= 2 && capture.is_none() {
            self.binary_result(pc)
        } else {
            None
        };
        let numeric_capture = match capture {
            Some((word, Value::Number(n))) => Some((word, n)),
            _ => None,
        };
        let mut pair = FOLD
            && count >= 2
            && binary.is_none()
            && (capture.is_none() || numeric_capture.is_some());
        let capture = capture.map(|(word, v)| (usize::from(word.a), v));
        let prefix = u16::from(capture.is_some());
        let pc = pc + usize::from(prefix);
        let test = if FOLD {
            None
        } else {
            self.numeric_test(pc, count, capture)
        };
        let start = self.cursor;
        let length = self.length as usize;
        let view = self.heap.numeric_view(base, length);
        let range = if reverse {
            0..length - start
        } else {
            start..length
        };
        let mut dense = self.heap.dense_numbers(base, range);
        while (self.cursor as u64) < self.length {
            let overhead = 1 + prefix + u16::from(self.cursor != start);
            if *self.native_steps <= overhead {
                break;
            }
            let i = if reverse {
                self.length - 1 - self.cursor as u64
            } else {
                self.cursor as u64
            };
            let value = if let Some(read) = &view {
                Value::Number(read(i as usize)?)
            } else if let Some(iter) = &mut dense {
                let item = if reverse {
                    iter.next_back()
                } else {
                    iter.next()
                };
                Value::Number(item??)
            } else if let Ok(Some(value @ Value::Number(_))) =
                self.heap.direct_index(base, i as u32)
            {
                value
            } else {
                break;
            };
            if let Some(op) = binary {
                if *self.native_steps < overhead + 2 {
                    break;
                }
                let (Some(Value::Number(acc)), Value::Number(item)) = (self.saved, value) else {
                    break;
                };
                let (x, y) = if op.b == 2 { (acc, item) } else { (item, acc) };
                self.saved = Some(Value::Number(super::scalar::arithmetic(op.op, x, y)));
                *self.native_steps -= overhead + 2;
                self.cursor += 1;
                continue;
            }
            if pair {
                let (Some(Value::Number(acc)), Value::Number(item)) = (self.saved, value) else {
                    break;
                };
                if let Some((answer, words)) = super::scalar::pair(
                    self.program,
                    pc,
                    acc,
                    item,
                    (count >= 3).then_some(i as u32),
                    numeric_capture,
                    (*self.native_steps - overhead).min(32 - prefix),
                ) {
                    self.saved = Some(Value::Number(answer));
                    *self.native_steps -= overhead + words;
                    self.cursor += 1;
                    continue;
                }
                // Do not speculate again on the same callback during this scan.
                pair = false;
            }
            if let Some((op, lhs, rhs, cost)) = test {
                if *self.native_steps < overhead + cost {
                    break;
                }
                let Value::Number(item) = value else { break };
                let matched = super::scalar::compare_numbers(
                    op,
                    lhs.read(item, i as u32),
                    rhs.read(item, i as u32),
                )?;
                *self.native_steps -= overhead + cost;
                self.cursor += 1;
                if matched == stop {
                    return Some((i as u32, value));
                }
                continue;
            }
            // Only declared parameters are initialized. Rest and arguments
            // observers have already been excluded by the verified plan.
            let mut slots = [Value::Undefined; 16];
            slots[0] = Value::Object(method);
            slots[1] = receiver;
            let first = 2 + usize::from(FOLD);
            if FOLD && count != 0 {
                slots[2] = self.saved.expect("numeric accumulator");
            }
            if count > first - 2 {
                slots[first] = value;
            }
            if count > first - 1 {
                slots[first + 1] = Value::Number(i as f64);
            }
            if count > first {
                slots[first + 2] = Value::Object(base);
            }
            if let Some((dst, value)) = capture {
                slots[dst] = value;
            }
            let Some((answer, spent)) = Task::scalar_body(
                self.program,
                self.heap,
                pc,
                environment,
                &mut slots,
                u64::from((*self.native_steps - overhead).min(32 - prefix)),
                None,
            ) else {
                break;
            };
            if FOLD && !matches!(answer, Value::Number(_)) {
                break;
            }
            *self.native_steps -= overhead + spent as u16;
            self.cursor += 1;
            if FOLD {
                self.saved = Some(answer);
            } else if self.truthy(answer) == stop {
                return Some((i as u32, value));
            }
        }
        None
    }

    pub fn call_fold(&mut self, method: Handle, args: [Slot; 4]) {
        *self.transfer.callback() = Some(objects::Invoke {
            method,
            argument: objects::Argument::Fold(args),
        });
    }
    /// Resume this invocation on a guest throw from the pending call.
    /// Host failures and budget exits always bypass this mechanism.
    pub fn catch_callback(&mut self) {
        debug_assert!(
            (self.transfer.has_callback()
                || (self.resume_forward && matches!(self.transfer, Transfer::Forward(_))))
                && self.catch == objects::Catch::Off
        );
        self.catch = objects::Catch::Armed;
    }

    /// A multi-step conversion may yield with or without a guest call.
    pub fn catch_if_pending(&mut self) {
        if self.transfer.has_callback() {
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
            read_key: &mut self.service_state.read_key,
            work: self.work,
            invoke: self.transfer.callback(),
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
        // Global var bindings may live outside the object's own field list.
        // Consult them before following a prototype or invoking a trap.
        let global = self.protected_global(h);
        if global
            && self.reply.is_none()
            && !self.checking_presence
            && let Some(data) = self.global_own(h, &key)?
        {
            return Ok(Some(Some(data.value)));
        }
        if self.checking_presence {
            self.checking_presence = false;
            if self.callback_result()? != Value::Boolean(true) {
                return Ok(Some(None));
            }
        } else if self.reply.is_none()
            && (cfg!(feature = "disable-proxy-skip") || self.heap.has_proxies())
            && self.access().proxy_lookup(h, &key, None)?
        {
            let name = Value::String(Key::Dynamic(self.heap.insert(key)?));
            return self.ask_presence(h, name);
        } else if global && self.reply.is_none() {
            // The global binding table was already checked. Only physical
            // members and inherited fields remain on this path.
            let found = objects::lookup(
                self.heap,
                Some(self.library),
                self.enclosing.names,
                None,
                h,
                &key,
            )?;
            return self.found_field(found, Value::Object(h));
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
            if !cfg!(feature = "disable-service-index-read")
                && self.global != Some(h)
                && let Some(v) = self.heap.direct_index(h, i)?
            {
                return Ok(Some(Some(v)));
            }
            if !cfg!(feature = "disable-service-index-spelling") {
                return self.property_field(h, &ruvex_heap::FieldName::index(i));
            }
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
        Ok((!self.transfer.has_callback()).then_some(value))
    }
    // Only the non-configurable virtual array length is free of user
    // hooks. Even an equal write must still throw when it is read-only.
    fn length_already_set(&self, target: Handle, length: f64) -> Result<bool, Failure> {
        if cfg!(feature = "disable-equal-length-write") {
            return Ok(false);
        }
        Ok(self
            .heap
            .length(target)?
            .is_some_and(|d| d.attributes.writable && f64::from(d.value) == length)
            && !self.heap.is_proxy(target)?)
    }

    /// Strict length assignment to a collection created by an arbitrary
    /// constructor. Re-enter only for a pending array truncation. A setter
    /// already scheduled on this step must never be called a second time.
    pub fn finish_length(&mut self, target: Handle, length: u64) -> Result<bool, Failure> {
        if self.length_already_set(target, length as f64)? {
            return Ok(true);
        }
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
        if let (None, Value::Object(h), Value::Number(n)) = (index, self.receiver, value)
            && self.length_already_set(h, n)?
        {
            return Ok(());
        }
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
            && matches!(value, Value::Object(_))
            && matches!(base,Value::Object(h) if self.heap.is_indexed(h)?)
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
    /// Opt in to bounded lookup costs on immutable regexp literal hits.
    /// Off by default so logical work stays independent of cache residency.
    pub fn set_metered_literal_hits(&mut self, enabled: bool) {
        self.service_state.metered_hits = enabled;
    }

    pub(super) fn discard_metered_literals(&mut self) {
        if self.service_state.metered_hits {
            self.service_state.data = None;
        }
    }

    pub fn with_library(mut self, library: &'static Library) -> Result<Self, StorageError> {
        if self.library.is_some() || self.reentered || self.pc != 0 || self.result.is_some() {
            return Err(StorageError::Kind);
        }
        self.library = Some(library);
        Ok(self)
    }
    pub(super) fn immediate(
        &mut self,
        code: NonZeroU16,
        invoke: &objects::Invoke,
    ) -> Result<Slot, Failure> {
        let library = self.library.ok_or(UNSUPPORTED)?;
        if !cfg!(feature = "disable-native-getter")
            && !self.strings.has_realms()
            && let Some(result) =
                (library.read_native)(&self.strings, code, invoke.argument.receiver())
        {
            return result;
        }
        let registers = invoke.argument.values();
        let count = registers.len() as u32;
        let mut request = Invocation {
            eval_site: None,
            compiled: Vec::new(),
            #[cfg(all(
                feature = "host-memory",
                target_has_atomic = "64",
                target_has_atomic = "ptr"
            ))]
            agent: self.agent,
            wall_clock: self.wall_clock,
            imports: self.imports,
            #[cfg(feature = "temporal-provider")]
            temporal_provider: self.temporal_provider,
            #[cfg(feature = "intl")]
            locale_provider: self.locale_provider,
            resources: self.resources,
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
            transfer: Transfer::Call(None),
            async_body: false,
            resume_forward: false,
            output: None,
            cursor: 0,
            phase: 0,
            conversion: Default::default(),
            length: 0,
            saved: None,
            heap: &mut self.strings,
            program: &self.program,
            service_state: &mut self.service_state,
            work: &mut self.integer_work,
            native_steps: &mut self.native_steps,
            global: self.calls.global,
            reply: None,
            checking_presence: false,
            catch: objects::Catch::Off,
            raising: None,
        };
        let step = (library.step)(&mut request);
        if matches!(step, Err(Failure::Uncaught)) {
            self.calls.thrown = Some(request.raising.ok_or(StorageError::Kind)?);
            return Err(Failure::Uncaught);
        }
        let result = step?.ok_or(UNSUPPORTED)?;
        if !matches!(request.transfer, Transfer::Call(None)) {
            return Err(UNSUPPORTED);
        }
        if let Some((program, key)) = request.compiled.pop() {
            self.program.install(program, key)?;
        }
        Ok(result)
    }

    pub(super) fn async_entry(&mut self, ins: Decoded) -> Result<(), Failure> {
        if self.calls.constructing(ins.op) {
            return Err(Failure::Thrown(Exception::TypeError));
        }
        self.service(ins, self.library.ok_or(UNSUPPORTED)?.async_entry)
    }
    fn try_register_push(&mut self, ins: Decoded, code: NonZeroU16) -> Result<bool, Failure> {
        let slots = self.frame.slots();
        let receiver = usize::from(ins.b) + 1;
        let Value::Object(h) = slots[receiver] else {
            return Ok(false);
        };
        let Some(length) = self.strings.length(h)? else {
            return Ok(false);
        };
        if !length.attributes.writable || self.strings.is_proxy(h)? {
            return Ok(false);
        }
        let count = usize::from(ins.c);
        let paid = count.min(usize::from(self.native_steps));
        let args = slots
            .get(receiver + 1..receiver + 1 + paid)
            .ok_or(StorageError::Kind)?;
        let done = match args {
            [] => 0,
            [value] if length.value < u32::MAX && !self.strings.collection_due() => {
                usize::from(matches!(
                    self.strings.try_append_assignment(h, length.value, *value),
                    Ok(true)
                ))
            }
            _ => self.strings.append_registers(h, length.value, args),
        };
        self.native_steps -= done as u16;
        let next = u64::from(length.value) + done as u64;
        if done == count && self.native_steps >= 2 && !self.strings.collection_due() {
            self.native_steps -= 2;
            self.calls.finish_route();
            slots[usize::from(ins.a)] = Value::Number(next as f64);
        } else {
            // The length read and successful writes are already paid.
            // Resume before the first missing assignment, even on GC retry.
            let state = self.calls.effects();
            state.native_phase = 1;
            state.native_length = next;
            state.cursor = done;
            self.pc -= 1;
            self.queue_service_step(ins, code);
        }
        Ok(true)
    }

    fn try_register_resume(&mut self, ins: Decoded) -> Result<bool, Failure> {
        use ruvex_heap::GeneratorState;
        if ins.op != Op::Call
            || self.calls.forwarded().is_some()
            || self.calls.in_callback()
            || self.strings.has_realms()
            || self.calls.current_effects().native_phase != 0
            || self.calls.current_effects().saved.is_some()
            || self.calls.current_effects().keys.is_some()
            || self.strings.collection_due()
        {
            return Ok(false);
        }
        let receiver = usize::from(ins.b) + 1;
        let Value::Object(it) = self.frame.slots()[receiver] else {
            return Ok(false);
        };
        if !matches!(
            self.strings.generator_state(it)?,
            Some(GeneratorState::Start | GeneratorState::Yield)
        ) {
            return Ok(false);
        }
        let input = if ins.c == 0 {
            Value::Undefined
        } else {
            self.frame.slots()[receiver + 1]
        };
        self.resume_generator(ins, it, Resume::Next, input)?;
        Ok(true)
    }

    pub(super) fn service(&mut self, ins: Decoded, code: NonZeroU16) -> Result<(), Failure> {
        let library = self.library.ok_or(UNSUPPORTED)?;
        // Direct register calls need no Invocation until an observable
        // boundary. Match the registered native identity, never a key name.
        if !cfg!(feature = "disable-conversion-dispatch")
            && (code == library.number_conversion || code == library.bigint_conversion)
            && ins.op == Op::Call
            && ins.c == 1
            && self.calls.forwarded().is_none()
            && !self.calls.in_callback()
            && !self.strings.has_realms()
            && self.calls.current_effects().native_phase == 0
            && self.calls.current_effects().saved.is_none()
            && !self.strings.collection_due()
        {
            let input = self.frame.slots()[usize::from(ins.b) + 2];
            let converted = match input {
                Value::BigInt { .. } if code == library.number_conversion => {
                    let value = view(&input, &self.program, &self.strings);
                    let number = integer::reference(value)
                        .ok_or(StorageError::Kind)?
                        .as_number();
                    Some(Value::Number(number))
                }
                Value::BigInt { .. } => Some(input),
                Value::Number(_) | Value::Boolean(_) if code == library.bigint_conversion => {
                    Some(convert_bigint(
                        input,
                        None,
                        &self.program,
                        &mut self.strings,
                        &mut self.integer_work,
                    )?)
                }
                _ => None,
            };
            if let Some(value) = converted {
                self.calls.finish_route();
                self.frame.slots()[usize::from(ins.a)] = value;
                return Ok(());
            }
        }
        if !cfg!(feature = "disable-array-dispatch")
            && (code == library.array_push
                || code == library.array_pop
                || code == library.array_next)
            && ins.op == Op::Call
            && self.calls.forwarded().is_none()
            && !self.calls.in_callback()
            && !self.strings.has_realms()
            && self.calls.current_effects().native_phase == 0
            && self.calls.current_effects().saved.is_none()
        {
            if code == library.array_push {
                if self.try_register_push(ins, code)? {
                    return Ok(());
                }
            } else if code == library.array_pop {
                // Reserve all phases before mutating. A hole or accessor needs
                // ordinary Get, and a failed deletion must leave length intact.
                if self.native_steps >= 4
                    && !self.strings.collection_due()
                    && let Value::Object(h) = self.frame.slots()[usize::from(ins.b) + 1]
                    && let Some(length) = self.strings.length(h)?
                    && length.attributes.writable
                    && let Some(last) = length.value.checked_sub(1)
                    && let Some(value) = self
                        .strings
                        .dense_elements(h, last as usize..length.value as usize)
                        .and_then(|mut tail| tail.next().flatten())
                    && self.strings.remove_index_tail(h, last, 1)? == 1
                {
                    self.native_steps -= 4;
                    self.calls.finish_route();
                    self.frame.slots()[usize::from(ins.a)] = value;
                    return Ok(());
                }
            } else if self.calls.current_effects().keys.is_none()
                && !self.strings.collection_due()
                && let Value::Object(it) = self.frame.slots()[usize::from(ins.b) + 1]
                && let Some(result) = self.strings.try_array_iterator_step(it)?
            {
                self.calls.finish_route();
                self.frame.slots()[usize::from(ins.a)] = Value::Object(result);
                return Ok(());
            }
        }
        if !cfg!(feature = "disable-generator-dispatch")
            && code == library.generator_next
            && self.try_register_resume(ins)?
        {
            return Ok(());
        }
        let (receiver, input, target) = if let Some(route) = self.calls.forwarded() {
            (route.receiver, route.args, Some(route.target))
        } else {
            (
                self.frame.slots()[usize::from(ins.b) + 1],
                self.direct_arguments(ins)?,
                None,
            )
        };
        #[cfg(feature = "host-memory")]
        let code = if let Some(spec) = self.memory
            && code.get() >= memory::FIRST_CODE
        {
            if code.get() != memory::MemoryOperation::RunScript as u16 {
                return self.memory_call(ins, code, input);
            }
            if !spec
                .exports
                .iter()
                .any(|(_, op)| *op == memory::MemoryOperation::RunScript)
            {
                return Err(Failure::Unsupported(Feature::HostBinding));
            }
            library.script_entry
        } else {
            code
        };
        let alternate_target = self.explicit_target(ins)?;
        let slots = self.frame.slots();
        let callee = match target {
            Some(h) => h,
            None => match slots[usize::from(ins.b)] {
                Value::Object(h) => h,
                _ => return Err(StorageError::Kind.into()),
            },
        };
        // A synchronous return never rolls back a callback. Borrow the
        // active state until a suspension actually needs a snapshot.
        let before = self.calls.current_effects();
        let mut request = Invocation {
            eval_site: if target.is_none() && !self.calls.in_callback() {
                self.pc.checked_sub(1)
            } else {
                None
            },
            compiled: Vec::new(),
            #[cfg(all(
                feature = "host-memory",
                target_has_atomic = "64",
                target_has_atomic = "ptr"
            ))]
            agent: self.agent,
            wall_clock: self.wall_clock,
            imports: self.imports,
            #[cfg(feature = "temporal-provider")]
            temporal_provider: self.temporal_provider,
            #[cfg(feature = "intl")]
            locale_provider: self.locale_provider,
            resources: self.resources,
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
            resume_forward: false,
            registers: slots,
            transfer: Transfer::Call(None),
            input,
            output: before.keys,
            cursor: before.cursor,
            phase: before.native_phase,
            conversion: before.conversion,
            length: before.native_length,
            saved: before.saved,
            heap: &mut self.strings,
            program: &self.program,
            service_state: &mut self.service_state,
            work: &mut self.integer_work,
            native_steps: &mut self.native_steps,
            global: self.calls.global,
            reply: before.value,
            checking_presence: before.checking_presence,
            catch: before.catch,
            raising: None,
        };
        let step = (library.step)(&mut request);
        if matches!(step, Err(Failure::Uncaught)) {
            self.calls.thrown = Some(request.raising.ok_or(StorageError::Kind)?);
            return Err(Failure::Uncaught);
        }
        if let Some(result) = step? {
            if !matches!(request.transfer, Transfer::Call(None)) {
                return Err(StorageError::Kind.into());
            }
            if let Some((program, key)) = request.compiled.pop() {
                self.program.install(program, key)?;
            }
            if let Some((service, reply)) = self.calls.finish_native_route(&mut self.strings) {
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
        if let Transfer::Generator(h, kind, value) = request.transfer {
            if request.construct {
                return Err(StorageError::Kind.into());
            }
            return self.resume_generator(ins, h, kind, value);
        }
        if let Transfer::Forward(next) = request.transfer
            && !request.resume_forward
        {
            if request.construct && next.new_target.is_none() {
                return Err(StorageError::Kind.into());
            }
            if let Some((program, key)) = request.compiled.pop() {
                self.program.install(program, key)?;
            }
            self.calls.redirect(next)?;
            *self.calls.effects() = Default::default();
            self.pc -= 1;
            return Ok(());
        }
        // Only a failed callback entry can roll back a suspended service.
        // Install compiled code before publishing any changes to the frame.
        let (pending, callback_route) = match request.transfer {
            Transfer::Call(call) => (call, None),
            Transfer::Forward(route) => (None, Some(route)),
            _ => return Err(StorageError::Kind.into()),
        };
        let rollback = pending.as_ref().map(|_| *before);
        let compiled = request.compiled.pop();
        let Invocation {
            prototype,
            output,
            reply,
            checking_presence,
            catch,
            phase,
            conversion,
            length,
            saved,
            cursor,
            async_body: start_body,
            ..
        } = request;
        if let Some((program, key)) = compiled {
            self.program.install(program, key)?;
        }
        let state = self.calls.effects();
        state.prototype = prototype;
        state.keys = output;
        state.value = reply;
        state.checking_presence = checking_presence;
        state.catch = catch;
        state.native_phase = phase;
        state.conversion = conversion;
        state.native_length = length;
        state.saved = saved;
        state.cursor = cursor;
        if let Some(route) = callback_route {
            if pending.is_some() || start_body || route.new_target.is_some() {
                return Err(StorageError::Kind.into());
            }
            return self.route_service_call(route, false);
        }
        if start_body {
            if code != library.async_entry {
                return Err(StorageError::Kind.into());
            }
            return self.route_service_call(
                Forward {
                    target: callee,
                    new_target: None,
                    receiver,
                    args: input,
                },
                true,
            );
        }
        if let Some(invoke) = pending {
            if let Some(value) = self.scalar_service_reply(&invoke) {
                self.complete_call(ins.op, ins.a, true, true, value);
                self.queue_service_step(ins, code);
                return Ok(());
            }
            if let Err(e) = self.callback(ins, invoke) {
                if catch != objects::Catch::Armed
                    || !matches!(e, Failure::Thrown(_) | Failure::Uncaught)
                {
                    *self.calls.effects() = rollback.expect("pending callback snapshot");
                }
                return Err(e);
            }
        } else {
            self.pc -= 1;
            self.queue_service_step(ins, code);
        }
        Ok(())
    }

    // Only a suspended direct call keeps its instruction and native target.
    // A callback, route change or GC must go through normal dispatch.
    fn queue_service_step(&mut self, ins: Decoded, code: NonZeroU16) {
        if !cfg!(feature = "disable-service-reentry")
            && self.native_steps != 0
            && ins.op == Op::Call
            && self.calls.forwarded().is_none()
            && !self.calls.in_callback()
            && !self.strings.collection_due()
        {
            self.next_service = Some(code);
        }
    }

    // Only attempt a read-only guest body. The next service step still
    // consumes its own instruction, including when this exhausts the loan.
    #[inline(never)]
    fn scalar_service_reply(&mut self, invoke: &objects::Invoke) -> Option<Slot> {
        use objects::Argument;
        if self.native_steps == 0
            || !matches!(
                invoke.argument,
                Argument::Pair(..) | Argument::Visit(..) | Argument::Fold(_)
            )
            || self.strings.has_proxies()
        {
            return None;
        }
        let (pc, parameters, environment) = self.calls.scalar_callback_body(
            &self.strings,
            &self.program,
            invoke.method,
            core::mem::size_of_val(self.frame.slots()),
        )?;
        let mut slots = [Value::Undefined; 16];
        slots[0] = Value::Object(invoke.method);
        slots[1] = invoke.argument.receiver();
        let args = invoke.argument.values();
        let count = parameters.min(args.len());
        slots[2..2 + count].copy_from_slice(&args[..count]);
        let (value, spent) = Self::scalar_body(
            &self.program,
            &self.strings,
            pc,
            environment,
            &mut slots,
            u64::from(self.native_steps),
            None,
        )?;
        self.native_steps -= spent as u16;
        Some(value)
    }

    fn redirect_global(&mut self, ins: Decoded) -> Result<(), Failure> {
        let op = match ins.op {
            Op::LoadGlobal => Op::LoadName,
            Op::ProbeGlobal => Op::ProbeName,
            Op::MissingGlobal => Op::MissingName,
            Op::StoreGlobal => Op::StoreLoose,
            Op::StrictStoreGlobal => Op::StoreName,
            _ => return Err(StorageError::Kind.into()),
        };
        self.script_name(Decoded { op, ..ins })
    }
    pub(super) fn global_binding(&mut self, ins: Decoded) -> Result<(), Failure> {
        // A later Script may shadow a configurable intrinsic even when
        // the referring function was compiled before the declaration.
        if let Some(names) = self.calls.names
            && let Some(binding) = self.strings.own(
                names,
                self.program.text(ins.bc()).ok_or(StorageError::Kind)?,
            )?
            && !binding.attributes.enumerable
        {
            return self.redirect_global(ins);
        }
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
                            let h = self.strings.global_object()?;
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
            if matches!(
                self.strings.member(h, name)?,
                Some(Data {
                    value: ruvex_heap::Member::Accessor(_),
                    ..
                })
            ) {
                return self.redirect_global(ins);
            }
            let own = self.strings.own(h, name)?;
            if own.is_some() && matches!(ins.op, Op::StoreGlobal | Op::StrictStoreGlobal) {
                return self.redirect_global(ins);
            }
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
        } else if !d.attributes.writable
            || self
                .calls
                .global
                .map(|h| self.strings.global_bindings_restricted(h, true))
                .transpose()?
                .unwrap_or(false)
        {
            if ins.op == Op::StrictStoreGlobal {
                return Err(Failure::Thrown(Exception::TypeError));
            }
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
pub(super) struct ServiceState {
    pub(super) read_key: Vec<u16>,
    data: Option<alloc::boxed::Box<dyn core::any::Any + Send + Sync>>,
    metered_hits: bool,
}

impl ServiceState {
    fn get<S: Default + Send + Sync + 'static>(&mut self) -> Result<&mut S, StorageError> {
        if self.data.is_none() {
            // Stable Rust has fallible Vec allocation. A one-element array
            // preserves alignment and lets the erased allocation own its drop.
            let mut one = Vec::new();
            one.try_reserve_exact(1)?;
            one.push(S::default());
            let value: alloc::boxed::Box<[S; 1]> = one
                .into_boxed_slice()
                .try_into()
                .map_err(|_| StorageError::Kind)?;
            self.data = Some(value);
        }
        self.data
            .as_deref_mut()
            .and_then(|v| v.downcast_mut::<[S; 1]>())
            .map(|v| &mut v[0])
            .ok_or(StorageError::Kind)
    }
}

#[cfg(test)]
mod transfer_tests {
    use super::*;

    #[test]
    fn transfers_share_storage_and_preserve_conflicts() {
        assert!(
            size_of::<Transfer>()
                < size_of::<Option<objects::Invoke>>()
                    + size_of::<Option<Forward>>()
                    + size_of::<Option<(Handle, Resume, Slot)>>()
        );
        let mut heap = Heap::new(4096);
        let method = heap.object().unwrap();
        let invoke = objects::Invoke {
            method,
            argument: objects::Argument::Get(Value::Null),
        };
        let mut step = Transfer::Call(None);
        *step.callback() = Some(invoke);
        assert!(step.has_callback());
        step.schedule(Transfer::Generator(method, Resume::Next, Value::Null));
        assert!(matches!(step, Transfer::Conflict(_)));

        let mut step = Transfer::Call(None);
        step.schedule(Transfer::Generator(method, Resume::Return, Value::Null));
        assert!(matches!(step, Transfer::Generator(_, Resume::Return, _)));
        *step.callback() = Some(invoke);
        assert!(matches!(step, Transfer::Conflict(_)));
    }
}
