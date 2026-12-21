//! Register activations are separate from the native call chain. The caller
//! keeps its original input map until a successful return commits the output.
use super::*;
use alloc::vec::Vec;
use ruvex_bytecode::Decoded;
use ruvex_heap::{Attributes, CallTarget, Callable, Data};
mod bound;
mod generator;
pub(crate) use generator::create_generator;
mod heritage;
use heritage::Construction;
pub(crate) use heritage::is_constructor;
mod forward;
pub(crate) use forward::{Arguments, Forward};
mod tail;
use tail::Inputs;
const MAX_CALLERS: usize = 1024;

#[derive(Clone, Copy)]
struct Context {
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
impl Caller {
    fn bytes(&self) -> usize {
        self.window.payload_bytes() + self.transferred.as_ref().map_or(0, Inputs::bytes)
    }
}
pub(super) struct Calls {
    parents: Vec<Caller>,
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
    generators: Vec<generator::Running>,
}
impl Calls {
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
            spare: window::Spare::default(),
            routes: Vec::new(),
            interrupted: Vec::new(),
            active: Context {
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
            generators: Vec::new(),
        })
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

    pub fn effects(&mut self) -> &mut objects::PropertyState {
        &mut self.active.effects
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
        invoke: Option<objects::Invoke>,
    ) -> Result<HeapStats, StorageError> {
        if invoke.is_none()
            && self.parents.is_empty()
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
        heap.collect(&self.roots)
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
            match objects::lookup(&mut self.strings, self.calls.global, handle, &key)? {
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
        if !matches!(parent, Value::Object(_)) && self.strings.has_proxies() {
            self.check_constructor_realm(handle)?;
        }
        let obj = self.strings.object()?;
        if let Value::Object(parent) = parent {
            self.strings
                .set_prototype(obj, ruvex_heap::Prototype::Link(parent))?;
        }
        Ok(Some(obj))
    }
    fn enter(&mut self, ins: Decoded, callback: Option<objects::Invoke>) -> Result<(), Failure> {
        if let Some(request) = callback
            && matches!(request.argument, objects::Argument::Construct(..))
        {
            return self.route_callback(ins, request);
        }
        if callback.is_none() {
            if let Some(route) = self.calls.forwarded() {
                return self.enter_forwarded(ins, route);
            }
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
                    return self.service(ins, code);
                };
                let library = self
                    .library
                    .ok_or(Failure::Unsupported(Feature::ObjectPrototype))?;
                if !(library.synchronous)(code)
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
            return Err(Failure::Thrown(Exception::TypeError));
        }
        // An implicit constructor with a direct base can share the caller's
        // actuals. Keep the original handle for new.target and allocation.
        let mut callee = handle;
        if body.derived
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
        if self.calls.parents.len() >= MAX_CALLERS {
            return Err(StorageError::Limit.into());
        }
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
        if let Some(request) = &callback {
            let values = request.argument.values();
            if !values.is_empty() && self.program.observes_arguments(function.index) {
                bytes = bytes
                    .checked_add(size_of_val(values))
                    .filter(|n| *n <= self.calls.limit)
                    .ok_or(StorageError::Limit)?;
                let mut input = Vec::new();
                input
                    .try_reserve_exact(values.len())
                    .map_err(|_| StorageError::Allocation)?;
                input.extend_from_slice(values);
                actuals = Some(Inputs::Direct(input));
            }
        }
        let inputs =
            if callback.is_none() && matches!(ins.op, Op::Call | Op::Construct | Op::SuperCall) {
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
        } else if matches!(ins.op, Op::CallList | Op::ConstructList | Op::SuperList) {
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
        let (constructed, new_target) = if callback.is_none()
            && matches!(
                ins.op,
                Op::Construct | Op::ConstructList | Op::SuperCall | Op::SuperList
            ) {
            next.slots()[0] = Value::Object(callee);
            let Some(state) =
                self.begin_construct(ins, handle, &body, environment, next.slots())?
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
            receiver,
            new_target,
            environment,
            function: function.index,
            building: None,
            pending_callbacks: 0,
            effects: Default::default(),
        };
        self.pc = body.start as usize;
        self.previous = None;
        Ok(())
    }
    /// Discard a failed operation rather than committing its normal result.
    /// A suspended getter, setter or library call shares the caller's site.
    pub(super) fn unwind_caller(&mut self) {
        if self.calls.running_generator().is_some() {
            self.close_active_generator();
        }
        let parent = self.calls.parents.pop().expect("pending caller");
        self.calls.saved -= parent.bytes();
        self.calls.spare.replace(&mut self.frame, parent.window);
        self.calls.active = parent.context;
        self.pc = parent.call_pc;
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
        let parent = self.calls.parents.pop().expect("pending caller");
        self.calls.saved -= parent.bytes();
        self.calls.spare.replace(&mut self.frame, parent.window);

        self.calls.active = parent.context;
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
            | Op::GetLiteral => self.frame.slots()[usize::from(destination)] = result,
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
        let entered = self.enter(ins, Some(invoke));
        if matches!(entered, Err(Failure::Storage(StorageError::Limit))) {
            // A getter, dynamic key or trap argument may be the only
            // remaining owner. Keep the entire request alive during retry.
            self.calls.collect_pending(
                &self.program,
                self.pc - 1,
                self.frame.slots(),
                &mut self.strings,
                Some(invoke),
            )?;
            return self.enter(ins, Some(invoke));
        }
        entered
    }
    fn receiver(&mut self) -> Result<Slot, Failure> {
        let ctx = self.calls.active;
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
            self.calls.global = Some(self.strings.object()?);
        }
        Ok(Value::Object(self.calls.global.expect("created global")))
    }
    // The paid caller instruction roots the original input window. This also
    // preserves surplus actuals and explicit undefined through default evaluation.
    fn arguments(&mut self, dest: usize, rest: Option<u8>) -> Result<(), Failure> {
        let parent = self.calls.parents.last_mut().ok_or(StorageError::Kind)?;
        let call = self.program.at(parent.call_pc).ok_or(StorageError::Kind)?;
        let (base, count, input) = match &parent.transferred {
            Some(Inputs::Direct(values)) => (0, values.len() as u32, None),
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
            } else if let Some(Inputs::Direct(values)) = &parent.transferred {
                values[i as usize]
            } else {
                parent.window.slots()[base + i as usize]
            };
            self.strings
                .define(h, argument_key(i - from)?, Data::ordinary(value), |_, _| {
                    false
                })?;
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
            | Op::MissingName
            | Op::ProbeName
            | Op::StoreName
            | Op::StoreLoose => return self.script_name(ins),
            Op::NextKey
                if self.strings.has_proxies()
                    && matches!(self.frame.slots()[usize::from(ins.b)], Value::Object(_)) =>
            {
                if let Some(value) = self.calls.effects().value.take() {
                    value
                } else {
                    let lib = self
                        .library
                        .ok_or(Failure::Unsupported(Feature::ObjectPrototype))?;
                    let method = (lib.reflect)(&mut self.strings, Op::NextKey)?;
                    let cursor = self.frame.slots()[usize::from(ins.b)];
                    return self.route_callback(
                        ins,
                        objects::Invoke {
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
                let initializer = self.frame.slots()[a];
                match initializer {
                    Value::Null | Value::Undefined => {}
                    Value::Object(h) if self.strings.is_callable(h)? => {}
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
                    argument_key(ins.b.into())?,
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
            Op::LoadCell => self
                .strings
                .cell(env.ok_or(StorageError::Kind)?, ins.b, ins.c)?
                .ok_or(Failure::Thrown(Exception::ReferenceError))?,
            Op::StoreCell | Op::InitCell => {
                if !self.strings.set_cell(
                    env.ok_or(StorageError::Kind)?,
                    ins.b,
                    ins.c,
                    self.frame.slots()[a],
                    ins.op == Op::InitCell,
                )? {
                    return Err(Failure::Thrown(Exception::ReferenceError));
                }
                return Ok(());
            }
            _ => unreachable!(),
        };
        self.frame.slots()[a] = out;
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
        let due = self.strings.collection_due()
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
        let before = self.integer_work;
        let result = self.function_op(ins);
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
            self.integer_work = before;
            return self.function_op(ins);
        }
        result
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
    let (_, data) = heap.field(h, i as usize)?.ok_or(StorageError::Kind)?;
    match data.value {
        ruvex_heap::Member::Value(v) => Ok(v),
        _ => Err(StorageError::Kind),
    }
}

pub(super) fn argument_key(mut i: u32) -> Result<Vec<u16>, StorageError> {
    let mut digits = Vec::new();
    digits
        .try_reserve_exact(10)
        .map_err(|_| StorageError::Allocation)?;
    loop {
        digits.push(u16::from(b'0' + (i % 10) as u8));
        i /= 10;
        if i == 0 {
            break;
        }
    }
    digits.reverse();
    Ok(digits)
}

pub(super) fn word(s: &str) -> Result<Vec<u16>, StorageError> {
    let mut key = Vec::new();
    key.try_reserve_exact(s.len())
        .map_err(|_| StorageError::Allocation)?;
    key.extend(s.encode_utf16());
    Ok(key)
}
