//! Register activations are separate from the native call chain. The caller
//! keeps its original input map until a successful return commits the output.
use super::*;
use alloc::vec::Vec;
use ruvex_bytecode::Decoded;
use ruvex_heap::{Attributes, CallTarget, Callable, Data};
mod bound;
mod generator;
mod nested;
pub(crate) use generator::create_generator;
mod heritage;
use heritage::Construction;
pub(crate) use heritage::is_constructor;
mod forward;
pub(crate) use forward::{ArgumentList, Arguments, Forward};
mod tail;
use tail::Inputs;
const MAX_CALLERS: usize = 1024;

#[derive(Clone, Copy)]
struct Context {
    realm: Option<Handle>,
    receiver: Slot,
    new_target: Option<Handle>,
    environment: Option<Handle>,
    function: u16,
    // Nested routed callbacks at this activation, bounded by MAX_CALLERS.
    pending_callbacks: u16,
    effects: objects::PropertyState,
    building: Option<(Handle, u32)>,
}
struct Caller {
    window: Window,
    transferred: Option<Inputs>,
    constructed: Construction,
    context: Context,
    call_pc: usize,
    destination: u8,
    operation: Op,
    resume_value: bool,
    service: bool,
}
struct Continuation {
    call_pc: usize,
    constructed: Construction,
    destination: u8,
    operation: Op,
    resume_value: bool,
    service: bool,
}

impl Caller {
    fn bytes(&self) -> usize {
        self.window.payload_bytes() + self.transferred.as_ref().map_or(0, Inputs::bytes)
    }
}
pub(super) struct Calls {
    parents: Vec<Caller>,
    catch_depth_limit: bool,
    actuals: tail::Actuals,
    spare: window::Spare,
    routes: Vec<(usize, Forward)>,
    interrupted: Vec<bound::Interrupted>,
    active: Context,
    pub(super) global: Option<Handle>,
    pub(super) names: Option<Handle>,
    pub(super) thrown: Option<Slot>,
    limit: usize,
    saved: usize,
    roots: Vec<Handle>,
    scratch_cap: Option<usize>,
    generators: Vec<generator::Running>,
}
impl Calls {
    pub(super) fn set_spares(&mut self, bytes: usize) -> Result<(), StorageError> {
        self.spare = window::Spare::bounded(bytes >> 1)?;
        self.scratch_cap = (bytes != 0).then_some(bytes >> 2);
        self.trim_scratch(bytes >> 2);
        Ok(())
    }
    fn trim_scratch(&mut self, cap: usize) {
        self.roots.clear();
        if self.roots.capacity() * size_of::<Handle>() > cap {
            self.roots = Vec::new();
        }
        self.actuals.trim_idle(cap);
    }
    pub(super) fn flush_spares(&mut self) {
        self.spare.flush();
        self.trim_scratch(0);
    }
    pub(super) fn release_temporaries(&mut self) {
        if let Some(cap) = self.scratch_cap {
            self.trim_scratch(cap);
        }
    }
    /// Find an effect-free callback candidate. Every executed word is
    /// checked again by scalar_body before its result can be committed.
    pub(super) fn scalar_callback_body(
        &self,
        heap: &Heap,
        program: &crate::Code<'_>,
        method: Handle,
        frame: usize,
    ) -> Option<(usize, usize, Option<Handle>)> {
        if cfg!(feature = "disable-callback-body")
            || self.in_callback()
            || self.forwarded().is_some()
            || self.depth() >= MAX_CALLERS
            || heap.collection_due()
            || heap.has_realms()
        {
            return None;
        }
        let CallTarget::Guest(function) = heap.call_target(method).ok()? else {
            return None;
        };
        let body = &program.functions()[usize::from(function.index)];
        let width = usize::from(body.slots);
        if body.cells != 0
            || body.generator
            || body.asynchronous
            || body.derived
            || body.class_constructor
            || width > 16
            || program.observes_arguments(function.index)
            || (function.environment.is_some() && program.writes_cell(function.index))
            || width * size_of::<Slot>()
                > self.limit.checked_sub(self.bytes().checked_add(frame)?)?
        {
            return None;
        }
        let environment = self.scalar_environment(heap, function.environment)?;
        Some((
            body.start as usize,
            usize::from(body.parameters).min(4),
            environment,
        ))
    }

    // A miss must enter normally to preserve allocation and collection boundaries.
    fn scalar_environment(&self, heap: &Heap, parent: Option<Handle>) -> Option<Option<Handle>> {
        match parent {
            None => Some(None),
            Some(outer) => heap
                .cached_call_environment(self.active.environment, outer)
                .ok()?
                .map(Some),
        }
    }

    pub(super) fn eval_environment(&self) -> Option<Handle> {
        self.active.environment
    }
    #[inline]
    pub fn new(cells: u16, heap: &mut Heap, limit: usize) -> Result<Self, StorageError> {
        let environment = if cells == 0 {
            None
        } else {
            Some(heap.environment(None, cells)?)
        };
        Ok(Self {
            parents: Vec::new(),
            catch_depth_limit: false,
            actuals: tail::Actuals::default(),
            spare: window::Spare::default(),
            routes: Vec::new(),
            interrupted: Vec::new(),
            active: Context {
                realm: None,
                receiver: Value::Undefined,
                new_target: None,
                environment,
                function: 0,
                building: None,
                pending_callbacks: 0,
                effects: Default::default(),
            },
            global: None,
            names: None,
            thrown: None,
            limit,
            saved: 0,
            roots: Vec::new(),
            scratch_cap: None,
            generators: Vec::new(),
        })
    }
    pub(super) fn restart(&mut self, cells: u16, heap: &mut Heap) -> Result<(), StorageError> {
        if !self.parents.is_empty()
            || !self.actuals.is_empty()
            || !self.routes.is_empty()
            || !self.interrupted.is_empty()
            || !self.generators.is_empty()
            || self.saved != 0
            || self.active.pending_callbacks != 0
        {
            return Err(StorageError::Kind);
        }
        let environment = if cells == 0 {
            None
        } else {
            Some(heap.environment(None, cells)?)
        };
        self.active = Context {
            realm: self.active.realm,
            receiver: Value::Undefined,
            new_target: None,
            environment,
            function: 0,
            building: None,
            pending_callbacks: 0,
            effects: Default::default(),
        };
        self.thrown = None;
        self.roots.clear();
        Ok(())
    }

    /// Inspect only live suspended operations. An abandoned sequence can
    /// remain in the heap until tracing without suppressing later calls.
    pub(super) fn building_text(&self, heap: &Heap, owner: Handle) -> bool {
        self.parents
            .iter()
            .filter_map(|p| p.context.effects.keys)
            .chain(self.interrupted.iter().filter_map(|c| c.effects.keys))
            .any(|h| {
                heap.sequence_position(h)
                    .is_some_and(|(base, _)| base == owner)
            })
    }

    pub(super) fn current_effects(&self) -> &objects::PropertyState {
        &self.active.effects
    }
    pub fn effects(&mut self) -> &mut objects::PropertyState {
        &mut self.active.effects
    }
    fn check_depth(&self) -> Result<(), Failure> {
        if self.depth() < MAX_CALLERS {
            Ok(())
        } else if self.catch_depth_limit {
            Err(Failure::Thrown(Exception::RangeError))
        } else {
            Err(StorageError::Limit.into())
        }
    }
    pub fn depth(&self) -> usize {
        self.parents.len()
    }
    pub fn bytes(&self) -> usize {
        self.saved
    }
    pub fn collect(
        &mut self,
        p: &crate::Code<'_>,
        pc: usize,
        slots: &mut [Slot],
        heap: &mut Heap,
    ) -> Result<HeapStats, StorageError> {
        self.collect_pending(p, pc, slots, heap, None)
    }
    fn collect_pending(
        &mut self,
        p: &crate::Code<'_>,
        pc: usize,
        slots: &mut [Slot],
        heap: &mut Heap,
        invoke: Option<&objects::Invoke>,
    ) -> Result<HeapStats, StorageError> {
        // The stack-only collector can see registers but no other roots.
        // Keep its eligibility in sync with the full trace below.
        if !cfg!(feature = "disable-frame-collection")
            && invoke.is_none()
            && self.parents.is_empty()
            && self.generators.is_empty()
            && self.interrupted.is_empty()
            && self.active.new_target.is_none()
            && managed_root(&self.active.receiver).is_none()
            && self.routes.is_empty()
            && self.global.is_none()
            && self.names.is_none()
            && self.thrown.is_none()
            && self.active.environment.is_none()
            && self.active.effects.prototype.is_none()
            && self.active.effects.keys.is_none()
            && self.active.effects.value.is_none()
            && self.active.effects.saved.is_none()
            && self.active.building.is_none()
        {
            return collect_frame(p, pc, slots, heap);
        }
        self.roots.clear();
        let count = self.saved / size_of::<Slot>()
            + slots.len()
            + 10 * (self.parents.len() + 1)
            + 3
            + self.generators.len()
            + 4 * self.routes.len()
            + 4 * self.interrupted.len()
            + 6;
        self.roots
            .try_reserve(count)
            .map_err(|_| StorageError::Allocation)?;
        if let Some(i) = invoke {
            self.roots.push(i.method);
            self.roots.extend(managed_root(&i.argument.receiver()));
            self.roots
                .extend(i.argument.values().iter().filter_map(managed_root));
        }
        self.roots.extend(self.generators.iter().map(|g| g.handle));
        for s in &self.interrupted {
            s.trace(&mut self.roots);
        }
        for (_, route) in &self.routes {
            route.trace(&mut self.roots);
        }
        self.roots.extend(self.global);
        self.roots.extend(self.names);
        self.roots
            .extend(self.thrown.as_ref().and_then(managed_root));
        self.actuals.trace(&mut self.roots);
        for parent in &self.parents {
            self.roots.extend(parent.constructed.root());
            if let Some(input) = &parent.transferred {
                input.trace(&mut self.roots);
            }
        }
        let mut trace = |ctx: Context, pc: usize, slots: &mut [Slot]| {
            self.roots.extend(ctx.environment);
            self.roots.extend(ctx.new_target);
            self.roots.extend(ctx.effects.keys);
            self.roots.extend(ctx.effects.prototype);
            self.roots
                .extend(ctx.effects.saved.as_ref().and_then(managed_root));
            self.roots.extend(ctx.building.map(|(h, _)| h));
            self.roots
                .extend(ctx.effects.value.as_ref().and_then(managed_root));
            self.roots.extend(managed_root(&ctx.receiver));
            let mask = p.live_in(pc).expect("verified continuation");
            for (i, slot) in slots.iter_mut().enumerate() {
                if mask.contains(i) {
                    self.roots.extend(managed_root(slot));
                } else {
                    *slot = Value::Undefined;
                }
            }
        };
        for parent in &mut self.parents {
            trace(parent.context, parent.call_pc, parent.window.slots());
        }
        trace(self.active, pc, slots);
        let result = heap.collect(&self.roots);
        self.release_temporaries();
        result
    }
}
impl Task<'_> {
    fn construct_receiver(
        &mut self,
        ins: Decoded,
        handle: Handle,
        constructible: bool,
    ) -> Result<Option<Handle>, Failure> {
        if !constructible {
            return Err(Failure::Thrown(Exception::TypeError));
        }
        // A bound new target can inherit a prototype getter. Do not
        // perform this lookup on entry to a derived constructor.
        let key = b"prototype".map(u16::from);
        let parent = if let Some(reply) = self.calls.effects().value {
            reply
        } else if self.strings.is_proxy(handle)? {
            let library = self
                .library
                .ok_or(Failure::Unsupported(Feature::ObjectPrototype))?;
            let method = (library.reflect)(&mut self.strings, Op::Get)?;
            let mut name = self.strings.buffer(key.len())?;
            name.extend(key);
            let property = Value::String(Key::Dynamic(self.strings.insert(name)?));
            let object = Value::Object(handle);
            self.callback(
                ins,
                objects::Invoke {
                    method,
                    argument: objects::Argument::Visit(
                        Value::Undefined,
                        [object, property, object],
                    ),
                },
            )?;
            return Ok(None);
        } else if let Some(Data {
            value: ruvex_heap::Member::Value(v),
            ..
        }) = self.strings.member(handle, &key)?
        {
            v
        } else {
            match objects::lookup(
                &mut self.strings,
                self.library,
                self.calls.names,
                self.calls.global,
                handle,
                &key,
            )? {
                objects::Found::Data(_, d) => d.value,
                objects::Found::Accessor {
                    get: Some(method), ..
                } => {
                    self.callback(
                        ins,
                        objects::Invoke {
                            method,
                            argument: objects::Argument::Get(Value::Object(handle)),
                        },
                    )?;
                    return Ok(None);
                }
                objects::Found::Restricted => return Err(Failure::Thrown(Exception::TypeError)),
                _ => Value::Undefined,
            }
        };
        // A primitive prototype requires GetFunctionRealm, which can
        // observe a revocation performed by the prototype getter.
        let parent = if !matches!(parent, Value::Object(_))
            && (self.strings.has_proxies() || self.strings.has_realms())
        {
            let target = function_target(&self.strings, handle)?;
            self.strings
                .realm_of(target)?
                .map_or(parent, |realm| Value::Object(realm.object))
        } else {
            parent
        };
        let obj = self.strings.object()?;
        if let Value::Object(parent) = parent {
            self.strings
                .set_prototype(obj, ruvex_heap::Prototype::Link(parent))?;
        }
        Ok(Some(obj))
    }
    /// Expose the suspended caller count ceiling as a guest RangeError.
    /// Register, heap and native callback storage limits remain hard failures.
    /// Off by default. The setting is retained across restarts.
    pub fn set_catchable_call_depth(&mut self, enabled: bool) {
        self.calls.catch_depth_limit = enabled;
    }

    fn class_call_error(&mut self, handle: Handle) -> Failure {
        let kind = Exception::TypeError;
        if !self.strings.has_realms() {
            return Failure::Thrown(kind);
        }
        let Ok(previous) = self.strings.enter_realm_of(handle) else {
            return Failure::Storage(StorageError::Kind);
        };
        let value = self.materialize(kind);
        if let Err(e) = self.strings.enter_realm_of(previous) {
            return e.into();
        }
        match value {
            Ok(v) => {
                self.calls.thrown = Some(v);
                Failure::Uncaught
            }
            Err(e) => e,
        }
    }

    fn activate_guest(&mut self, target: Option<Handle>) -> Result<(), Failure> {
        if self.strings.has_realms() {
            self.calls.active.realm = self.strings.activate_script(
                target,
                &mut self.calls.global,
                &mut self.calls.names,
            )?;
        }
        Ok(())
    }
    pub(super) fn crosses_realm(&self) -> bool {
        self.strings.has_realms()
            && self
                .calls
                .parents
                .last()
                .is_some_and(|p| p.context.realm != self.calls.active.realm)
    }
    /// Attempt a short guest invocation in a private register window.
    /// The call itself is already charged. Commit only at Return so partial
    /// fuel or an effect resumes through the usual visible activation.
    #[inline(never)]
    // REVIEW: short calls can regress without a scalar commit. Separate failed
    // probes from code layout before changing the direct or recursive paths.
    pub(super) fn scalar_call(&mut self, ins: Decoded, budget: &mut u64) -> Option<()> {
        #[cfg(feature = "dispatch-profile")]
        if self.script >= self.profile_from {
            self.call_counts[0] = self.call_counts[0].saturating_add(1);
        }
        const WIDTH: usize = 16;
        if *budget == 0
            || self.strings.collection_due()
            || self.strings.has_realms()
            || self.calls.in_callback()
            || self.calls.forwarded().is_some()
            || self.calls.depth() >= MAX_CALLERS
        {
            return None;
        }
        let at = usize::from(ins.b);
        let Value::Object(handle) = self.frame.slots()[at] else {
            return None;
        };
        let CallTarget::Guest(function) = self.strings.call_target(handle).ok()? else {
            return None;
        };
        let body = &self.program.functions()[usize::from(function.index)];
        let width = usize::from(body.slots);
        if body.cells != 0
            || body.generator
            || body.asynchronous
            || body.derived
            || body.class_constructor
            || width > WIDTH
            || width * size_of::<Slot>() > self.calls.limit.checked_sub(self.frame_bytes())?
            || (function.environment.is_some()
                && self.program.has_nonterminal_write(function.index))
            || self.program.tail_call(self.pc - 1)
        {
            return None;
        }
        let environment = self
            .calls
            .scalar_environment(&self.strings, function.environment)?;
        let count = usize::from(ins.c.min(body.parameters)) + 2;
        let start = body.start as usize;
        let inputs = &self.frame.slots()[at..at + count];
        // A direct return or a single pure operation can read the caller's
        // argument window in place. Exclude extra arguments and never read
        // a missing parameter from a neighboring live register.
        if !cfg!(feature = "disable-direct-results") && self.program.direct_result(function.index) {
            let first = self.program.at(start)?;
            let direct = if first.op == Op::Return {
                Some((
                    inputs
                        .get(usize::from(first.a))
                        .copied()
                        .unwrap_or(Value::Undefined),
                    1,
                ))
            } else if *budget >= 2 && usize::from(first.b.max(first.c)) < count {
                scalar::evaluate(first, inputs, &self.program, &self.strings).map(|v| (v, 2))
            } else {
                None
            };
            if let Some((value, spent)) = direct {
                self.frame.slots()[usize::from(ins.a)] = value;
                self.previous = None;
                *budget -= spent;
                #[cfg(feature = "dispatch-profile")]
                if self.script >= self.profile_from {
                    self.call_counts[2] = self.call_counts[2].saturating_add(1);
                }
                return Some(());
            }
        }
        #[cfg(feature = "dispatch-profile")]
        if self.script >= self.profile_from {
            self.call_counts[1] = self.call_counts[1].saturating_add(1);
        }
        let mut registers = [Value::Undefined; WIDTH];
        registers.get_mut(..count)?.copy_from_slice(inputs);
        let mut pending = None;
        let (value, spent) = Self::scalar_body(
            &self.program,
            &self.strings,
            body.start as usize,
            environment,
            &mut registers,
            *budget,
            Some(&mut pending),
        )
        .or_else(|| {
            if cfg!(feature = "disable-nested-calls") {
                None
            } else {
                #[cfg(feature = "dispatch-profile")]
                if self.script >= self.profile_from {
                    self.call_counts[4] = self.call_counts[4].saturating_add(1);
                }
                self.nested_scalar(ins, handle, environment, function.index, *budget)
            }
        })?;
        // All guards must precede the only guest mutation. On rejection
        // ordinary entry still sees the original caller and bindings.
        if let Some(store) = pending {
            let saved = registers[usize::from(store.a)];
            if !self
                .strings
                .set_cell(environment?, store.b, store.c, saved, false)
                .ok()?
            {
                return None;
            }
        }
        self.frame.slots()[usize::from(ins.a)] = value;
        self.previous = None;
        *budget -= spent;
        #[cfg(feature = "dispatch-profile")]
        if self.script >= self.profile_from {
            self.call_counts[3] = self.call_counts[3].saturating_add(1);
        }
        Some(())
    }

    // Read the live descriptor, never a cached function. No conversion,
    // proxy trap, or inherited lookup is eligible for this shortcut.
    #[inline(never)]
    pub(super) fn direct_getter(
        &mut self,
        ins: Decoded,
        receiver: Handle,
        budget: &mut u64,
    ) -> Result<bool, Failure> {
        if self.calls.global == Some(receiver)
            || self.calls.current_effects().converting_key
            || self.calls.current_effects().value.is_some()
            || self.calls.forwarded().is_some()
            || self.strings.has_realms()
            || !self.strings.has_getters(receiver)?
            || !self.strings.plain_record(receiver)?
        {
            return Ok(false);
        }
        let key = self
            .program
            .text(self.program.literal(self.pc - 1, ins.c))
            .expect("verified key");
        let Some(ruvex_heap::Data {
            value: ruvex_heap::Member::Accessor(pair),
            ..
        }) = self.strings.member(receiver, key)?
        else {
            return Ok(false);
        };
        let Some(method) = pair.get() else {
            return Ok(false);
        };
        if let Some(result) = self.scalar_getter(method, receiver, budget) {
            self.complete_call(ins.op, ins.a, false, false, result);
        } else {
            // No effect was committed. Enter exactly once with the already
            // resolved getter and the original receiver.
            self.callback(
                ins,
                objects::Invoke {
                    method,
                    argument: objects::Argument::Get(Value::Object(receiver)),
                },
            )?;
        }
        Ok(true)
    }

    // A getter on an object has an unboxed receiver in both strict and
    // sloppy code. Do not publish speculative registers before Return.
    #[inline(never)]
    pub(super) fn scalar_getter(
        &mut self,
        method: Handle,
        receiver: Handle,
        budget: &mut u64,
    ) -> Option<Slot> {
        if *budget == 0
            || self.calls.global == Some(receiver)
            || !self.strings.plain_record(receiver).ok()?
        {
            return None;
        }
        let (start, _, environment) = self.calls.scalar_callback_body(
            &self.strings,
            &self.program,
            method,
            self.frame.payload_bytes(),
        )?;
        let mut registers = [Value::Undefined; 16];
        registers[0] = Value::Object(method);
        registers[1] = Value::Object(receiver);
        let mut pending = None;
        let (value, spent) = Self::scalar_registers::<true>(
            &self.program,
            &self.strings,
            start,
            environment,
            &mut registers,
            *budget,
            Some(&mut pending),
        )?;
        // No continuation can fail after this single observable store.
        if let Some(store) = pending {
            let (
                Value::Object(h),
                Value::String(ruvex_heap::PayloadKind::Literal(k)),
                Value::Number(n),
            ) = (
                registers[usize::from(store.a)],
                ruvex_heap::payloads(registers[usize::from(store.b)]),
                registers[usize::from(store.c)],
            )
            else {
                return None;
            };
            if h != receiver {
                return None;
            }
            *self
                .strings
                .writable_number(h, self.program.text(k)?, self.hints.at(k))? = n;
        }
        *budget -= spent;
        Some(value)
    }

    #[inline(always)]
    pub(super) fn scalar_body(
        program: &crate::Code<'_>,
        heap: &Heap,
        start: usize,
        environment: Option<Handle>,
        registers: &mut [Slot],
        budget: u64,
        pending: Option<&mut Option<Decoded>>,
    ) -> Option<(Slot, u64)> {
        Self::scalar_registers::<false>(
            program,
            heap,
            start,
            environment,
            registers,
            budget,
            pending,
        )
    }

    #[inline(always)]
    fn scalar_registers<const GETTER: bool>(
        program: &crate::Code<'_>,
        heap: &Heap,
        start: usize,
        environment: Option<Handle>,
        registers: &mut [Slot],
        budget: u64,
        pending: Option<&mut Option<Decoded>>,
    ) -> Option<(Slot, u64)> {
        let receiver = if GETTER {
            registers[1]
        } else {
            Value::Undefined
        };
        let mut pc = start;
        for offset in 0..budget.min(32) {
            let word = program.at(pc)?;
            pc += 1;
            let dst = usize::from(word.a);
            // Follow pure forward control flow without charging skipped words.
            // A back edge or coercion returns to the ordinary activation.
            if matches!(word.op, Op::IfTrue | Op::IfFalse | Op::Jump) {
                let taken = if word.op == Op::Jump {
                    true
                } else {
                    let Value::Boolean(flag) = registers[dst] else {
                        return None;
                    };
                    flag == (word.op == Op::IfTrue)
                };
                if taken {
                    pc = pc.checked_add(usize::try_from(word.displacement()).ok()?)?;
                }
                continue;
            }
            if word.op == Op::Return {
                return Some((registers[dst], offset + 1));
            }
            // Only a terminal store can be deferred until the caller
            // has verified all source operands and the destination.
            if pending.is_some()
                && if GETTER {
                    matches!(word.op, Op::Set | Op::StrictSet)
                } else {
                    word.op == Op::StoreCell
                }
            {
                let spent = offset + 2;
                if spent > budget.min(32) {
                    return None;
                }
                let ret = program.at(pc)?;
                if ret.op != Op::Return {
                    return None;
                }
                *pending? = Some(word);
                return Some((registers[usize::from(ret.a)], spent));
            }
            let value = if GETTER && word.op == Op::Receiver {
                receiver
            } else if GETTER && matches!(word.op, Op::GetLiteral | Op::Get) {
                let Value::Object(h) = registers[usize::from(word.b)] else {
                    return None;
                };
                if !matches!(receiver,Value::Object(r) if r==h) {
                    return None;
                }
                let id = if word.op == Op::GetLiteral {
                    program.literal(pc - 1, word.c)
                } else {
                    let Value::String(ruvex_heap::PayloadKind::Literal(id)) =
                        ruvex_heap::payloads(registers[usize::from(word.c)])
                    else {
                        return None;
                    };
                    id
                };
                heap.ordinary_data(h, program.text(id)?).ok()??
            } else if word.op == Op::LoadCell {
                heap.cell(environment?, word.b, word.c).ok()??
            } else {
                scalar::evaluate(word, registers, program, heap)?
            };
            registers[dst] = value;
        }
        None
    }

    fn enter(&mut self, ins: Decoded, callback: Option<&objects::Invoke>) -> Result<(), Failure> {
        if let Some(request) = callback
            && matches!(request.argument, objects::Argument::Construct(..))
        {
            return self.route_callback(ins, request);
        }
        if callback.is_none()
            && let Some(route) = self.calls.forwarded()
        {
            return self.enter_forwarded(ins, route);
        }
        let at = usize::from(ins.b);
        let handle = match callback {
            Some(request) => request.method,
            None => match self.frame.slots()[at] {
                Value::Object(h) => h,
                _ => return Err(Failure::Thrown(Exception::TypeError)),
            },
        };
        let function = match self.strings.call_target(handle)? {
            CallTarget::Guest(f)
                if self.program.functions()[usize::from(f.index)].asynchronous
                    && !self.program.functions()[usize::from(f.index)].generator =>
            {
                if let Some(r) = callback {
                    return self.route_callback(ins, r);
                }
                return self.async_entry(ins);
            }
            CallTarget::Guest(f) => f,
            CallTarget::Bound(record) => {
                if let Some(request) = callback {
                    return self.route_callback(ins, request);
                }
                let args = self.direct_arguments(ins)?;
                return self.bind_step(ins, record, args);
            }
            CallTarget::Absent => return Err(Failure::Thrown(Exception::TypeError)),
            CallTarget::Native(code) => {
                let Some(request) = callback else {
                    // A first direct call can borrow its numeric operand without
                    // constructing a resumable Invocation or entering another realm.
                    if !cfg!(feature = "disable-unary-dispatch")
                        && ins.op == Op::Call
                        && ins.c == 1
                        && self.calls.forwarded().is_none()
                        && !self.calls.in_callback()
                        && !self.strings.has_realms()
                        && self.calls.current_effects().native_phase == 0
                        && self.calls.current_effects().saved.is_none()
                        && let Value::Number(x) = self.frame.slots()[usize::from(ins.b) + 2]
                        && let Some(lib) = self.library
                        && let Some(value) = (lib.unary_number)(
                            code,
                            x,
                            match self.frame.slots()[usize::from(ins.b) + 1] {
                                Value::String(key) => {
                                    Some(text::string(key, &self.program, &self.strings))
                                }
                                _ => None,
                            },
                        )
                    {
                        self.calls.finish_route();
                        self.frame.slots()[usize::from(ins.a)] = value;
                        return Ok(());
                    }
                    return self.service(ins, code);
                };
                let library = self
                    .library
                    .ok_or(Failure::Unsupported(Feature::ObjectPrototype))?;
                if cfg!(feature = "disable-immediate-callback")
                    || !(library.synchronous)(code)
                    || matches!(request.argument.receiver(),Value::Object(h) if self.strings.is_proxy(h)?)
                {
                    return self.route_callback(ins, request);
                }
                let value = self.immediate(code, request)?;
                let service = ins.op == Op::Return
                    || self.calls.active.effects.converting_key
                    || self.calls.in_callback()
                    || matches!(
                        ins.op,
                        Op::Call
                            | Op::CallList
                            | Op::Construct
                            | Op::ConstructList
                            | Op::SuperCall
                            | Op::SuperList
                    );
                self.complete_call(
                    ins.op,
                    ins.a,
                    service,
                    request.argument.returns_value()
                        && (service
                            || !matches!(
                                ins.op,
                                Op::Get
                                    | Op::PrivateGet
                                    | Op::GetSuper
                                    | Op::GetIndex
                                    | Op::GetLiteral
                            )),
                    value,
                );
                return Ok(());
            }
        };
        let mut function = function;
        let mut body = self.program.functions()[usize::from(function.index)];
        if body.class_constructor
            && (callback.is_some()
                || !matches!(
                    ins.op,
                    Op::Construct | Op::ConstructList | Op::SuperCall | Op::SuperList
                ))
        {
            return Err(self.class_call_error(handle));
        }
        // An implicit constructor with a direct base can share the caller's
        // actuals. Keep the original handle for new.target and allocation.
        let mut callee = handle;
        if !cfg!(feature = "disable-base-forwarding")
            && body.derived
            && body.parameters == 0
            && let Some((parent, base)) = self.direct_base(handle, &body)?
        {
            function = base;
            callee = parent;
            body = self.program.functions()[usize::from(base.index)];
        }
        if callback.is_none() && self.program.tail_call(self.pc - 1) {
            return self.transfer(ins, function, &body);
        }
        // A direct call takes a contiguous register slice and has no
        // construction state or pending service result. Specialize the
        // shared frame setup only after all target and tail checks.
        if !cfg!(feature = "disable-call-frame") && ins.op == Op::Call && callback.is_none() {
            return self.push_guest::<true>(ins, None, handle, callee, function, &body);
        }
        self.push_guest::<false>(ins, callback, handle, callee, function, &body)
    }

    fn push_guest<const DIRECT: bool>(
        &mut self,
        ins: Decoded,
        callback: Option<&objects::Invoke>,
        handle: Handle,
        callee: Handle,
        function: Callable,
        body: &ruvex_bytecode::Function,
    ) -> Result<(), Failure> {
        let at = usize::from(ins.b);
        debug_assert!(!DIRECT || (ins.op == Op::Call && callback.is_none()));
        let callback = if DIRECT { None } else { callback };
        self.calls.check_depth()?;
        let mut bytes = self.frame_bytes();
        // A service callback observes its own argument, never the outer
        // built-in's register range. Getter callbacks have no actuals.
        let service = callback.is_some()
            && (ins.op == Op::Return
                || self.calls.active.effects.converting_key
                || self.calls.in_callback()
                || matches!(
                    ins.op,
                    Op::Call
                        | Op::CallList
                        | Op::Construct
                        | Op::ConstructList
                        | Op::SuperCall
                        | Op::SuperList
                ));
        let mut actuals = None;
        if let Some(request) = callback {
            let values = request.argument.values();
            if !values.is_empty()
                && (cfg!(feature = "disable-callback-argument-elision")
                    || self.program.observes_arguments(function.index))
            {
                bytes = bytes
                    .checked_add(size_of_val(values))
                    .filter(|n| *n <= self.calls.limit)
                    .ok_or(StorageError::Limit)?;
                self.calls.actuals.check(values)?;
                self.calls.actuals.reserve(None, values.len())?;
                actuals = Some(Inputs::Direct(values.len() as u32));
            }
        }
        let inputs = if DIRECT
            || callback.is_none() && matches!(ins.op, Op::Call | Op::Construct | Op::SuperCall)
        {
            let count = usize::from(ins.c.min(body.parameters)) + 2;
            &self.frame.slots()[at..at + count]
        } else {
            &[][..]
        };
        let mut next = self.calls.spare.take_with_inputs(
            body.slots.into(),
            self.calls.limit - bytes,
            inputs,
        )?;
        self.calls
            .parents
            .try_reserve(1)
            .map_err(|_| StorageError::Allocation)?;
        if let Some(invoke) = callback {
            let r = next.slots();
            r[0] = Value::Object(invoke.method);
            r[1] = invoke.argument.receiver();
            let values = invoke.argument.values();
            let count = values.len().min(usize::from(body.parameters));
            r[2..2 + count].copy_from_slice(&values[..count]);
        } else if !DIRECT && matches!(ins.op, Op::CallList | Op::ConstructList | Op::SuperList) {
            let source = self.frame.slots();
            let (h, len) = list(&self.strings, source[usize::from(ins.c)])?;
            let r = next.slots();
            r[..2].copy_from_slice(&source[at..at + 2]);
            for i in 0..len.min(u32::from(body.parameters)) {
                r[i as usize + 2] = item(&self.strings, h, i)?;
            }
        }
        let environment = if body.cells == 0 && function.environment.is_none() {
            None
        } else {
            Some(self.strings.call_environment(
                self.calls.active.environment,
                function.environment,
                body.cells,
            )?)
        };
        let (constructed, new_target) = if !DIRECT
            && callback.is_none()
            && matches!(
                ins.op,
                Op::Construct | Op::ConstructList | Op::SuperCall | Op::SuperList
            ) {
            next.slots()[0] = Value::Object(callee);
            let Some(state) = self.begin_construct(ins, handle, body, environment, next.slots())?
            else {
                return Ok(());
            };
            self.calls.effects().value = None;
            state
        } else {
            (Construction::Call, None)
        };
        let receiver = next.slots()[1];
        let window = core::mem::replace(&mut self.frame, next);
        self.calls.saved = bytes;
        if actuals.is_some() {
            self.calls
                .actuals
                .append(callback.expect("callback inputs").argument.values());
        }
        self.calls.parents.push(Caller {
            window,
            transferred: actuals,
            constructed,
            context: self.calls.active,
            call_pc: self.pc - 1,
            destination: ins.a,
            operation: ins.op,
            service,
            resume_value: callback.is_some_and(|request| {
                request.argument.returns_value()
                    && (service
                        || !matches!(
                            ins.op,
                            Op::Get | Op::PrivateGet | Op::GetSuper | Op::GetIndex | Op::GetLiteral
                        ))
            }),
        });
        self.calls.active = Context {
            realm: None,
            receiver,
            new_target,
            environment,
            function: function.index,
            building: None,
            pending_callbacks: 0,
            effects: Default::default(),
        };
        self.activate_guest(Some(handle))?;
        self.pc = body.start as usize;
        self.previous = None;
        Ok(())
    }
    // Move the suspended window back into the active frame. Only continuation metadata has to
    // survive removal of the suspended frame, including on a throw.
    #[inline]
    fn restore_caller(&mut self) -> Continuation {
        let stack = &mut self.calls.parents;
        let parent = stack.pop().expect("pending caller");
        self.calls.saved -= parent.bytes();
        self.calls.actuals.pop(parent.transferred.as_ref());
        self.calls.active = parent.context;
        let continuation = Continuation {
            call_pc: parent.call_pc,
            constructed: parent.constructed,
            destination: parent.destination,
            operation: parent.operation,
            resume_value: parent.resume_value,
            service: parent.service,
        };
        let mut finished = core::mem::replace(&mut self.frame, parent.window);
        self.calls.spare.recycle(&mut finished);
        continuation
    }

    /// Discard a failed operation rather than committing its normal result.
    /// A suspended getter, setter or library call shares the caller's site.
    pub(super) fn unwind_caller(&mut self) -> Result<(), Failure> {
        if self.calls.running_generator().is_some() {
            self.close_active_generator();
        }
        self.pc = self.restore_caller().call_pc;
        self.activate_guest(self.calls.active.realm)
    }
    /// Unwind native forwarding routes before the enclosing guest handler.
    /// The outer invocation resumes at its original, still payable call site.
    #[cold]
    pub(super) fn deliver_throw(&mut self, failure: Failure) -> bool {
        use objects::Catch;
        while self.calls.active.effects.catch != Catch::Armed {
            if !self.calls.in_callback() {
                return false;
            }
            self.calls.finish_route();
        }
        let state = &mut self.calls.active.effects;
        state.catch = match failure {
            Failure::Uncaught => {
                state.value = self.calls.thrown.take();
                Catch::Value
            }
            Failure::Thrown(kind) => Catch::Builtin(kind),
            _ => unreachable!("guest completion"),
        };
        self.previous = None;
        true
    }

    pub(super) fn abandon_operation(&mut self) {
        self.calls.abort_routes();
        self.previous = None;
        self.calls.active.effects = Default::default();
        self.calls.active.building = None;
    }

    pub(super) fn leave(&mut self, result: Slot) -> Result<(), Failure> {
        let parent = self.restore_caller();
        self.activate_guest(self.calls.active.realm)?;
        self.pc = parent.call_pc + 1;
        // A failed derived return belongs to the caller's construction site.
        let result = parent.constructed.finish(&self.strings, result)?;
        self.complete_call(
            parent.operation,
            parent.destination,
            parent.service,
            parent.resume_value,
            result,
        );
        Ok(())
    }
    pub(super) fn complete_call(
        &mut self,
        operation: Op,
        destination: u8,
        service: bool,
        resume_value: bool,
        result: Slot,
    ) {
        if service {
            self.calls.active.effects.catch = objects::Catch::Off;
            if resume_value {
                self.calls.active.effects.value = Some(result);
            }
            self.pc -= 1;
            return;
        }
        match operation {
            Op::Call
            | Op::Construct
            | Op::CallList
            | Op::ConstructList
            | Op::SuperCall
            | Op::SuperList
            | Op::Get
            | Op::GetIndex
            | Op::GetSuper
            | Op::PrivateGet
            | Op::LoadName
            | Op::ProbeName
            | Op::ShadowsScope
            | Op::CaptureLoose
            | Op::ResolveLoose
            | Op::MissingName
            | Op::LoadGlobal
            | Op::ProbeGlobal
            | Op::MissingGlobal
            | Op::GetLiteral => self.frame.slots()[usize::from(destination)] = result,
            Op::PutLoose
            | Op::StoreLoose
            | Op::StoreName
            | Op::StoreGlobal
            | Op::StrictStoreGlobal => {}
            Op::Set | Op::PrivateSet | Op::StrictSet | Op::SetSuper | Op::StrictSetSuper
                if !resume_value => {}
            _ if resume_value => {
                self.calls.active.effects.value = Some(result);
                self.pc -= 1;
            }
            _ => unreachable!("activation continuation"),
        }
        self.previous = None;
    }
    pub(super) fn callback(
        &mut self,
        ins: Decoded,
        invoke: objects::Invoke,
    ) -> Result<(), Failure> {
        let entered = self.enter(ins, Some(&invoke));
        if matches!(entered, Err(Failure::Storage(StorageError::Limit))) {
            // A getter, dynamic key or trap argument may be the only
            // remaining owner. Keep the entire request alive during retry.
            self.calls.collect_pending(
                &self.program,
                self.pc - 1,
                self.frame.slots(),
                &mut self.strings,
                Some(&invoke),
            )?;
            return self.enter(ins, Some(&invoke));
        }
        entered
    }
    pub(super) fn strict_caller(&self) -> bool {
        if self.calls.active.function == 0
            && let Some(strict) = self.script_strict
        {
            return strict;
        }
        self.program
            .functions()
            .get(usize::from(self.calls.active.function))
            .is_some_and(|f| f.strict)
    }
    fn receiver(&mut self) -> Result<Slot, Failure> {
        let ctx = &self.calls.active;
        if ctx.function != 0 {
            if self.program.functions()[usize::from(ctx.function)].strict
                || matches!(ctx.receiver, Value::Object(_))
            {
                return Ok(ctx.receiver);
            }
            if let Value::String(key) = ctx.receiver {
                if self.strings.realm().is_none() {
                    (self
                        .library
                        .ok_or(Failure::Unsupported(Feature::PrimitivePrototype))?
                        .install)(&mut self.strings)?;
                }
                let boxed = services::box_string(&mut self.strings, &self.program, key)?;
                self.calls.active.receiver = boxed;
                return Ok(boxed);
            }
            if let Some(scalar) = ruvex_heap::Scalar::from_value(ctx.receiver) {
                let library = self
                    .library
                    .ok_or(Failure::Unsupported(Feature::PrimitivePrototype))?;
                let proto = (library.scalar_prototype)(&mut self.strings, scalar)?;
                let boxed = Value::Object(self.strings.scalar_object(scalar, proto)?);
                self.calls.active.receiver = boxed;
                return Ok(boxed);
            }
            if !matches!(ctx.receiver, Value::Null | Value::Undefined) {
                return Err(Failure::Unsupported(Feature::PrimitivePrototype));
            }
        }
        if self.calls.global.is_none() {
            self.calls.global = Some(self.strings.global_object()?);
        }
        Ok(Value::Object(self.calls.global.expect("created global")))
    }
    // The paid caller instruction roots the original input window. This also
    // preserves surplus actuals and explicit undefined through default evaluation.
    fn arguments(&mut self, dest: usize, rest: Option<u8>) -> Result<(), Failure> {
        let parent = self.calls.parents.last_mut().ok_or(StorageError::Kind)?;
        let call = self.program.at(parent.call_pc).ok_or(StorageError::Kind)?;
        let (base, count, input) = match &parent.transferred {
            Some(Inputs::Direct(count)) => (0, *count, None),
            Some(Inputs::Snapshot(_, first, count)) => (*first as usize, *count, None),
            Some(Inputs::List(h, first)) => {
                let (_, len) = list(&self.strings, Value::Object(*h))?;
                (
                    *first as usize,
                    len.checked_sub(*first).ok_or(StorageError::Kind)?,
                    Some(*h),
                )
            }
            None if parent.resume_value => (0, 0, None),
            None => match call.op {
                Op::Call | Op::EvalCall | Op::StrictEvalCall | Op::Construct | Op::SuperCall => {
                    (usize::from(call.b) + 2, u32::from(call.c), None)
                }
                Op::CallList
                | Op::EvalList
                | Op::StrictEvalList
                | Op::ConstructList
                | Op::SuperList => {
                    let (h, len) = list(&self.strings, parent.window.slots()[usize::from(call.c)])?;
                    (0, len, Some(h))
                }
                Op::Set | Op::PrivateSet | Op::StrictSet | Op::SetSuper | Op::StrictSetSuper => {
                    (usize::from(call.c), 1, None)
                }
                Op::Get
                | Op::GetIndex
                | Op::GetSuper
                | Op::PrivateGet
                | Op::GetLiteral
                | Op::Spread
                | Op::SpreadExcept
                | Op::Extend
                | Op::InstanceOf => (0, 0, None),
                _ => return Err(StorageError::Kind.into()),
            },
        };
        let from = u32::from(rest.unwrap_or(0));
        let ctx = &mut self.calls.active;
        if let Some((h, i)) = ctx.building {
            if i >= count {
                self.frame.slots()[dest] = Value::Object(h);
                ctx.building = None;
                return Ok(());
            }
            let value = if let Some(input) = input {
                item(&self.strings, input, i + base as u32)?
            } else if let Some(Inputs::Snapshot(h, ..)) = &parent.transferred {
                self.strings.dense_get(*h, base + i as usize)?
            } else if let Some(Inputs::Direct(count)) = &parent.transferred {
                self.calls.actuals.current(*count, i as usize)
            } else {
                parent.window.slots()[base + i as usize]
            };
            self.strings.define_text_key(
                h,
                alloc::borrow::Cow::Borrowed(&ruvex_heap::FieldName::index(i - from)),
                Data::ordinary(value),
                |_, _| false,
            )?;
            ctx.building = Some((h, i + 1));
        } else if rest.is_some() {
            ctx.building = Some((self.strings.array()?, from));
        } else {
            let h = self.strings.arguments_object()?;
            let body = self.program.functions()[usize::from(ctx.function)];
            let attributes = Attributes {
                writable: true,
                configurable: true,
                enumerable: false,
            };
            self.strings.define(
                h,
                word("length")?,
                Data {
                    value: Value::Number(count.into()),
                    attributes,
                },
                |_, _| false,
            )?;
            if !body.allows_mapping() {
                self.strings.restrict_callee(h, word("callee")?)?;
            } else {
                self.strings.define(
                    h,
                    word("callee")?,
                    Data {
                        value: self.frame.slots()[0],
                        attributes,
                    },
                    |_, _| false,
                )?;
            }
            ctx.building = Some((h, 0));
        }
        self.pc -= 1;
        Ok(())
    }
    fn closure_name(&mut self, ins: Decoded) -> Result<Key, Failure> {
        if ins.op == Op::Closure {
            return Ok(Key::Empty);
        }
        let key = match self.frame.slots()[ins.a as usize] {
            Value::String(key) => key,
            Value::Symbol(id) => match self.strings.symbol_description(id)? {
                None => Key::Empty,
                Some(h) => {
                    let units = self.strings.get(h).ok_or(StorageError::Kind)?;
                    let mut label = self
                        .strings
                        .buffer(units.len().checked_add(2).ok_or(StorageError::Limit)?)?;
                    label.push(91);
                    label.extend_from_slice(units);
                    label.push(93);
                    Key::Dynamic(self.strings.insert(label)?)
                }
            },
            _ => return Err(Failure::Thrown(Exception::TypeError)),
        };
        if ins.op == Op::NamedClosure {
            return Ok(key);
        }
        let units = text::string(key, &self.program, &self.strings);
        let prefix = if ins.op == Op::GetterClosure {
            "get "
        } else {
            "set "
        };
        let mut text = self.strings.buffer(
            units
                .len()
                .checked_add(prefix.len())
                .ok_or(StorageError::Limit)?,
        )?;
        text.extend(prefix.encode_utf16());
        text.extend_from_slice(units);
        Ok(Key::Dynamic(self.strings.insert(text)?))
    }

    #[inline]
    pub(super) fn dispatch_cell(&mut self, ins: Decoded) -> Result<(), Failure> {
        if self.calls.in_callback() || self.calls.active.effects.converting_key {
            return self.control(ins);
        }
        self.cell_op(ins)
    }

    // Lexical cells are already allocated. Reads and writes cannot request
    // a collection retry, including shared and imported bindings.
    #[inline]
    fn cell_op(&mut self, ins: Decoded) -> Result<(), Failure> {
        let env = self.calls.active.environment.ok_or(StorageError::Kind)?;
        let slot = &mut self.frame.slots()[usize::from(ins.a)];
        if ins.op == Op::LoadCell {
            *slot = self
                .strings
                .cell(env, ins.b, ins.c)?
                .ok_or(Failure::Thrown(Exception::ReferenceError))?;
        } else if !self
            .strings
            .set_cell(env, ins.b, ins.c, *slot, ins.op == Op::InitCell)?
        {
            return Err(Failure::Thrown(Exception::ReferenceError));
        }
        Ok(())
    }

    fn function_op(&mut self, ins: Decoded) -> Result<(), Failure> {
        let a = usize::from(ins.a);
        let env = self.calls.active.environment;
        if self.calls.in_callback() {
            return self.enter(ins, None);
        }
        // Reuse the return site's live map and paid continuation for jobs.
        if matches!(ins.op, Op::Return | Op::ModuleAwait) && self.calls.depth() == 0 {
            if self.calls.forwarded().is_none() {
                let library = self
                    .library
                    .ok_or(Failure::Unsupported(Feature::HostBinding))?;
                let waiting = ins.op == Op::ModuleAwait;
                let target = if waiting {
                    library.module_await
                } else {
                    library.job
                }(&mut self.strings)?;
                self.calls.redirect(Forward {
                    target,
                    new_target: None,
                    receiver: Value::Undefined,
                    args: Arguments {
                        first: if waiting { ins.a.into() } else { 0 },
                        count: if waiting { 1 } else { 0 },
                        list: None,
                    },
                })?;
            }
            return self.enter(ins, None);
        }
        let out = match ins.op {
            Op::LoadCell | Op::StoreCell | Op::InitCell => return self.cell_op(ins),
            Op::Call
            | Op::Construct
            | Op::CallList
            | Op::ConstructList
            | Op::SuperCall
            | Op::SuperList => {
                return self.enter(ins, None);
            }
            Op::LoadGlobal
            | Op::StoreGlobal
            | Op::ProbeGlobal
            | Op::MissingGlobal
            | Op::StrictStoreGlobal => return self.global_binding(ins),
            Op::DeclareName
            | Op::InitName
            | Op::LoadName
            | Op::DeleteName
            | Op::ScopedLoad
            | Op::ScopedStore
            | Op::ScopedDelete
            | Op::ScopedResolve
            | Op::ScopedPut
            | Op::ShadowsScope
            | Op::CaptureLoose
            | Op::ResolveLoose
            | Op::MissingName
            | Op::ProbeName
            | Op::StoreName
            | Op::PutLoose
            | Op::StoreLoose => return self.script_name(ins),
            // A resumed lookup may already have moved to an ordinary prototype.
            Op::NextKey
                if self.calls.effects().value.is_some()
                    || matches!(self.frame.slots()[usize::from(ins.b)], Value::Object(cursor)
                    if self.strings.has_proxies() || (self.library.is_some() && self.strings.enumerating_global(cursor)?)) =>
            {
                if let Some(value) = self.calls.effects().value.take() {
                    value
                } else {
                    let lib = self
                        .library
                        .ok_or(Failure::Unsupported(Feature::ObjectPrototype))?;
                    if self.strings.realm().is_none() {
                        (lib.install)(&mut self.strings)?;
                    }
                    let method = (lib.reflect)(&mut self.strings, Op::NextKey)?;
                    let cursor = self.frame.slots()[usize::from(ins.b)];
                    return self.route_callback(
                        ins,
                        &objects::Invoke {
                            method,
                            argument: objects::Argument::Pass(Value::Undefined, cursor),
                        },
                    );
                }
            }
            Op::Enumerate | Op::NextKey => {
                let Some(value) = self.enumeration_step(ins)? else {
                    self.pc -= 1;
                    return Ok(());
                };
                value
            }
            Op::CheckHeritage | Op::Inherit | Op::SuperBase | Op::BindThis => {
                return self.heritage(ins);
            }
            Op::GeneratorStart | Op::Yield | Op::YieldResult | Op::ResumeKind | Op::Return => {
                return self.generator_op(ins);
            }
            Op::NewTarget => self
                .calls
                .active
                .new_target
                .map_or(Value::Undefined, Value::Object),
            Op::Receiver => self.receiver()?,
            Op::Arguments => return self.arguments(a, None),
            Op::Rest => return self.arguments(a, Some(ins.b)),
            Op::RegisterModule => {
                // Rejection records may precede the first initializer closure.
                if self.strings.realm().is_none() {
                    (self
                        .library
                        .ok_or(Failure::Unsupported(Feature::HostBinding))?
                        .install)(&mut self.strings)?;
                }
                let initializer = self.frame.slots()[a];
                match initializer {
                    Value::Null | Value::Undefined => {}
                    Value::Object(h) if self.strings.is_callable(h)? => {}
                    Value::Object(h)
                        if self.strings.length(h)?.is_some_and(|len| len.value == 2)
                            && matches!(self.strings.direct_index(h,0)?,Some(Value::Object(f)) if self.strings.is_callable(f)?)
                            && matches!(
                                self.strings.direct_index(h, 1)?,
                                Some(Value::String(_))
                            ) => {}
                    _ => return Err(StorageError::Kind.into()),
                }
                let root = self.strings.realm().ok_or(StorageError::Kind)?.registry;
                let key = self
                    .strings
                    .source_module_key(self.program.text(ins.bc()).ok_or(StorageError::Kind)?)?;
                if self.strings.own(root, &key)?.is_some() {
                    return Err(StorageError::Kind.into());
                }
                self.strings
                    .define_initial(root, key, ruvex_heap::Data::ordinary(initializer))?;
                return Ok(());
            }
            Op::BeginModule | Op::PublishModule => {
                let value = self
                    .strings
                    .cell(env.ok_or(StorageError::Kind)?, 0, ins.a)?
                    .ok_or(StorageError::Kind)?;
                let Value::Object(h) = value else {
                    return Err(StorageError::Kind.into());
                };
                if !self.strings.is_module_namespace(h)? || self.strings.extensible(h)? {
                    return Err(StorageError::Kind.into());
                }
                let root = self.strings.realm().ok_or(StorageError::Kind)?.registry;
                let name = self.program.text(ins.bc()).ok_or(StorageError::Kind)?;
                let key = self.strings.source_module_key(name)?;
                if ins.op == Op::BeginModule {
                    if self.strings.own(root, &key)?.is_some() {
                        return Err(StorageError::Kind.into());
                    }
                    let lib = self
                        .library
                        .ok_or(Failure::Unsupported(Feature::ObjectPrototype))?;
                    let pending = (lib.pending_module)(&mut self.strings)?;
                    self.strings.define_initial(
                        root,
                        key,
                        ruvex_heap::Data::ordinary(Value::Object(pending)),
                    )?;
                } else {
                    let Value::Object(pending) = self
                        .strings
                        .own(root, &key)?
                        .ok_or(StorageError::Kind)?
                        .value
                    else {
                        return Err(StorageError::Kind.into());
                    };
                    if !self.strings.is_promise(pending)?
                        || !self.strings.replace_data(root, &key, value)?
                    {
                        return Err(StorageError::Kind.into());
                    }
                    self.strings
                        .settle(pending, ruvex_heap::Settlement::Fulfilled(value))?;
                }
                return Ok(());
            }
            Op::TextModule | Op::BytesModule => {
                let name = self.program.text(ins.bc()).ok_or(StorageError::Kind)?;
                if name.len() > 1024 {
                    return Err(Failure::Unsupported(Feature::HostBinding));
                }
                let (index, resource) = self
                    .resources
                    .iter()
                    .enumerate()
                    .find(|(_, m)| name.iter().copied().eq(m.specifier.encode_utf16()))
                    .ok_or(Failure::Unsupported(Feature::HostBinding))?;
                let lib = self
                    .library
                    .ok_or(Failure::Unsupported(Feature::HostBinding))?;
                (lib.resource_namespace)(
                    &mut self.strings,
                    index,
                    resource,
                    ins.op == Op::BytesModule,
                )?
            }
            Op::NewNamespace => {
                let lib = self
                    .library
                    .ok_or(Failure::Unsupported(Feature::ObjectPrototype))?;
                Value::Object((lib.namespace)(&mut self.strings)?)
            }
            Op::BindImport | Op::BindExport | Op::SealNamespace => {
                let Value::Object(h) = self.frame.slots()[a] else {
                    return Err(StorageError::Kind.into());
                };
                if ins.op != Op::SealNamespace {
                    let Value::String(k) = self.frame.slots()[usize::from(ins.b)] else {
                        return Err(StorageError::Kind.into());
                    };
                    let units = crate::text::string(k, &self.program, &self.strings);
                    let mut key = Vec::new();
                    key.try_reserve_exact(units.len())
                        .map_err(|_| StorageError::Allocation)?;
                    key.extend_from_slice(units);
                    let env = env.ok_or(StorageError::Kind)?;
                    if ins.op == Op::BindImport {
                        if !self.strings.bind_import(env, ins.c, h, &key)? {
                            return Err(Failure::Thrown(Exception::SyntaxError));
                        }
                    } else {
                        self.strings.bind_export(h, key, env, ins.c)?;
                    }
                } else {
                    self.strings.prevent_extensions(h)?;
                }
                return Ok(());
            }
            Op::MapArgument => {
                let Value::Object(h) = self.frame.slots()[a] else {
                    return Err(StorageError::Kind.into());
                };
                self.strings.map_argument(
                    h,
                    &*ruvex_heap::FieldName::index(ins.b.into()),
                    env.ok_or(StorageError::Kind)?,
                    ins.c,
                )?;
                return Ok(());
            }
            Op::Closure | Op::NamedClosure | Op::GetterClosure | Op::SetterClosure => {
                let name = self.closure_name(ins)?;
                let index = ins.bc();
                let f = self.program.functions()[usize::from(index)];
                let function = Callable {
                    index,
                    environment: env,
                };
                Value::Object(if f.asynchronous && !f.generator {
                    let parent = (self
                        .library
                        .ok_or(Failure::Unsupported(Feature::ObjectPrototype))?
                        .async_prototype)(&mut self.strings)?;
                    let h = self
                        .strings
                        .guest_function(function, name, f.length, false)?;
                    self.strings
                        .set_prototype(h, ruvex_heap::Prototype::Link(parent))?;
                    h
                } else if f.generator {
                    self.generator_function(function, name, f.length, f.asynchronous)?
                } else if f.class_constructor {
                    self.strings.class_constructor(function, name, f.length)?
                } else {
                    self.strings
                        .guest_function(function, name, f.length, f.constructible)?
                })
            }
            Op::FreshCells | Op::NextCells => {
                self.calls.active.environment = Some(self.strings.renew_cells(
                    env.ok_or(StorageError::Kind)?,
                    ins.b,
                    ins.c,
                    ins.op == Op::NextCells,
                )?);
                return Ok(());
            }
            _ => unreachable!(),
        };
        self.frame.slots()[a] = out;
        Ok(())
    }
    pub(super) fn open_variables(&mut self, body: bool) -> Result<(), Failure> {
        let env = self.calls.eval_environment().ok_or(StorageError::Kind)?;
        if body {
            self.calls.active.environment = Some(self.strings.body_environment(env)?);
        } else {
            self.strings.open_variables(env)?;
        }
        Ok(())
    }

    pub(super) fn control(&mut self, mut ins: Decoded) -> Result<(), Failure> {
        // Preserve the original opcode in the verified program for the
        // intrinsic identity check, including calls resumed after suspension.
        ins.op = match ins.op {
            Op::EvalCall | Op::StrictEvalCall => Op::Call,
            Op::EvalList | Op::StrictEvalList => Op::CallList,
            op => op,
        };
        let mut due = self.strings.collection_due()
            && (self.calls.active.effects.converting_key
                || self.calls.in_callback()
                || matches!(
                    ins.op,
                    Op::Construct
                        | Op::ConstructList
                        | Op::SuperCall
                        | Op::SuperList
                        | Op::CallList
                        | Op::Call
                        | Op::LoadGlobal
                        | Op::StoreGlobal
                        | Op::StrictStoreGlobal
                        | Op::DeclareName
                        | Op::PutLoose
                        | Op::StoreLoose
                        | Op::Closure
                        | Op::GeneratorStart
                        | Op::Yield
                        | Op::Return
                        | Op::ModuleAwait
                        | Op::NamedClosure
                        | Op::GetterClosure
                        | Op::SetterClosure
                        | Op::Receiver
                        | Op::Arguments
                        | Op::Rest
                        | Op::Enumerate
                        | Op::NextKey
                        | Op::FreshCells
                        | Op::NextCells
                ));
        if due {
            self.calls.collect(
                &self.program,
                self.pc - 1,
                self.frame.slots(),
                &mut self.strings,
            )?;
        }
        let mut next = None;
        loop {
            let before = self.integer_work;
            let mut result = match next {
                None => self.function_op(ins),
                Some(code) => self.service(ins, code),
            };
            if !due
                && matches!(result, Err(Failure::Storage(StorageError::Limit)))
                && self.strings.used() != 0
            {
                self.calls.collect(
                    &self.program,
                    self.pc - 1,
                    self.frame.slots(),
                    &mut self.strings,
                )?;
                self.discard_metered_literals();
                self.integer_work = before;
                result = self.function_op(ins);
            }
            next = self.next_service.take();
            result?;
            if next.is_none() {
                return Ok(());
            }
            // The preceding step committed its continuation and rewound PC.
            // Re-enter with a fresh retry checkpoint and a paid instruction.
            self.native_steps -= 1;
            self.pc += 1;
            due = false;
        }
    }
}

// A variable call emitted by the compiler has an unexposed dense data list.
// Never index a guest-provided array unchecked, even from verified images.
pub(super) fn list(heap: &Heap, v: Slot) -> Result<(Handle, u32), StorageError> {
    let Value::Object(h) = v else {
        return Err(StorageError::Kind);
    };
    let n = heap.length(h)?.ok_or(StorageError::Kind)?.value;
    if heap.index_count(h)? != n as usize {
        return Err(StorageError::Kind);
    }
    Ok((h, n))
}
pub(super) fn item(heap: &Heap, h: Handle, i: u32) -> Result<Slot, StorageError> {
    // Call lists and bound records are private dense data arrays.
    // Enumeration would recompute the virtual length position per argument.
    heap.direct_index(h, i)?.ok_or(StorageError::Kind)
}

pub(super) fn word(s: &str) -> Result<Vec<u16>, StorageError> {
    let mut key = Vec::new();
    key.try_reserve_exact(s.len())
        .map_err(|_| StorageError::Allocation)?;
    key.extend(s.encode_utf16());
    Ok(key)
}

pub(super) fn function_target(heap: &Heap, mut h: Handle) -> Result<Handle, Failure> {
    for _ in 0..MAX_CALLERS {
        if heap.is_proxy(h)? {
            let record = heap
                .proxy_record(h)?
                .ok_or(Failure::Thrown(Exception::TypeError))?;
            h = heap.proxy_parts(record)?.0;
        } else if let CallTarget::Bound(record) = heap.call_target(h)? {
            let Value::Object(target) = item(heap, record, 0)? else {
                return Err(StorageError::Kind.into());
            };
            h = target;
        } else {
            return Ok(h);
        }
    }
    Err(StorageError::Work.into())
}

#[cfg(test)]
mod collection_tests {
    use super::*;
    use alloc::vec;
    use ruvex_bytecode::{Op, Program};

    #[test]
    fn frame_collection_keeps_context_roots() {
        let code = Program::verify_literals(
            1,
            vec![Op::Constant.indexed(0, 0), Op::Return.abc(0, 0, 0)],
            vec![0.0],
            vec![],
        )
        .unwrap();
        let mut empty = Task::start(&code, 4096).unwrap();
        assert_eq!(empty.collect().unwrap().live_entries, 0);
        assert_eq!(
            empty.calls.roots.capacity() != 0,
            cfg!(feature = "disable-frame-collection")
        );
        for receiver in [false, true] {
            let mut task = Task::start(&code, 4096).unwrap();
            let h = task.strings.object().unwrap();
            if receiver {
                task.calls.active.receiver = Value::Object(h);
            } else {
                task.calls.active.new_target = Some(h);
            }
            assert_eq!(task.collect().unwrap().live_entries, 1);
            assert_eq!(task.strings.extensible(h), Ok(true));
            task.calls.active.receiver = Value::Undefined;
            task.calls.active.new_target = None;
            assert_eq!(task.collect().unwrap().live_entries, 0);
        }
    }
}
