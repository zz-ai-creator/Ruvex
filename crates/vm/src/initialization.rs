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

// A task owns immutable code at stable PCs. Share one bounded layout
// across executions of a site without keeping any heap handles alive.
pub(super) struct LiteralPlan {
    start: usize,
    keys: ruvex_heap::SharedLayout,
    sources: [u8; 12],
    names: [u16; 12],
    key_reg: u8,
    value_reg: u8,
    last: u16,
}

impl LiteralPlan {
    pub(super) fn layout(&self) -> &ruvex_heap::SharedLayout {
        &self.keys
    }
    // Slots supplied by unrelated lookups are untrusted. Literal pool
    // offsets identify immutable strings within this task only.
    #[inline]
    pub(super) fn guard(&self, k: u16, slot: usize) -> Option<&ruvex_heap::SharedLayout> {
        (self.names.get(slot) == Some(&k) && slot < self.keys.len()).then_some(&self.keys)
    }
    fn decode(program: &super::Code<'_>, start: usize, receiver: u8) -> Option<Self> {
        let mut keys = ruvex_heap::LiteralLayout::default();
        let mut names = [0; 12];
        let mut sources = [0; 12];
        let (mut key_reg, mut value_reg, mut last) = (0, 0, 0);
        for (i, src) in sources.iter_mut().enumerate() {
            let pc = start + 3 * i;
            let text = program.at(pc)?;
            if text.op != Op::Text {
                break;
            }
            let copy = program.at(pc + 1)?;
            let define = program.at(pc + 2)?;
            if copy.op != Op::Copy
                || define.op != Op::Define
                || define.a != receiver
                || define.b != text.a
                || define.c != copy.a
                || text.a == copy.a
                || [text.a, copy.a].contains(&receiver)
                || [text.a, copy.a].contains(&copy.b)
                || (i > 0 && (text.a != key_reg || copy.a != value_reg))
                || !keys.push(program.text(text.bc())?)
            {
                break;
            }
            key_reg = text.a;
            value_reg = copy.a;
            *src = copy.b;
            last = text.bc();
            names[i] = last;
        }
        (keys.len() >= 4).then(|| Self {
            start,
            keys: keys.seal(),
            sources,
            names,
            key_reg,
            value_reg,
            last,
        })
    }
}

impl Task<'_> {
    // A fresh receiver and a single overwritten scratch register let us
    // stage complete load/append pairs without publishing partial progress.
    #[inline(never)]
    pub(super) fn literal_elements(&mut self, receiver: u8, h: Handle, fuel: &mut u64) {
        use ruvex_heap::Member;
        const BATCH: usize = 32;
        let Some(first) = self.program.at(self.pc) else {
            return;
        };
        let scratch = first.a;
        if scratch == receiver || self.strings.collection_due() {
            return;
        }
        let slots = self.frame.slots();
        let dst = usize::from(scratch);
        if self.recycle
            && self.calls.depth() == 0
            && matches!(slots.get(dst), Some(Value::String(key)) if key.dynamic().is_some())
        {
            return;
        }
        let mut values = [Member::Value(Value::Null); BATCH];
        let mut start = 0u32;
        loop {
            let mut pc = self.pc;
            let mut count = 0;
            let mut last = Value::Null;
            for slot in &mut values {
                if (pc - self.pc + 2) as u64 > *fuel {
                    break;
                }
                let Some(load) = self.program.at(pc) else {
                    break;
                };
                if load.a != scratch {
                    break;
                }
                let mut value = match load.op {
                    Op::Constant => {
                        Value::Number(self.program.constant(load.bc()).expect("verified constant"))
                    }
                    Op::True => Value::Boolean(true),
                    Op::False => Value::Boolean(false),
                    Op::Null => Value::Null,
                    Op::Copy if load.b != scratch => slots[usize::from(load.b)],
                    _ => break,
                };
                let Some(mut append) = self.program.at(pc + 1) else {
                    break;
                };
                let mut words = 2;
                if append.op == Op::Negate && append.a == scratch && append.b == scratch {
                    let Value::Number(n) = value else { break };
                    if (pc - self.pc + 3) as u64 > *fuel {
                        break;
                    }
                    let Some(next) = self.program.at(pc + 2) else {
                        break;
                    };
                    value = Value::Number(-n);
                    append = next;
                    words = 3;
                }
                if append.op != Op::Append || append.a != receiver || append.b != scratch {
                    break;
                }
                *slot = Member::Value(value);
                last = value;
                pc += words;
                count += 1;
            }
            if count < 2
                || !self
                    .strings
                    .append_scalar_run(h, start, &values[..count], 0)
            {
                return;
            }
            slots[dst] = last;
            *fuel -= (pc - self.pc) as u64;
            self.pc = pc;
            if count < BATCH {
                return;
            }
            start += count as u32;
        }
    }

    fn try_literal_plan(
        &mut self,
        receiver: u8,
        h: Handle,
        fuel: &mut u64,
    ) -> Result<bool, Failure> {
        if self.hints.plans.first().is_none_or(|p| p.start != self.pc) {
            let Some(plan) = LiteralPlan::decode(&self.program, self.pc, receiver) else {
                return Ok(false);
            };
            self.hints.plans.clear();
            if self.hints.plans.try_reserve_exact(1).is_err() {
                return Ok(false);
            }
            for (i, &k) in plan.names[..plan.keys.len()].iter().enumerate() {
                *self.hints.at(k) = i as u16;
            }
            self.hints.plans.push(plan);
        }
        let plan = &self.hints.plans[0];
        let count = plan.keys.len();
        let words = count * 3;
        if *fuel < words as u64 {
            return Ok(false);
        }
        let slots = self.frame.slots();
        let key_reg = usize::from(plan.key_reg);
        let value_reg = usize::from(plan.value_reg);
        if self.recycle
            && self.calls.depth() == 0
            && [key_reg, value_reg]
                .iter()
                .any(|&r| matches!(slots[r], Value::String(key) if key.dynamic().is_some()))
        {
            return Ok(false);
        }
        let sources = &plan.sources[..count];
        if !self
            .strings
            .initialize_literal_from_slots(h, &plan.keys, slots, sources)?
        {
            return Ok(false);
        }
        // Decode excludes both scratch registers from all sources.
        slots[key_reg] = Value::String(Key::Literal(plan.last));
        slots[value_reg] = slots[usize::from(sources[count - 1])];
        *fuel -= words as u64;
        self.pc += words;
        Ok(true)
    }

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
        if creation.b == 0 && *fuel >= 12 && self.try_literal_plan(creation.a, h, fuel)? {
            return Ok(());
        }
        let slots = self.frame.slots();
        let receiver = creation.a;
        let mut initial = creation.b;
        while *fuel != 0 {
            let d = self.program.at(self.pc).expect("verified initializer");
            if d.op == Op::Define {
                if d.a != receiver || self.strings.collection_due() {
                    break;
                }
                let Value::String(ruvex_heap::PayloadKind::Literal(k)) =
                    ruvex_heap::payloads(slots[usize::from(d.b)])
                else {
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
            if let Value::String(key) = slots[dst]
                && let Some(old) = key.dynamic()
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
            // Standalone literal dispatch bypasses the general property frame.
            // Batching and the heap representation have independent controls.
            Op::Define if cfg!(feature = "disable-literal-dispatch") => return Ok(None),
            Op::Define => {
                let (Value::Object(h), Value::String(ruvex_heap::PayloadKind::Literal(k))) = (
                    slots[usize::from(ins.a)],
                    ruvex_heap::payloads(slots[usize::from(ins.b)]),
                ) else {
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
    fn literal_array_runs_match_every_single_step_and_quota_cut() {
        use Op::*;
        let mut words = vec![Constant.indexed(2, 1), NewArray.abc(0, 0, 0)];
        for i in 0..67 {
            match i % 5 {
                0 => {
                    words.push(Constant.indexed(1, 0));
                    words.push(Negate.abc(1, 1, 0));
                }
                1 => words.push(Copy.abc(1, 2, 0)),
                2 => words.push(False.abc(1, 0, 0)),
                3 => words.push(Null.abc(1, 0, 0)),
                _ => words.push(True.abc(1, 0, 0)),
            }
            words.push(Append.abc(0, 1, 0));
        }
        words.push(Return.abc(1, 0, 0));
        let end = words.len() as u64;
        let p = Program::verify(3, words, vec![0., 42.]).unwrap();
        let mut probe = Task::start(&p, 65536).unwrap();
        assert_eq!(probe.resume(&mut 1000), Progress::Done(Value::Number(42.)));
        let peak = probe.heap_stats().peak_bytes;
        for limit in [peak, peak - 1, peak / 2] {
            for interval in [None, core::num::NonZeroU32::new(1)] {
                let mut slow = Task::with_limits(&p, 4096, limit).unwrap();
                slow.set_collection_interval(interval);
                for cut in 1..=end {
                    let mut fast = Task::with_limits(&p, 4096, limit).unwrap();
                    fast.set_collection_interval(interval);
                    let expected = slow.resume(&mut 1);
                    let mut fuel = cut;
                    assert_eq!(fast.resume(&mut fuel), expected);
                    let paused = expected == Progress::Paused;
                    assert_eq!(fuel, 0);
                    assert_eq!(fast.position(), slow.position());
                    assert_eq!(fast.heap_stats(), slow.heap_stats());
                    assert_eq!(fast.frame.slots()[1..], slow.frame.slots()[1..]);
                    if !paused {
                        break;
                    }
                    if let (Value::Object(a), Value::Object(b)) =
                        (fast.frame.slots()[0], slow.frame.slots()[0])
                    {
                        let len = fast.strings.length(a).unwrap().unwrap().value;
                        assert_eq!(len, slow.strings.length(b).unwrap().unwrap().value);
                        for i in 0..len {
                            assert_eq!(
                                fast.strings.direct_index(a, i),
                                slow.strings.direct_index(b, i)
                            );
                        }
                    }
                }
            }
        }
    }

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
