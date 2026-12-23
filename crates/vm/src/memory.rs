//! Named, task-scoped memory operations for trusted embeddings. These
//! native identities are reserved only in an explicitly configured task.
//! Programs and serialized images carry no grants.
use super::*;
use core::num::NonZeroU16;
use ruvex_bytecode::Decoded;
use ruvex_heap::{Attributes, Data, Prototype};

pub const FIRST_CODE: u16 = u16::MAX - 14;
const TYPE: Failure = Failure::Thrown(Exception::TypeError);
const ABSENT: Failure = Failure::Unsupported(Feature::HostBinding);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u16)]
pub enum MemoryOperation {
    /// Compile a string as a new Script in this task's global environment.
    RunScript = FIRST_CODE,
    CreateRealm,
    /// Expose this realm's global object as a data property.
    GlobalObject = 0,
    DetachArrayBuffer = FIRST_CODE + 2,
    Collect,
    EmitText,
    /// Accessing this explicitly reserved name signals a missing host
    /// capability, even inside a guest exception handler.
    Unavailable,
    StartAgent,
    Broadcast,
    Receive,
    Report,
    ReadReport,
    Sleep,
    MonotonicNow,
    Leave,
    /// Grant a callable object with the legacy [[IsHTMLDDA]] behavior.
    HtmlDda,
}

#[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
pub type SharedPrototype = fn(&mut Heap) -> Result<Handle, StorageError>;
#[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
pub trait AgentHost: Sync {
    fn start(&self, script: &[u16]) -> Result<(), StorageError>;
    fn broadcast(&self, buffer: ruvex_heap::SharedBlock, id: i32) -> Result<(), StorageError>;
    fn receive(&self) -> Result<(ruvex_heap::SharedBlock, i32), StorageError>;
    fn report(&self, text: &[u16]) -> Result<(), StorageError>;
    fn read_report(&self) -> Result<Option<alloc::vec::Vec<u16>>, StorageError>;
    fn leave(&self) -> Result<(), StorageError>;
    fn sleep(&self, ms: f64) -> Result<(), StorageError>;
    fn now(&self) -> f64;
    fn can_block(&self) -> bool;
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

    fn create(&self, heap: &mut Heap, global: &mut Option<Handle>) -> Result<Handle, StorageError> {
        let namespace = heap.object()?;
        heap.set_prototype(namespace, Prototype::Null)?;
        for &(name, op) in self.exports {
            let mut key = heap.buffer(name.encode_utf16().count())?;
            key.extend(name.encode_utf16());
            if op == MemoryOperation::GlobalObject {
                let h = match *global {
                    Some(h) => h,
                    None => {
                        let h = heap.global_object()?;
                        *global = Some(h);
                        h
                    }
                };
                heap.define_initial(namespace, key, Data::ordinary(Value::Object(h)))?;
                continue;
            }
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
                    MemoryOperation::DetachArrayBuffer
                        | MemoryOperation::EmitText
                        | MemoryOperation::RunScript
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
    #[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
    pub fn configure_agent(&mut self, host: &'p dyn AgentHost, prototype: SharedPrototype) {
        self.agent = Some(host);
        self.shared_proto = Some(prototype);
    }
    pub fn set_text_sink(&mut self, sink: &'p TextSink<'p>) {
        self.sink = Some(sink);
    }

    /// Install a non-enumerable text function before execution. The namespace
    /// must already grant EmitText. A lexical declaration can shadow the name.
    pub fn bind_text_global(
        &mut self,
        name: &str,
        sink: &'p TextSink<'p>,
    ) -> Result<(), StorageError> {
        let spec = self.memory.ok_or(StorageError::Kind)?;
        MemoryNamespace { name, exports: &[] }.validate()?;
        if self.reentered
            || self.pc != 0
            || self.calls.names.is_some()
            || self.calls.global.is_some()
            || self.strings.realm().is_some()
            || name == spec.name
            || !spec
                .exports
                .iter()
                .any(|&(_, op)| op == MemoryOperation::EmitText)
        {
            return Err(StorageError::Kind);
        }
        let mut key = self.strings.buffer(name.len())?;
        key.extend(name.encode_utf16());
        let library = self.library.ok_or(StorageError::Kind)?;
        if (library.realm_global)(&key) || (library.unavailable_intrinsic)(&key) {
            return Err(StorageError::Kind);
        }
        let global = self.strings.global_object()?;
        let code = NonZeroU16::new(MemoryOperation::EmitText as u16).ok_or(StorageError::Kind)?;
        let mut label = self.strings.buffer(key.len())?;
        label.extend_from_slice(&key);
        let function = self.strings.named_builtin(code, label, 1)?;
        let mut data = Data::ordinary(Value::Object(function));
        data.attributes.enumerable = false;
        self.strings.define_initial(global, key, data)?;
        self.calls.global = Some(global);
        self.set_text_sink(sink);
        Ok(())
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

    #[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
    pub fn grant_shared_buffer(
        &mut self,
        shared: ruvex_heap::SharedBlock,
        prototype: SharedPrototype,
    ) -> Result<(), StorageError> {
        let spec = self.memory.ok_or(StorageError::Kind)?;
        if self.reentered
            || self.pc != 0
            || self.calls.names.is_some()
            || self.strings.realm().is_some()
            || spec.exports.iter().any(|(k, _)| *k == "shared")
        {
            return Err(StorageError::Kind);
        }
        let heap = &mut self.strings;
        (self.library.ok_or(StorageError::Kind)?.install)(heap)?;
        let proto = prototype(heap)?;
        let buffer = heap.import_shared(proto, shared)?;
        let namespace = spec.create(heap, &mut self.calls.global)?;
        let mut field = heap.buffer(6)?;
        field.extend("shared".encode_utf16());
        heap.define_initial(namespace, field, Data::ordinary(Value::Object(buffer)))?;
        let names = heap.object()?;
        heap.set_prototype(names, Prototype::Null)?;
        let mut name = heap.buffer(spec.name.len())?;
        name.extend(spec.name.encode_utf16());
        heap.define_initial(names, name, Data::ordinary(Value::Object(namespace)))?;
        self.calls.names = Some(names);
        Ok(())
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
        let value = Data::ordinary(Value::Object(spec.create(heap, &mut self.calls.global)?));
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
        let mut output = Value::Undefined;
        match operation {
            MemoryOperation::GlobalObject => return Err(ABSENT),
            MemoryOperation::HtmlDda => {
                if input.count == 0
                    || matches!(input.get(&self.strings, self.frame.slots(), 0)?,
                    Value::String(k) if text::string(k, &self.program, &self.strings).is_empty())
                {
                    output = Value::Null;
                }
            }
            MemoryOperation::CreateRealm => {
                let install = self.library.ok_or(ABSENT)?.install;
                install(&mut self.strings)?;
                let iterator = self.library.ok_or(ABSENT)?.iterator_key;
                iterator(&mut self.strings, false)?;
                let realm = self.strings.create_realm(install)?;
                let previous = self.strings.enter_realm_of(realm.bindings)?;
                let mut global = None;
                let spec = self.memory.ok_or(ABSENT)?;
                let child = iterator(&mut self.strings, false)
                    .and_then(|_| spec.create(&mut self.strings, &mut global))
                    .and_then(|child| {
                        #[cfg(feature = "intl")]
                        if let Some(install) = self.install_intl {
                            let object = match global {
                                Some(object) => object,
                                None => self.strings.global_object()?,
                            };
                            install(&mut self.strings, object)?;
                            global = Some(object);
                        }
                        let names = self.strings.object()?;
                        self.strings.set_prototype(names, Prototype::Null)?;
                        let mut key = self.strings.buffer(spec.name.len())?;
                        key.extend(spec.name.encode_utf16());
                        self.strings.define_initial(
                            names,
                            key,
                            Data::ordinary(Value::Object(child)),
                        )?;
                        self.strings.park_script(global, names)?;
                        Ok(child)
                    });
                self.strings.enter_realm_of(previous)?;
                output = Value::Object(child?);
            }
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
                if self.strings.block(h)?.is_none_or(|b| b.shared())
                    || !matches!(input.get(&self.strings, slots, 1)?, Value::Undefined)
                {
                    return Err(TYPE);
                }
                self.strings.detach_buffer(h)?;
            }
            MemoryOperation::RunScript | MemoryOperation::Unavailable => return Err(ABSENT),
            #[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
            op => {
                let host = self.agent.ok_or(ABSENT)?;
                let mut get = |i| input.get(&self.strings, self.frame.slots(), i);
                match op {
                    MemoryOperation::StartAgent | MemoryOperation::Report => {
                        let Value::String(k) = get(0)? else {
                            return Err(TYPE);
                        };
                        let units = text::string(k, &self.program, &self.strings);
                        if op == MemoryOperation::Report {
                            host.report(units)?
                        } else {
                            host.start(units)?
                        }
                    }
                    MemoryOperation::Broadcast => {
                        let Value::Object(b) = get(0)? else {
                            return Err(TYPE);
                        };
                        let id = match get(1)? {
                            Value::Number(n) => ruvex_value::to_uint32(n) as i32,
                            Value::Undefined => 0,
                            _ => return Err(TYPE),
                        };
                        if !self.strings.block(b)?.is_some_and(|b| b.shared()) {
                            return Err(TYPE);
                        }
                        host.broadcast(self.strings.export_shared(b)?, id)?;
                    }
                    MemoryOperation::Receive => {
                        let (block, id) = host.receive()?;
                        (self.library.ok_or(ABSENT)?.install)(&mut self.strings)?;
                        let proto = self.shared_proto.ok_or(ABSENT)?(&mut self.strings)?;
                        let b = self.strings.import_shared(proto, block)?;
                        let pair = self.strings.object()?;
                        for (k, v) in [
                            ("buffer", Value::Object(b)),
                            ("id", Value::Number(f64::from(id))),
                        ] {
                            let mut key = self.strings.buffer(k.len())?;
                            key.extend(k.encode_utf16());
                            self.strings.create_data_property(pair, key, v)?;
                        }
                        output = Value::Object(pair);
                    }
                    MemoryOperation::ReadReport => {
                        output = match host.read_report()? {
                            None => Value::Null,
                            Some(units) => Value::String(ruvex_heap::PayloadKey::Dynamic(
                                self.strings.insert(units)?,
                            )),
                        }
                    }
                    MemoryOperation::Sleep => {
                        let Value::Number(n) = get(0)? else {
                            return Err(TYPE);
                        };
                        host.sleep(n)?;
                    }
                    MemoryOperation::MonotonicNow => output = Value::Number(host.now()),
                    MemoryOperation::Leave => host.leave()?,
                    _ => return Err(ABSENT),
                }
            }
            #[cfg(not(all(target_has_atomic = "64", target_has_atomic = "ptr")))]
            _ => return Err(ABSENT),
        }
        if let Some((service, reply)) = self.calls.finish_route() {
            self.complete_call(ins.op, ins.a, service, reply, output);
        } else {
            self.frame.slots()[usize::from(ins.a)] = output;
        }
        Ok(())
    }
}
