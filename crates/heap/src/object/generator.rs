//! A suspended activation lives only as long as its generator object.
//! Resuming transfers root ownership to the VM. The backing allocation
//! remains charged until the generator closes and its old state is swept.
use super::{Handle, Heap, Identity, Payload, PropertyValue, Prototype, StorageError, Value, Vec};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GeneratorState {
    Start,
    Yield,
    Executing,
    Completed,
}

#[derive(Clone, Copy, Debug)]
pub struct GeneratorFrame<'a> {
    pub function: u16,
    pub pc: u32,
    pub receiver: PropertyValue,
    pub environment: Option<Handle>,
    pub registers: &'a [PropertyValue],
}

#[derive(Debug)]
pub struct SavedFrame<'a> {
    pub function: u16,
    pub pc: u32,
    pub receiver: PropertyValue,
    pub environment: Option<Handle>,
    pub registers: &'a crate::SavedSlots,
}
pub(crate) struct Suspension {
    state: GeneratorState,
    function: u16,
    pc: u32,
    receiver: PropertyValue,
    environment: Option<Handle>,
    registers: crate::SavedSlots,
}
impl Suspension {
    fn charge(count: usize) -> usize {
        size_of::<Self>() + count * size_of::<PropertyValue>()
    }
    pub(crate) fn bytes(&self) -> usize {
        Self::charge(self.registers.len())
    }
    pub(crate) fn edge(&self, i: usize) -> Option<Option<Handle>> {
        if self.state == GeneratorState::Executing {
            return None;
        }
        Some(match i {
            0 => self.environment,
            1 => crate::environment::root(Some(self.receiver)),
            _ => self.registers.edge(i - 2)?,
        })
    }
}

impl Heap {
    fn check_frame(&self, f: GeneratorFrame<'_>) -> Result<(), StorageError> {
        if f.function == 0 || f.registers.is_empty() || f.registers.len() > 256 {
            return Err(StorageError::Kind);
        }
        if let Some(env) = f.environment {
            self.check(env)?;
            if !matches!(
                self.lookup(env),
                Some(Payload::Environment(..) | Payload::ScopeHeader(_))
            ) {
                return Err(StorageError::Kind);
            }
        }
        self.validate_member(f.receiver)?;
        for &v in f.registers {
            self.validate_member(v)?;
        }
        Ok(())
    }
    pub fn generator(
        &mut self,
        prototype: Handle,
        frame: GeneratorFrame<'_>,
    ) -> Result<Handle, StorageError> {
        self.header(prototype)?;
        self.check_frame(frame)?;
        self.preflight(Suspension::charge(frame.registers.len()))?;
        self.reservation()?;
        let mut registers = crate::SavedSlots::capture(frame.registers)?;
        registers.owner = prototype.owner;
        let mut data = Vec::new();
        data.try_reserve_exact(1)?;
        data.push(Suspension {
            state: GeneratorState::Start,
            function: frame.function,
            pc: frame.pc,
            receiver: frame.receiver,
            environment: frame.environment,
            registers,
        });
        let backing = self.publish(Payload::Suspension(data), false)?;
        let h = self.object()?;
        let header = self.header_mut(h)?;
        header.identity = Identity::Generator(backing);
        header.set_parent(h, Prototype::Link(prototype))?;
        Ok(h)
    }
    /// The public iterator retains the private activation and FIFO endpoints.
    pub fn async_generator(
        &mut self,
        proto: Handle,
        inner: Handle,
    ) -> Result<Handle, StorageError> {
        self.header(proto)?;
        self.activation_index(inner)?;
        let state = self.environment(None, 3)?;
        for (i, v) in [Value::Object(inner), Value::Undefined, Value::Undefined]
            .into_iter()
            .enumerate()
        {
            self.set_cell(state, 0, i as u8, v, true)?;
        }
        let h = self.object()?;
        let hdr = self.header_mut(h)?;
        hdr.set_parent(h, Prototype::Link(proto))?;
        hdr.identity = Identity::AsyncGenerator(state);
        Ok(h)
    }
    pub fn async_state(&self, h: Handle) -> Result<Option<Handle>, StorageError> {
        Ok(match self.header(h)?.identity {
            Identity::AsyncGenerator(s) => Some(s),
            _ => None,
        })
    }
    fn activation_index(&self, h: Handle) -> Result<usize, StorageError> {
        let Identity::Generator(id) = self.header(h)?.identity else {
            return Err(StorageError::Kind);
        };
        self.check(id)
    }
    pub fn generator_state(&self, h: Handle) -> Result<Option<GeneratorState>, StorageError> {
        Ok(match self.header(h)?.identity {
            Identity::Generator(id) => {
                let Some(Payload::Suspension(v)) = self.lookup(id) else {
                    return Err(StorageError::Kind);
                };
                Some(v[0].state)
            }
            Identity::CompletedGenerator => Some(GeneratorState::Completed),
            _ => None,
        })
    }
    pub fn suspended(&self, h: Handle) -> Result<SavedFrame<'_>, StorageError> {
        self.suspended_state(h).map(|(_, frame)| frame)
    }
    /// Read the resume mode and register window from the same activation.
    pub fn suspended_state(
        &self,
        h: Handle,
    ) -> Result<(GeneratorState, SavedFrame<'_>), StorageError> {
        let i = self.activation_index(h)?;
        let Some(Payload::Suspension(v)) = &self.entries[i].payload else {
            return Err(StorageError::Kind);
        };
        let frame = &v[0];
        if frame.state == GeneratorState::Executing {
            return Err(StorageError::Kind);
        }
        Ok((
            frame.state,
            SavedFrame {
                function: frame.function,
                pc: frame.pc,
                receiver: frame.receiver,
                environment: frame.environment,
                registers: &frame.registers,
            },
        ))
    }
    /// Commit only after the caller window and all arguments have been reserved.
    pub fn enter_generator(&mut self, h: Handle) -> Result<(), StorageError> {
        let i = self.activation_index(h)?;
        let Some(Payload::Suspension(v)) = &mut self.entries[i].payload else {
            return Err(StorageError::Kind);
        };
        let frame = &mut v[0];
        if frame.state == GeneratorState::Executing {
            return Err(StorageError::Kind);
        }
        frame.state = GeneratorState::Executing;
        // Executing frames expose no snapshot through suspended_state or
        // edge. The next suspension overwrites every slot before publication.
        Ok(())
    }
    pub fn suspend_generator(
        &mut self,
        h: Handle,
        f: GeneratorFrame<'_>,
    ) -> Result<(), StorageError> {
        self.check_frame(f)?;
        let i = self.activation_index(h)?;
        let Some(Payload::Suspension(v)) = &mut self.entries[i].payload else {
            return Err(StorageError::Kind);
        };
        let frame = &mut v[0];
        if frame.state != GeneratorState::Executing
            || frame.function != f.function
            || frame.registers.len() != f.registers.len()
        {
            return Err(StorageError::Kind);
        }
        frame.pc = f.pc;
        frame.environment = f.environment;
        frame.receiver = f.receiver;
        frame.registers.truncate(0);
        frame.registers.owner = h.owner;
        frame.registers.extend_checked(f.registers);
        frame.state = GeneratorState::Yield;
        Ok(())
    }
    pub fn close_generator(&mut self, h: Handle) -> Result<(), StorageError> {
        let head = self.header_mut(h)?;
        if !matches!(head.identity, Identity::Generator(_)) {
            return Err(StorageError::Kind);
        }
        head.identity = Identity::CompletedGenerator;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::StorageError::{InvalidHandle, Kind, Limit};
    #[test]
    fn suspended_frames_trace_only_their_live_graph() {
        let mut h = Heap::new(65536);
        let parent = h.object().unwrap();
        let first = h.object().unwrap();
        let receiver = h.object().unwrap();
        let env = h.environment(None, 1).unwrap();
        let r = [Value::Null, Value::Object(first)];
        let mut frame = GeneratorFrame {
            function: 1,
            pc: 4,
            receiver: Value::Object(receiver),
            environment: Some(env),
            registers: &r,
        };
        let id = h.generator(parent, frame).unwrap();
        assert_eq!(h.generator_state(id), Ok(Some(GeneratorState::Start)));
        assert_eq!(h.collect(&[id]).unwrap().live_entries, 6);
        assert_eq!(h.suspended(id).unwrap().registers, &r);
        h.enter_generator(id).unwrap();
        assert_eq!(h.enter_generator(id), Err(Kind));
        assert!(matches!(h.suspended_state(id), Err(Kind)));
        assert_eq!(h.collect(&[id]).unwrap().live_entries, 3);
        assert_eq!(h.suspend_generator(id, frame), Err(InvalidHandle));
        frame.environment = None;
        frame.receiver = Value::Undefined;
        let cycle = [Value::Object(id), Value::Null];
        frame.registers = &cycle;
        frame.pc = 7;
        h.suspend_generator(id, frame).unwrap();
        let (state, snapshot) = h.suspended_state(id).unwrap();
        assert_eq!(state, GeneratorState::Yield);
        assert_eq!(snapshot.pc, 7);
        assert_eq!(snapshot.registers, &cycle);
        assert_eq!(snapshot.environment, None);
        assert_eq!(snapshot.receiver, Value::Undefined);
        assert_eq!(h.generator_state(id), Ok(Some(GeneratorState::Yield)));
        assert_eq!(h.collect(&[]).unwrap().live_entries, 0);
    }
    #[test]
    fn saved_graph_retains_text_symbols_and_integer_until_close() {
        use crate::PayloadKey as Key;
        let mut heap = Heap::new(65536);
        let proto = heap.object().unwrap();
        let text = heap.insert(alloc::vec![0xd800, 0xdc00]).unwrap();
        let integer = heap.insert_integer(alloc::vec![1, 2, 3]).unwrap();
        let symbol = heap.new_symbol(None).unwrap();
        let values = [
            Value::String(Key::Dynamic(text)),
            Value::BigInt {
                negative: true,
                words: Key::Dynamic(integer),
            },
            Value::Symbol(symbol),
        ];
        let input = GeneratorFrame {
            function: 1,
            pc: 0,
            receiver: Value::Object(proto),
            environment: None,
            registers: &values,
        };
        let id = heap.generator(proto, input).unwrap();
        assert_eq!(heap.collect(&[id]).unwrap().live_entries, 6);
        let snapshot = heap.suspended(id).unwrap();
        assert_eq!(snapshot.receiver, input.receiver);
        assert_eq!(snapshot.registers, &values);
        assert_eq!(heap.get(text).unwrap()[1], 0xdc00);
        assert!(heap.integer(integer).is_some());
        assert!(heap.symbol_description(symbol).is_ok());
        heap.close_generator(id).unwrap();
        assert_eq!(heap.collect(&[id]).unwrap().live_entries, 2);
        assert!(heap.get(text).is_none());
        assert!(heap.integer(integer).is_none());
        assert!(heap.symbol_description(symbol).is_err());
    }
    #[test]
    fn close_preserves_brand_and_releases_window() {
        let mut h = Heap::new(65536);
        let parent = h.object().unwrap();
        let frame = GeneratorFrame {
            function: 2,
            pc: 2,
            receiver: Value::Undefined,
            environment: None,
            registers: &[Value::Null; 256],
        };
        let id = h.generator(parent, frame).unwrap();
        assert_eq!(h.generator_state(parent), Ok(None));
        let charged = h.used();
        h.close_generator(id).unwrap();
        assert_eq!(h.collect(&[id]).unwrap().live_entries, 2);
        assert!(h.used() + size_of_val(frame.registers) < charged);
        assert_eq!(h.generator_state(id), Ok(Some(GeneratorState::Completed)));
        assert_eq!(h.enter_generator(id), Err(Kind));
        assert!(matches!(h.suspended_state(id), Err(Kind)));
        let mut small = Heap::new(2048);
        let p = small.object().unwrap();
        assert_eq!(small.generator(p, frame), Err(Limit));
        assert_eq!(small.generator(parent, frame), Err(InvalidHandle));
    }
}
