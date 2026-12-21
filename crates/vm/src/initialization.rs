//! Initializing an object does not require a guest conversion frame.
//! Only a verified literal key can bypass general property conversion.
use super::{Failure, Heap, Key, Op, Slot, StorageError, Task, Value, objects};
use ruvex_bytecode::{Decoded, Exception};
use ruvex_heap::Handle;

enum Creation<'a> {
    RegExp(u16),
    Record,
    Array,
    Field(Handle, &'a [u16], Slot),
}

impl Creation<'_> {
    #[inline]
    fn apply(&self, heap: &mut Heap) -> Result<Slot, Failure> {
        let object = match *self {
            Self::RegExp(index) => heap.regexp_literal(index, super::calls::word("lastIndex")?)?,
            Self::Record => heap.object()?,
            Self::Array => heap.array()?,
            Self::Field(h, key, value) => {
                if !heap.create_data_property(h, objects::copy_key(key)?, value)? {
                    return Err(Failure::Thrown(Exception::TypeError));
                }
                h
            }
        };
        Ok(Value::Object(object))
    }
}

impl Task<'_> {
    pub(super) fn initialize(&mut self, ins: Decoded) -> Result<Option<Slot>, Failure> {
        if ins.op == Op::RegExpLiteral {
            let library = self
                .library
                .ok_or(Failure::Unsupported(super::Feature::ObjectPrototype))?;
            if self.strings.realm().is_none() {
                (library.install)(&mut self.strings)?;
            }
            (library.install_global)(&mut self.strings, &b"RegExp".map(u16::from))?;
        }
        let slots = self.frame.slots();
        let creation = match ins.op {
            Op::RegExpLiteral => Creation::RegExp(ins.bc()),
            Op::NewObject => Creation::Record,
            Op::NewArray => Creation::Array,
            Op::Define => {
                let (Value::Object(h), Value::String(Key::Literal(k))) =
                    (slots[usize::from(ins.a)], slots[usize::from(ins.b)])
                else {
                    return Ok(None);
                };
                if self.calls.global == Some(h) || self.strings.is_proxy(h)? {
                    return Ok(None);
                }
                let key = self.program.text(k).expect("verified property name");
                Creation::Field(h, key, slots[usize::from(ins.c)])
            }
            _ => unreachable!("initialization instruction"),
        };
        // A failed resource preflight has not published the property. Trace
        // the original three inputs before the single allowed retry.
        if !self.strings.collection_due() {
            match creation.apply(&mut self.strings) {
                Err(Failure::Storage(StorageError::Limit)) if self.strings.used() != 0 => {}
                result => return result.map(Some),
            }
        }
        self.calls
            .collect(&self.program, self.pc - 1, slots, &mut self.strings)?;
        creation.apply(&mut self.strings).map(Some)
    }
}
