//! Named, task-scoped memory operations for trusted embeddings. These
//! native identities are reserved only in an explicitly configured task.
//! Programs and serialized images carry no grants.
use super::*;
use core::num::NonZeroU16;
use ruvex_bytecode::Decoded;
use ruvex_heap::{Attributes, Data, Prototype};

pub const FIRST_CODE: u16 = u16::MAX - 3;
const TYPE: Failure = Failure::Thrown(Exception::TypeError);
const ABSENT: Failure = Failure::Unsupported(Feature::HostBinding);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u16)]
pub enum MemoryOperation {
    DetachArrayBuffer = FIRST_CODE,
    Collect,
    EmitText,
    /// Accessing this explicitly reserved name signals a missing host
    /// capability, even inside a guest exception handler.
    Unavailable,
}

pub type TextSink<'a> = dyn Fn(&[u16]) + Sync + 'a;

pub struct MemoryNamespace<'a> {
    pub name: &'a str,
    pub exports: &'a [(&'a str, MemoryOperation)],
}

impl MemoryNamespace<'_> {
    fn validate(&self) -> Result<(), StorageError> {
        // Bound registration work, including duplicate detection, and
        // construction time on a first lookup within a single guest step.
        if self.exports.len() > 64 || self.name.len() > 128 {
            return Err(StorageError::Limit);
        }
        if self.name.is_empty()
            || !self.name.bytes().enumerate().all(|(i, b)| {
                b.is_ascii_alphabetic()
                    || matches!(b, b'_' | b'$')
                    || (i != 0 && b.is_ascii_digit())
            })
        {
            return Err(StorageError::Kind);
        }
        for (i, &(name, _)) in self.exports.iter().enumerate() {
            if name.len() > 128 {
                return Err(StorageError::Limit);
            }
            if name.is_empty() || self.exports[..i].iter().any(|&(s, _)| s == name) {
                return Err(StorageError::Kind);
            }
        }
        Ok(())
    }

    fn create(&self, heap: &mut Heap) -> Result<Handle, StorageError> {
        let namespace = heap.object()?;
        heap.set_prototype(namespace, Prototype::Null)?;
        for &(name, op) in self.exports {
            let mut key = heap.buffer(name.encode_utf16().count())?;
            key.extend(name.encode_utf16());
            let code = NonZeroU16::new(op as u16).ok_or(StorageError::Kind)?;
            if op == MemoryOperation::Unavailable {
                let getter = heap.builtin(code)?;
                let fixed = Attributes {
                    writable: false,
                    configurable: false,
                    enumerable: false,
                };
                if !heap.define_accessor(namespace, key, Some(getter), None, fixed)? {
                    return Err(StorageError::Kind);
                }
            } else {
                let arity = u8::from(matches!(
                    op,
                    MemoryOperation::DetachArrayBuffer | MemoryOperation::EmitText
                ));
                heap.defer_builtin(namespace, key, code, arity)?;
            }
        }
        Ok(namespace)
    }
}

impl<'p> Task<'p> {
    /// Borrow a synchronous observer for an explicitly exported text operation.
    /// The observer must bound its own work and cannot retain guest storage.
    pub fn set_text_sink(&mut self, sink: &'p TextSink<'p>) {
        self.sink = Some(sink);
    }

    /// This variant reserves FIRST_CODE through u16::MAX for host operations.
    /// The selected library must leave these codes unassigned.
    pub fn configured_with_memory(
        program: &'p Program,
        frame_limit: usize,
        heap_limit: usize,
        library: &'static services::Library,
        namespace: &'p MemoryNamespace<'p>,
    ) -> Result<Self, StorageError> {
        namespace.validate()?;
        let mut task = Self::configured(program, frame_limit, heap_limit, Some(library))?;
        task.memory = Some(namespace);
        Ok(task)
    }

    pub(super) fn memory_binding(&mut self, id: u16) -> Result<Option<Data<Slot>>, Failure> {
        let key = self.program.text(id).ok_or(StorageError::Kind)?;
        let Some(spec) = self.memory else {
            return Ok(None);
        };
        if !key.iter().copied().eq(spec.name.encode_utf16()) {
            return Ok(None);
        }
        // Build privately. Only a complete namespace is published into
        // the traced Script table. Existing declarations take precedence.
        let heap = &mut self.strings;
        let names = if let Some(names) = self.calls.names {
            names
        } else {
            let h = heap.object()?;
            heap.set_prototype(h, Prototype::Null)?;
            h
        };
        let value = Data::ordinary(Value::Object(spec.create(heap)?));
        let mut name = heap.buffer(key.len())?;
        name.extend_from_slice(key);
        if !heap.define(names, name, value, |_, _| false)? {
            return Err(StorageError::Kind.into());
        }
        self.calls.names = Some(names);
        Ok(Some(value))
    }
}

impl Task<'_> {
    pub(super) fn memory_call(
        &mut self,
        ins: Decoded,
        code: NonZeroU16,
        input: calls::Arguments,
    ) -> Result<(), Failure> {
        let operation = self
            .memory
            .ok_or(ABSENT)?
            .exports
            .iter()
            .find_map(|&(_, op)| (op as u16 == code.get()).then_some(op))
            .ok_or(ABSENT)?;
        if operation == MemoryOperation::Unavailable {
            return Err(ABSENT);
        }
        if !self.calls.in_callback()
            && matches!(
                ins.op,
                Op::Construct | Op::ConstructList | Op::SuperCall | Op::SuperList
            )
        {
            return Err(TYPE);
        }
        match operation {
            MemoryOperation::EmitText => {
                let sink = self.sink.ok_or(ABSENT)?;
                let Value::String(key) = input.get(&self.strings, self.frame.slots(), 0)? else {
                    return Err(TYPE);
                };
                sink(text::string(key, &self.program, &self.strings));
            }
            MemoryOperation::Collect => {
                // The call is paid, but its destination is not yet live.
                // Keep the input and suspended routes until the trace ends.
                self.calls.collect(
                    &self.program,
                    self.pc - 1,
                    self.frame.slots(),
                    &mut self.strings,
                )?;
            }
            MemoryOperation::DetachArrayBuffer => {
                let slots = self.frame.slots();
                let Value::Object(h) = input.get(&self.strings, slots, 0)? else {
                    return Err(TYPE);
                };
                // All current unshared buffers use an undefined detach key.
                if self.strings.block(h)?.is_none()
                    || !matches!(input.get(&self.strings, slots, 1)?, Value::Undefined)
                {
                    return Err(TYPE);
                }
                self.strings.detach_buffer(h)?;
            }
            MemoryOperation::Unavailable => return Err(ABSENT),
        }
        if let Some((service, reply)) = self.calls.finish_route() {
            self.complete_call(ins.op, ins.a, service, reply, Value::Undefined);
        } else {
            self.frame.slots()[usize::from(ins.a)] = Value::Undefined;
        }
        Ok(())
    }
}
