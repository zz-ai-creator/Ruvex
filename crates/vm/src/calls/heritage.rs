//! Class construction uses the active constructor for super lookup and the
//! original new target for allocation. The latter survives bound forwarding.
use super::*;
use ruvex_heap::Prototype;

const TYPE: Failure = Failure::Thrown(Exception::TypeError);
const UNBOUND: Failure = Failure::Thrown(Exception::ReferenceError);

#[derive(Clone, Copy)]
pub(super) enum Construction {
    Call,
    Base(Handle),
    Derived(Handle),
}

impl Construction {
    pub(super) fn root(self) -> Option<Handle> {
        match self {
            Self::Call => None,
            Self::Base(h) | Self::Derived(h) => Some(h),
        }
    }

    #[inline]
    pub(super) fn finish(self, heap: &Heap, result: Slot) -> Result<Slot, Failure> {
        match (self, result) {
            (Self::Call, _) | (_, Value::Object(_)) => Ok(result),
            (Self::Base(h), _) => Ok(Value::Object(h)),
            (Self::Derived(env), Value::Undefined) => {
                match heap.cell(env, 0, 0)?.ok_or(UNBOUND)? {
                    Value::Object(h) => Ok(Value::Object(h)),
                    _ => Err(TYPE),
                }
            }
            (Self::Derived(_), _) => Err(TYPE),
        }
    }
}

pub(crate) fn is_constructor(
    heap: &Heap,
    program: &crate::Code<'_>,
    library: Option<&crate::services::Library>,
    mut h: Handle,
) -> Result<bool, Failure> {
    // Each bound record points to an older immutable target. Bound the walk
    // independently of the size of the user-controlled chain.
    for _ in 0..MAX_CALLERS {
        match heap.call_target(h)? {
            CallTarget::Guest(f) => return Ok(program.functions()[f.index as usize].constructible),
            CallTarget::Native(code) => return Ok(library.is_some_and(|l| (l.constructor)(code))),
            CallTarget::Bound(record) => {
                let Value::Object(target) = item(heap, record, 0)? else {
                    return Err(StorageError::Kind.into());
                };
                h = target;
            }
            CallTarget::Absent => return Ok(false),
        }
    }
    Err(StorageError::Work.into())
}

impl Task<'_> {
    /// Only the exact, verified default body has no observable work before
    /// forwarding. Never skip a user constructor, even one with zero formals.
    /// Limit the shortcut to one hop and defer native and bound targets to
    /// the ordinary paid forwarding instructions.
    #[inline(never)]
    pub(super) fn direct_base(
        &self,
        class: Handle,
        function: &ruvex_bytecode::Function,
    ) -> Result<Option<(Handle, Callable)>, Failure> {
        if function.cells != 3 {
            return Ok(None);
        }
        let start = function.start as usize;
        let expected = [
            Op::SuperBase.abc(2, 0, 0),
            Op::LoadCell.abc(3, 0, 1),
            Op::Rest.abc(4, 0, 0),
            Op::SuperList.abc(2, 2, 4),
            Op::BindThis.abc(2, 0, 0),
            Op::Return.abc(2, 0, 0),
        ];
        if self.program.raw(start, expected.len()) != Some(&expected) {
            return Ok(None);
        }
        if let Prototype::Link(parent) = self.strings.prototype(class)?
            && let CallTarget::Guest(base) = self.strings.call_target(parent)?
        {
            let body = self.program.functions()[base.index as usize];
            if body.constructible && !body.derived {
                return Ok(Some((parent, base)));
            }
        }
        Ok(None)
    }

    fn require_class(&self, h: Handle) -> Result<(), Failure> {
        let CallTarget::Guest(f) = self.strings.call_target(h)? else {
            return Err(TYPE);
        };
        if !self.program.functions()[f.index as usize].class_constructor {
            return Err(TYPE);
        }
        Ok(())
    }

    pub(crate) fn class_prototype(&self, h: Handle) -> Result<Handle, Failure> {
        self.require_class(h)?;
        let Some(Data {
            value: Value::Object(proto),
            ..
        }) = self.strings.own(h, &b"prototype".map(u16::from))?
        else {
            return Err(TYPE);
        };
        Ok(proto)
    }

    pub(crate) fn explicit_target(&mut self, ins: Decoded) -> Result<Option<Handle>, Failure> {
        if let Some(route) = self.calls.forwarded()
            && let Some(h) = route.new_target
        {
            return Ok((h != route.target).then_some(h));
        }
        if !matches!(ins.op, Op::SuperCall | Op::SuperList) || self.calls.in_callback() {
            return Ok(None);
        }
        let Value::Object(h) = self.frame.slots()[usize::from(ins.b) + 1] else {
            return Err(TYPE);
        };
        // A derived constructor reached by Reflect.construct may receive
        // any constructor here, including a function without class syntax.
        if !is_constructor(&self.strings, &self.program, self.library, h)? {
            return Err(TYPE);
        }
        let active = self
            .calls
            .forwarded()
            .map(|r| Value::Object(r.target))
            .unwrap_or(self.frame.slots()[usize::from(ins.b)]);
        Ok((active != Value::Object(h)).then_some(h))
    }

    pub(super) fn check_constructor_realm(&self, mut h: Handle) -> Result<(), Failure> {
        for _ in 0..MAX_CALLERS {
            if self.strings.is_proxy(h)? {
                let record = self.strings.proxy_record(h)?.ok_or(TYPE)?;
                h = self.strings.proxy_parts(record)?.0;
            } else if let CallTarget::Bound(record) = self.strings.call_target(h)? {
                let Value::Object(target) = item(&self.strings, record, 0)? else {
                    return Err(StorageError::Kind.into());
                };
                h = target;
            } else {
                return Ok(());
            }
        }
        Err(StorageError::Work.into())
    }

    pub(super) fn begin_construct(
        &mut self,
        ins: Decoded,
        handle: Handle,
        body: &ruvex_bytecode::Function,
        environment: Option<Handle>,
        slots: &mut [Slot],
    ) -> Result<Option<(Construction, Option<Handle>)>, Failure> {
        let target = self.explicit_target(ins)?.unwrap_or(handle);
        if body.derived {
            // Keep cell zero uninitialized until BindThis. A nested arrow
            // may initialize it even after this activation has returned.
            let env = environment.ok_or(StorageError::Kind)?;
            if !self
                .strings
                .set_cell(env, 0, 1, Value::Object(target), true)?
                || !self
                    .strings
                    .set_cell(env, 0, 2, Value::Object(handle), true)?
            {
                return Err(StorageError::Kind.into());
            }
            slots[1] = Value::Undefined;
            return Ok(Some((Construction::Derived(env), Some(target))));
        }
        let Some(obj) = self.construct_receiver(ins, target, body.constructible)? else {
            return Ok(None);
        };
        slots[1] = Value::Object(obj);
        Ok(Some((Construction::Base(obj), Some(target))))
    }

    pub(super) fn heritage(&mut self, ins: Decoded) -> Result<(), Failure> {
        let a = usize::from(ins.a);
        let value = self.frame.slots()[a];
        match ins.op {
            Op::CheckHeritage => match value {
                Value::Null => (),
                Value::Object(h)
                    if is_constructor(&self.strings, &self.program, self.library, h)? => {}
                _ => return Err(TYPE),
            },
            Op::Inherit => {
                let Value::Object(class) = value else {
                    return Err(TYPE);
                };
                let instance = self.class_prototype(class)?;
                let parent = self.frame.slots()[ins.b as usize];
                let proto = match self.frame.slots()[ins.c as usize] {
                    Value::Object(h) => Prototype::Link(h),
                    Value::Null => Prototype::Null,
                    _ => return Err(TYPE),
                };
                match parent {
                    Value::Object(h) => {
                        if !self.strings.set_prototype(class, Prototype::Link(h))? {
                            return Err(TYPE);
                        }
                    }
                    Value::Null if proto == Prototype::Null => (),
                    _ => return Err(TYPE),
                }
                if !self.strings.set_prototype(instance, proto)? {
                    return Err(TYPE);
                }
            }
            Op::SuperBase => {
                let env = self.calls.active.environment.ok_or(StorageError::Kind)?;
                let Some(Value::Object(active)) = self.strings.cell(env, ins.b, 2)? else {
                    return Err(TYPE);
                };
                self.frame.slots()[a] = match self.strings.prototype(active)? {
                    Prototype::Link(h) => Value::Object(h),
                    Prototype::Intrinsic | Prototype::Null => Value::Null,
                };
            }
            Op::BindThis => {
                let env = self.calls.active.environment.ok_or(StorageError::Kind)?;
                if !matches!(value, Value::Object(_)) {
                    return Err(TYPE);
                }
                if !self.strings.set_cell(env, ins.b, 0, value, true)? {
                    return Err(UNBOUND);
                }
            }
            _ => unreachable!(),
        }
        Ok(())
    }
}
