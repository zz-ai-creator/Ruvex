//! Initializing an object does not require a guest conversion frame.
//! Only a verified literal key can bypass general property conversion.
use super::{Failure, Heap, Key, Op, Slot, StorageError, Task, Value};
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
                if !heap.create_literal_property(h, key, value)? {
                    return Err(Failure::Thrown(Exception::TypeError));
                }
                h
            }
        };
        Ok(Value::Object(object))
    }

    #[cold]
    fn retry(
        &self,
        heap: &mut Heap,
        calls: &mut super::calls::Calls,
        program: &super::Code<'_>,
        pc: usize,
        slots: &mut [Slot],
    ) -> Result<Slot, Failure> {
        // A failed resource preflight has not published the property. Trace
        // the original three inputs before the single allowed retry.
        calls.collect(program, pc, slots, heap)?;
        self.apply(heap)
    }
}

impl Task<'_> {
    // The receiver is fresh. No guest code can change it before the next
    // definition. Stop before a conversion and leave
    // its instruction to normal dispatch, with all earlier results visible.
    #[inline(never)]
    pub(super) fn literal_fields(
        &mut self,
        creation: Decoded,
        h: Handle,
        fuel: &mut u64,
    ) -> Result<(), Failure> {
        let slots = self.frame.slots();
        let receiver = creation.a;
        let mut initial = creation.b;
        while *fuel != 0 {
            let d = self.program.at(self.pc).expect("verified initializer");
            if d.op == Op::Define {
                if d.a != receiver || self.strings.collection_due() {
                    break;
                }
                let Value::String(Key::Literal(k)) = slots[usize::from(d.b)] else {
                    break;
                };
                let key = self.program.text(k).expect("verified name");
                let value = slots[usize::from(d.c)];
                if !matches!(
                    value,
                    Value::Number(_) | Value::Boolean(_) | Value::Undefined | Value::Null
                ) {
                    break;
                }
                self.pc += 1;
                *fuel -= 1;
                match self
                    .strings
                    .create_literal_with_growth(h, key, value, initial)
                {
                    Ok(true) => (),
                    Ok(false) => return Err(Failure::Thrown(Exception::TypeError)),
                    Err(StorageError::Limit) => {
                        slots[usize::from(receiver)] = Creation::Field(h, key, value).retry(
                            &mut self.strings,
                            &mut self.calls,
                            &self.program,
                            self.pc - 1,
                            slots,
                        )?;
                        break;
                    }
                    Err(e) => return Err(e.into()),
                }
                initial = 0;
                continue;
            }
            if d.a == receiver {
                break;
            }
            let dst = usize::from(d.a);
            let Some(value) = super::scalar::evaluate(d, slots, &self.program, &self.strings)
            else {
                break;
            };
            if let Value::String(Key::Dynamic(old)) = slots[dst]
                && self.recycle
                && self.calls.depth() == 0
            {
                self.previous = Some(old);
            }
            slots[dst] = value;
            self.pc += 1;
            *fuel -= 1;
        }
        Ok(())
    }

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
        if !self.strings.collection_due() {
            match creation.apply(&mut self.strings) {
                Err(Failure::Storage(StorageError::Limit)) if self.strings.used() != 0 => {}
                result => return result.map(Some),
            }
        }
        creation
            .retry(
                &mut self.strings,
                &mut self.calls,
                &self.program,
                self.pc - 1,
                slots,
            )
            .map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Progress;
    use alloc::vec;
    use ruvex_bytecode::Program;

    #[test]
    fn field_runs_match_single_steps_including_retry_charges() {
        use Op::*;
        let p = Program::verify_literals(
            4,
            vec![
                NewObject.abc(0, 0, 0),
                Text.indexed(1, 0),
                Constant.indexed(2, 0),
                Define.abc(0, 1, 2),
                NewObject.abc(0, 0, 0),
                Text.indexed(1, 0),
                Constant.indexed(2, 0),
                Define.abc(0, 1, 2),
                Text.indexed(1, 1),
                Constant.indexed(3, 1),
                Plus.abc(2, 2, 3),
                Define.abc(0, 1, 2),
                Text.indexed(1, 0),
                Copy.abc(3, 2, 0),
                Define.abc(0, 1, 3),
                GetLiteral.abc(2, 0, 0),
                Return.abc(2, 0, 0),
            ],
            vec![20., 22.],
            vec![vec![120], vec![121]],
        )
        .unwrap();
        let mut probe = Task::start(&p, 4096).unwrap();
        assert_eq!(probe.resume(&mut 17), Progress::Done(Value::Number(42.)));
        let peak = probe.heap_stats().peak_bytes;
        for limit in [peak, peak - 1, peak / 2, 1] {
            for interval in [None, core::num::NonZeroU32::new(1)] {
                let mut slow = Task::with_limits(&p, 4096, limit).unwrap();
                slow.set_collection_interval(interval);
                for cut in 1..=17 {
                    let mut fast = Task::with_limits(&p, 4096, limit).unwrap();
                    fast.set_collection_interval(interval);
                    let mut fuel = cut;
                    let expected = slow.resume(&mut 1);
                    assert_eq!(fast.resume(&mut fuel), expected);
                    let paused = expected == Progress::Paused;
                    assert_eq!(fuel, 0);
                    assert_eq!(fast.position(), slow.position());
                    assert_eq!(fast.heap_stats(), slow.heap_stats());
                    if !paused {
                        break;
                    }
                }
            }
        }
    }
}
