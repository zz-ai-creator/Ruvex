//! Generator activations use ordinary call windows and exception handlers.
//! A running generator has one additional owning root at its call depth.
use super::*;
use crate::services::Resume;
use ruvex_heap::{GeneratorFrame, GeneratorState, Prototype};

#[derive(Clone, Copy)]
pub(super) struct Running {
    pub(super) handle: Handle,
    depth: usize,
    mode: Resume,
}
impl Calls {
    #[inline]
    pub(crate) fn running_generator(&self) -> Option<Handle> {
        self.generators
            .last()
            .filter(|g| g.depth == self.depth())
            .map(|g| g.handle)
    }
}

fn snapshot<'a>(
    window: &'a mut Window,
    ctx: Context,
    program: &crate::Code<'_>,
    pc: usize,
    replaced: Option<usize>,
) -> Result<GeneratorFrame<'a>, Failure> {
    let live = program.live_in(pc).ok_or(StorageError::Kind)?;
    let registers = window.slots();
    for (i, v) in registers.iter_mut().enumerate() {
        if Some(i) == replaced || !live.contains(i) {
            *v = Value::Undefined;
        }
    }
    Ok(GeneratorFrame {
        function: ctx.function,
        receiver: ctx.receiver,
        environment: ctx.environment,
        pc: pc as u32,
        registers,
    })
}
impl Task<'_> {
    pub(super) fn generator_function(
        &mut self,
        f: Callable,
        name: Key,
        length: u8,
        asynchronous: bool,
    ) -> Result<Handle, Failure> {
        let family = self
            .library
            .ok_or(Failure::Unsupported(Feature::ObjectPrototype))?
            .generator_family;
        create_generator(&mut self.strings, family, f, name, length, asynchronous)
    }

    fn iteration_result(&mut self, value: Slot, done: bool) -> Result<Slot, Failure> {
        let obj = self.strings.object()?;
        for (name, value) in [("value", value), ("done", Value::Boolean(done))] {
            let mut k = self.strings.buffer(name.len())?;
            k.extend(name.encode_utf16());
            self.strings.define_initial(obj, k, Data::ordinary(value))?;
        }
        Ok(Value::Object(obj))
    }
    pub(super) fn close_active_generator(&mut self) {
        let g = self.calls.generators.pop().expect("running generator");
        self.strings
            .close_generator(g.handle)
            .expect("active generator root");
    }

    /// All allocation and observable errors precede detaching the activation.
    /// A storage retry must see the original call site, result and owner.
    pub(super) fn generator_op(&mut self, ins: Decoded) -> Result<(), Failure> {
        let dest = ins.a as usize;
        let owner = self.calls.running_generator();
        if ins.op == Op::ResumeKind {
            let mode = self
                .calls
                .generators
                .last()
                .filter(|_| owner.is_some())
                .ok_or(StorageError::Kind)?
                .mode;
            self.frame.slots()[dest] = Value::Number(f64::from(mode as u8));
            return Ok(());
        }
        let value = self.frame.slots()[dest];
        if ins.op == Op::Return {
            let result = self.iteration_result(value, true)?;
            self.close_active_generator();
            return self.leave(result);
        }
        let start = ins.op == Op::GeneratorStart;
        let result = if start {
            let Value::Object(h) = value else {
                return Err(StorageError::Kind.into());
            };
            if !matches!(self.strings.call_target(h)?,CallTarget::Guest(f) if f.index==self.calls.active.function)
            {
                return Err(StorageError::Kind.into());
            }
            let body = self.program.functions()[self.calls.active.function as usize];
            let proto = if body.asynchronous && !body.generator {
                // This owner is private. Do not observe a user-defined prototype.
                self.strings.realm().ok_or(StorageError::Kind)?.object
            } else {
                match self.strings.own(h, &b"prototype".map(u16::from))? {
                    Some(Data {
                        value: Value::Object(p),
                        ..
                    }) => p,
                    _ => {
                        (self
                            .library
                            .ok_or(Failure::Unsupported(Feature::ObjectPrototype))?
                            .generator_family)(
                            &mut self.strings, body.asynchronous
                        )?
                        .1
                    }
                }
            };
            let snapshot = snapshot(
                &mut self.frame,
                self.calls.active,
                &self.program,
                self.pc,
                None,
            )?;
            let id = self.strings.generator(proto, snapshot);
            self.frame.slots()[0] = value;
            let inner = id?;
            Value::Object(if body.generator && body.asynchronous {
                self.strings.async_generator(proto, inner)?
            } else {
                inner
            })
        } else {
            let id = owner.ok_or(StorageError::Kind)?;
            let reply = if ins.op == Op::YieldResult
                && self.program.functions()[self.calls.active.function as usize].asynchronous
            {
                // The private driver distinguishes a published yield from an internal await.
                let obj = self.strings.object()?;
                let mut key = self.strings.buffer(5)?;
                key.extend(b"value".map(u16::from));
                self.strings
                    .define_initial(obj, key, Data::ordinary(value))?;
                Value::Object(obj)
            } else if ins.op == Op::YieldResult {
                if !matches!(value, Value::Object(_)) {
                    return Err(Failure::Thrown(Exception::TypeError));
                }
                value
            } else {
                self.iteration_result(value, false)?
            };
            let snapshot = snapshot(
                &mut self.frame,
                self.calls.active,
                &self.program,
                self.pc,
                Some(dest),
            )?;
            self.strings.suspend_generator(id, snapshot)?;
            self.calls.generators.pop();
            reply
        };
        self.leave(result)
    }

    pub(crate) fn resume_generator(
        &mut self,
        ins: Decoded,
        h: Handle,
        mode: Resume,
        value: Slot,
    ) -> Result<(), Failure> {
        let state = self.strings.generator_state(h)?.ok_or(StorageError::Kind)?;
        if self.calls.depth() >= MAX_CALLERS {
            return Err(StorageError::Limit.into());
        }
        let saved = self.frame_bytes();
        let frame = self.strings.suspended(h)?;
        let body = self
            .program
            .functions()
            .get(usize::from(frame.function))
            .ok_or(StorageError::Kind)?;
        let pc = frame.pc as usize;
        let point = pc
            .checked_sub(1)
            .and_then(|i| self.program.at(i))
            .ok_or(StorageError::Kind)?;
        if !body.suspends()
            || usize::from(body.slots) != frame.registers.len()
            || pc <= body.start as usize
            || self
                .program
                .functions()
                .get(usize::from(frame.function) + 1)
                .is_some_and(|f| pc >= f.start as usize)
        {
            return Err(StorageError::Kind.into());
        }
        let mut next = self.calls.spare.take_with_inputs(
            frame.registers.len(),
            self.calls.limit - saved,
            frame.registers,
        )?;
        match (state, point.op) {
            (GeneratorState::Start, Op::GeneratorStart) if mode == Resume::Next => {}
            (GeneratorState::Yield, Op::Yield | Op::YieldResult) => {
                next.slots()[usize::from(point.a)] = value
            }
            _ => return Err(StorageError::Kind.into()),
        }
        let context = Context {
            realm: None,
            receiver: frame.receiver,
            new_target: None,
            environment: frame.environment,
            function: frame.function,
            pending_callbacks: 0,
            effects: Default::default(),
            building: None,
        };
        self.calls
            .parents
            .try_reserve(1)
            .map_err(|_| StorageError::Allocation)?;
        self.calls
            .generators
            .try_reserve(1)
            .map_err(|_| StorageError::Allocation)?;
        self.strings.enter_generator(h)?;
        let (service, resume_value) = self.calls.finish_route().unwrap_or((false, false));
        let window = core::mem::replace(&mut self.frame, next);
        self.calls.saved = saved;
        self.calls.parents.push(Caller {
            window,
            transferred: None,
            constructed: Construction::Call,
            context: self.calls.active,
            call_pc: self.pc - 1,
            destination: ins.a,
            operation: ins.op,
            service,
            resume_value,
        });
        self.calls.generators.push(Running {
            handle: h,
            depth: self.calls.depth(),
            mode,
        });
        self.calls.active = context;
        self.activate_guest(Some(h))?;
        self.pc = pc;
        self.previous = None;
        Ok(())
    }
}

pub(crate) fn create_generator(
    heap: &mut Heap,
    family: crate::services::GeneratorFamily,
    f: Callable,
    name: Key,
    length: u8,
    asynchronous: bool,
) -> Result<Handle, Failure> {
    let (parent, base) = family(heap, asynchronous)?;
    let fun = heap.guest_function(f, name, length, false)?;
    heap.set_prototype(fun, Prototype::Link(parent))?;
    let proto = heap.object()?;
    heap.set_prototype(proto, Prototype::Link(base))?;
    let mut key = heap.buffer(9)?;
    key.extend(b"prototype".map(u16::from));
    heap.define_initial(
        fun,
        key,
        Data {
            value: Value::Object(proto),
            attributes: Attributes {
                writable: true,
                enumerable: false,
                configurable: false,
            },
        },
    )?;
    Ok(fun)
}
